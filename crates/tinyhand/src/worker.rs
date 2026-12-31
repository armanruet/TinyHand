use std::io::{BufReader, BufWriter};
use std::path::Path;
use tinyasr::{Event, Models, Options, Session, Word};
use tinyhand_core::worker_proto::{
    IncomingFrame, WorkerCommand, WorkerEvent, read_frame_into, write_event,
};
use tinyhand_core::{SimpleWord, format_words, phys_footprint_mb};

const MAX_DETECT_SAMPLES: usize = 16_000 * 6; // 6s hard cap

struct ActiveSession<'m> {
    session: Session<'m>,
    lang: String,
    committed: Vec<SimpleWord>,
    committed_text: String,
    last_partial: String,
}

enum SessionState<'m> {
    Idle,
    /// Waiting for voiced speech to run `tinylid` in `auto` mode (max 3 attempts: 1.3s, 2.2s, 3.0s).
    Detecting {
        buf: Vec<f32>,
        available_langs: Vec<String>,
        custom_words: Vec<String>,
        next_try_samples: usize,
        attempts: u8,
    },
    Streaming(ActiveSession<'m>),
}

pub fn run_worker() -> Result<(), String> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = BufWriter::new(stdout.lock());

    let mut byte_buf = Vec::with_capacity(16 * 1024);
    let mut pcm_buf = Vec::with_capacity(4096);

    // First command MUST be Init
    let init_cmd = match read_frame_into(&mut reader, &mut byte_buf, &mut pcm_buf)
        .map_err(|e| e.to_string())?
    {
        Some(IncomingFrame::Command(WorkerCommand::Init {
            pack_path,
            pack_name,
            vad_path,
            para_path,
            lid_path,
            threads,
            beam,
        })) => (pack_path, pack_name, vad_path, para_path, lid_path, threads, beam),
        Some(_) => {
            let _ = write_event(
                &mut writer,
                &WorkerEvent::Error {
                    message: "worker expected Init command first".into(),
                },
            );
            return Err("expected Init".into());
        }
        None => return Ok(()),
    };

    let (pack_path, pack_name, vad_path, para_path, lid_path, threads, beam) = init_cmd;

    let mut models = Models::load_file(&pack_path, &vad_path).map_err(|e| {
        let msg = format!("failed to load model {pack_name}: {e}");
        let _ = write_event(&mut writer, &WorkerEvent::Error { message: msg.clone() });
        msg
    })?;
    models.set_threads(threads.max(1));

    if let Some(ref p) = para_path {
        if Path::new(p).exists() {
            if let Err(e) = models.set_para_file(Some(Path::new(p))) {
                eprintln!("[tinyhand-worker] tinypar load warning: {e}");
            }
        }
    }

    let langs: Vec<String> = models.langs().into_iter().map(|s| s.to_string()).collect();
    if write_event(
        &mut writer,
        &WorkerEvent::Ready {
            pack_name: pack_name.clone(),
            langs: langs.clone(),
            pid: std::process::id(),
            footprint_mb: phys_footprint_mb(),
        },
    )
    .is_err()
    {
        return Ok(());
    }

    let mut state = SessionState::Idle;

    while let Some(frame) =
        read_frame_into(&mut reader, &mut byte_buf, &mut pcm_buf).map_err(|e| e.to_string())?
    {
        match frame {
            IncomingFrame::Command(WorkerCommand::Shutdown) => {
                break;
            }
            IncomingFrame::Command(WorkerCommand::Ping) => {
                if write_event(
                    &mut writer,
                    &WorkerEvent::Pong {
                        footprint_mb: phys_footprint_mb(),
                    },
                )
                .is_err()
                {
                    break;
                }
            }
            IncomingFrame::Command(WorkerCommand::Cancel) => {
                state = SessionState::Idle;
            }
            IncomingFrame::Command(WorkerCommand::StartSession {
                lang_mode,
                available_langs,
                custom_words,
            }) => {
                let can_lid = lang_mode == "auto"
                    && available_langs.len() > 1
                    && lid_path.as_deref().is_some_and(|p| Path::new(p).exists());
                if can_lid {
                    state = SessionState::Detecting {
                        buf: Vec::with_capacity(16_000 * 3),
                        available_langs,
                        custom_words,
                        next_try_samples: 20_800, // 1.3s
                        attempts: 0,
                    };
                } else {
                    let target = if lang_mode == "auto" {
                        langs.first().cloned().unwrap_or_else(|| "en".into())
                    } else {
                        lang_mode
                    };
                    match start_streaming(&models, &target, beam, &custom_words) {
                        Ok(active) => {
                            state = SessionState::Streaming(active);
                        }
                        Err(e) => {
                            let _ = write_event(&mut writer, &WorkerEvent::Error { message: e });
                            state = SessionState::Idle;
                        }
                    }
                }
            }
            IncomingFrame::Audio => match &mut state {
                SessionState::Idle => {}
                SessionState::Detecting {
                    buf,
                    available_langs,
                    custom_words,
                    next_try_samples,
                    attempts,
                } => {
                    let room = MAX_DETECT_SAMPLES.saturating_sub(buf.len());
                    if room > 0 {
                        let take = pcm_buf.len().min(room);
                        buf.extend_from_slice(&pcm_buf[..take]);
                    }
                    if buf.len() >= *next_try_samples {
                        *attempts += 1;
                        let detected = lid_path
                            .as_deref()
                            .and_then(|lp| detect_language_once(lp, &vad_path, buf, available_langs));

                        if let Some(detected) = detected {
                            let _ = write_event(
                                &mut writer,
                                &WorkerEvent::DetectedLang {
                                    lang: detected.clone(),
                                },
                            );
                            if langs.iter().any(|l| l == &detected) {
                                let replay = std::mem::take(buf);
                                let words = std::mem::take(custom_words);
                                match start_streaming(&models, &detected, beam, &words) {
                                    Ok(mut active) => {
                                        process_push(&mut active, &replay, &mut writer);
                                        state = SessionState::Streaming(active);
                                    }
                                    Err(e) => {
                                        let _ = write_event(
                                            &mut writer,
                                            &WorkerEvent::Error { message: e },
                                        );
                                        state = SessionState::Idle;
                                    }
                                }
                            } else {
                                let _ = write_event(
                                    &mut writer,
                                    &WorkerEvent::NeedPackSwitch {
                                        target_lang: detected,
                                    },
                                );
                                state = SessionState::Idle;
                            }
                        } else if *attempts >= 3 || buf.len() >= 16_000 * 3 {
                            // Still silence/ambiguous after 3 attempts (3.0s): fall back to current pack
                            let fallback =
                                langs.first().cloned().unwrap_or_else(|| "en".into());
                            let replay = std::mem::take(buf);
                            let words = std::mem::take(custom_words);
                            match start_streaming(&models, &fallback, beam, &words) {
                                Ok(mut active) => {
                                    process_push(&mut active, &replay, &mut writer);
                                    state = SessionState::Streaming(active);
                                }
                                Err(e) => {
                                    let _ = write_event(
                                        &mut writer,
                                        &WorkerEvent::Error { message: e },
                                    );
                                    state = SessionState::Idle;
                                }
                            }
                        } else {
                            // Throttle next attempt: 1.3s -> 2.2s -> 3.0s
                            *next_try_samples = if *attempts == 1 { 35_200 } else { 48_000 };
                        }
                    }
                }
                SessionState::Streaming(active) => {
                    process_push(active, &pcm_buf, &mut writer);
                }
            },
            IncomingFrame::Command(WorkerCommand::Finish) => {
                let prev = std::mem::replace(&mut state, SessionState::Idle);
                match prev {
                    SessionState::Idle => {
                        if write_event(
                            &mut writer,
                            &WorkerEvent::Final {
                                text: String::new(),
                                lang: langs.first().cloned().unwrap_or_else(|| "en".into()),
                                footprint_mb: phys_footprint_mb(),
                            },
                        )
                        .is_err()
                        {
                            break;
                        }
                    }
                    SessionState::Detecting {
                        buf,
                        available_langs,
                        custom_words,
                        ..
                    } => {
                        let detected = lid_path
                            .as_deref()
                            .and_then(|lp| detect_language_once(lp, &vad_path, &buf, &available_langs))
                            .unwrap_or_else(|| {
                                langs.first().cloned().unwrap_or_else(|| "en".into())
                            });

                        if !langs.iter().any(|l| l == &detected) {
                            let _ = write_event(
                                &mut writer,
                                &WorkerEvent::NeedPackSwitch {
                                    target_lang: detected,
                                },
                            );
                        } else {
                            match start_streaming(&models, &detected, beam, &custom_words) {
                                Ok(mut active) => {
                                    let evs = active.session.push(&buf);
                                    apply_events(&mut active, evs);
                                    let fin = active.session.finish();
                                    apply_events(&mut active, fin);
                                    let text = active.committed_text.trim().to_string();
                                    let _ = write_event(
                                        &mut writer,
                                        &WorkerEvent::Final {
                                            text,
                                            lang: active.lang,
                                            footprint_mb: phys_footprint_mb(),
                                        },
                                    );
                                }
                                Err(e) => {
                                    let _ = write_event(
                                        &mut writer,
                                        &WorkerEvent::Error { message: e },
                                    );
                                }
                            }
                        }
                    }
                    SessionState::Streaming(mut active) => {
                        let fin = active.session.finish();
                        apply_events(&mut active, fin);
                        let text = active.committed_text.trim().to_string();
                        if write_event(
                            &mut writer,
                            &WorkerEvent::Final {
                                text,
                                lang: active.lang,
                                footprint_mb: phys_footprint_mb(),
                            },
                        )
                        .is_err()
                        {
                            break;
                        }
                    }
                }
            }
            IncomingFrame::Command(WorkerCommand::Init { .. }) => {}
        }
    }

    Ok(())
}

/// Loads `tinylid` on demand, detects language on voiced speech, and immediately drops
/// the ~20 MiB LID model so it never stays resident during streaming or warm idle.
fn detect_language_once(
    lid_path: &str,
    vad_path: &str,
    audio: &[f32],
    available_langs: &[String],
) -> Option<String> {
    let bytes = std::fs::read(lid_path).ok()?;
    let mut lm = tinyasr::lid::Model::from_bytes(&bytes).ok()?;
    drop(bytes);
    if let Ok(vad_bytes) = std::fs::read(vad_path) {
        let _ = lm.set_vad(&vad_bytes);
    }
    let refs: Vec<&str> = available_langs.iter().map(|s| s.as_str()).collect();
    let res = lm.detect(audio, &refs).map(|(l, _)| l);
    drop(lm);
    res
}

fn start_streaming<'m>(
    models: &'m Models,
    lang: &str,
    beam: usize,
    custom_words: &[String],
) -> Result<ActiveSession<'m>, String> {
    let opt = Options {
        beam: beam.max(1),
        ..Default::default()
    };
    let mut session = Session::new(models, lang, opt)?;
    if !custom_words.is_empty() {
        let refs: Vec<&str> = custom_words.iter().map(|s| s.as_str()).collect();
        session.set_context_phrases(&refs, 0.0);
    }
    Ok(ActiveSession {
        session,
        lang: lang.to_string(),
        committed: Vec::new(),
        committed_text: String::new(),
        last_partial: String::new(),
    })
}

fn to_simple(words: Vec<Word>) -> Vec<SimpleWord> {
    words
        .into_iter()
        .map(|w| SimpleWord {
            text: w.text,
            join: w.join,
        })
        .collect()
}

fn append_words_to_text(out: &mut String, words: &[SimpleWord]) {
    for w in words {
        if w.text.is_empty() {
            continue;
        }
        let starts_with_nl = w.text.starts_with('\n');
        let ends_with_nl = out.ends_with('\n');
        if !out.is_empty() && !w.join && !starts_with_nl && !ends_with_nl {
            out.push(' ');
        }
        out.push_str(&w.text);
    }
}

fn apply_events(active: &mut ActiveSession<'_>, events: Vec<Event>) -> Option<(String, String)> {
    let mut latest_partial = None;
    for ev in events {
        match ev {
            Event::Commit(words) => {
                let simple = to_simple(words);
                append_words_to_text(&mut active.committed_text, &simple);
                active.committed.extend(simple);
            }
            Event::Replace(words) => {
                let simple = to_simple(words);
                active.committed_text = format_words(&simple);
                active.committed = simple;
            }
            Event::Partial { open, tail } => {
                let open_s = format_words(&to_simple(open));
                let tail_s = format_words(&to_simple(tail));
                latest_partial = Some((open_s, tail_s));
            }
            Event::Eou { .. } => {}
        }
    }
    latest_partial
}

fn process_push<W: std::io::Write>(active: &mut ActiveSession<'_>, pcm: &[f32], writer: &mut W) {
    let events = active.session.push(pcm);
    if let Some((open, tail)) = apply_events(active, events) {
        let committed = active.committed_text.trim().to_string();
        let combined = format!("{committed} {open} {tail}");
        if combined != active.last_partial {
            active.last_partial = combined;
            let _ = write_event(
                writer,
                &WorkerEvent::Partial {
                    committed,
                    open,
                    tail,
                },
            );
        }
    }
}
