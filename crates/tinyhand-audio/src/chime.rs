use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub enum ChimeKind {
    Start,
    Stop,
    Cancel,
}

/// Plays a tiny synthesized PCM chime on a short-lived output stream,
/// then immediately drops the stream so zero output audio RAM stays resident.
pub fn play_chime_async(kind: ChimeKind, volume: f32) {
    let vol = volume.clamp(0.0, 1.0);
    if vol <= 0.01 {
        return;
    }
    std::thread::spawn(move || {
        let _ = play_chime_blocking(kind, vol);
    });
}

fn play_chime_blocking(kind: ChimeKind, volume: f32) -> Result<(), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no output device".to_string())?;
    let supported = device
        .default_output_config()
        .map_err(|e| e.to_string())?;
    let sr = supported.sample_rate().0 as f32;
    let channels = supported.channels() as usize;
    let fmt = supported.sample_format();
    let config: StreamConfig = supported.into();

    let mono = synthesize(kind, sr, volume);
    let total_frames = mono.len();
    let cursor = Arc::new(AtomicUsize::new(0));
    let cursor_cb = Arc::clone(&cursor);
    let samples = Arc::new(mono);
    let samples_cb = Arc::clone(&samples);

    let err_fn = |_| {};
    let stream = match fmt {
        SampleFormat::F32 => device.build_output_stream(
            &config,
            move |out: &mut [f32], _| {
                fill_out(out, channels, &samples_cb, &cursor_cb, |s| s);
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream(
            &config,
            move |out: &mut [i16], _| {
                fill_out(out, channels, &samples_cb, &cursor_cb, |s| {
                    (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16
                });
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream(
            &config,
            move |out: &mut [u16], _| {
                fill_out(out, channels, &samples_cb, &cursor_cb, |s| {
                    (((s.clamp(-1.0, 1.0) + 1.0) * 0.5) * u16::MAX as f32) as u16
                });
            },
            err_fn,
            None,
        ),
        _ => return Ok(()),
    }
    .map_err(|e| e.to_string())?;

    stream.play().map_err(|e| e.to_string())?;
    let dur_ms = ((total_frames as f32 / sr) * 1000.0) as u64 + 60;
    std::thread::sleep(Duration::from_millis(dur_ms));
    drop(stream);
    Ok(())
}

fn fill_out<T: Copy>(
    out: &mut [T],
    channels: usize,
    samples: &[f32],
    cursor: &AtomicUsize,
    convert: impl Fn(f32) -> T,
) {
    let ch = channels.max(1);
    let frames = out.len() / ch;
    let start = cursor.fetch_add(frames, Ordering::Relaxed);
    for f in 0..frames {
        let s = samples.get(start + f).copied().unwrap_or(0.0);
        let v = convert(s);
        for c in 0..ch {
            out[f * ch + c] = v;
        }
    }
}

fn synthesize(kind: ChimeKind, sr: f32, volume: f32) -> Vec<f32> {
    let notes: &[(f32, f32)] = match kind {
        ChimeKind::Start => &[(587.33, 0.045), (880.0, 0.065)],  // D5 -> A5 (crisp rising)
        ChimeKind::Stop => &[(783.99, 0.045), (523.25, 0.070)],  // G5 -> C5 (soft falling)
        ChimeKind::Cancel => &[(392.0, 0.055), (311.13, 0.075)], // G4 -> Eb4 (muted cancel)
    };
    let amp = 0.16 * volume.clamp(0.0, 1.0);
    let mut out = Vec::new();
    for &(freq, dur_s) in notes {
        let n = (sr * dur_s) as usize;
        for i in 0..n {
            let t = i as f32 / sr;
            let attack = (t / 0.006).min(1.0);
            let decay = (-t * 28.0).exp();
            let env = attack * decay;
            let s = (2.0 * std::f32::consts::PI * freq * t).sin() * amp * env;
            out.push(s);
        }
    }
    out
}
