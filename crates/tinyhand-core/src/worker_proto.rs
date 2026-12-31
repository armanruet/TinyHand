use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

/// Framed binary/JSON protocol over stdin/stdout between the always-on daemon
/// and the isolated `tinyhand --worker` subprocess.
///
/// Audio chunks are sent as raw little-endian f32 bytes with zero JSON overhead.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkerCommand {
    Init {
        pack_path: String,
        pack_name: String,
        vad_path: String,
        para_path: Option<String>,
        lid_path: Option<String>,
        threads: usize,
        beam: usize,
    },
    StartSession {
        /// "en", "bn", or "auto"
        lang_mode: String,
        /// Available language codes on disk for auto-detect routing, e.g. ["en", "bn"]
        available_langs: Vec<String>,
        custom_words: Vec<String>,
    },
    Finish,
    Cancel,
    Ping,
    Shutdown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkerEvent {
    Ready {
        pack_name: String,
        langs: Vec<String>,
        pid: u32,
        footprint_mb: f32,
    },
    Pong {
        footprint_mb: f32,
    },
    DetectedLang {
        lang: String,
    },
    /// Emitted in `auto` mode when `tinylid` determines the speaker is using a language
    /// that lives in a different `.tzf` pack than the one currently loaded in this worker.
    /// The daemon should shut down this worker (freeing 100% of its RAM), spawn a fresh
    /// worker with `target_lang`, and replay the pre-roll audio buffer.
    NeedPackSwitch {
        target_lang: String,
    },
    Partial {
        committed: String,
        open: String,
        tail: String,
    },
    Final {
        text: String,
        lang: String,
        footprint_mb: f32,
    },
    Error {
        message: String,
    },
}

pub const TAG_CMD_JSON: u8 = 0x01;
pub const TAG_AUDIO_F32: u8 = 0x02;
pub const MAX_CMD_BYTES: usize = 1024 * 1024; // 1 MiB
pub const MAX_AUDIO_BYTES: usize = 16 * 1024 * 1024; // 16 MiB

pub fn write_command<W: Write>(w: &mut W, cmd: &WorkerCommand) -> std::io::Result<()> {
    let json = serde_json::to_vec(cmd)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    w.write_all(&[TAG_CMD_JSON])?;
    w.write_all(&(json.len() as u32).to_le_bytes())?;
    w.write_all(&json)?;
    w.flush()
}

pub fn write_audio<W: Write>(w: &mut W, samples: &[f32]) -> std::io::Result<()> {
    let byte_len = (samples.len() * 4) as u32;
    w.write_all(&[TAG_AUDIO_F32])?;
    w.write_all(&byte_len.to_le_bytes())?;
    let mut buf = [0u8; 4096];
    let mut offset = 0;
    while offset < samples.len() {
        let take = (samples.len() - offset).min(buf.len() / 4);
        for i in 0..take {
            let b = samples[offset + i].to_le_bytes();
            buf[i * 4..i * 4 + 4].copy_from_slice(&b);
        }
        w.write_all(&buf[..take * 4])?;
        offset += take;
    }
    w.flush()
}

pub enum IncomingFrame {
    Command(WorkerCommand),
    Audio,
}

/// Reads the next framed message reusing `byte_buf` and `pcm_buf` (zero per-frame heap allocs).
/// When `IncomingFrame::Audio` is returned, decoded 16 kHz mono f32 samples are in `pcm_buf`.
pub fn read_frame_into<R: Read>(
    r: &mut R,
    byte_buf: &mut Vec<u8>,
    pcm_buf: &mut Vec<f32>,
) -> std::io::Result<Option<IncomingFrame>> {
    let mut header = [0u8; 5];
    match r.read_exact(&mut header) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let tag = header[0];
    let len = u32::from_le_bytes([header[1], header[2], header[3], header[4]]) as usize;
    match tag {
        TAG_CMD_JSON => {
            if len > MAX_CMD_BYTES {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("command frame too large: {len}"),
                ));
            }
            byte_buf.resize(len, 0);
            r.read_exact(byte_buf)?;
            let cmd = serde_json::from_slice(byte_buf)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            Ok(Some(IncomingFrame::Command(cmd)))
        }
        TAG_AUDIO_F32 => {
            if len > MAX_AUDIO_BYTES || len % 4 != 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("invalid audio frame length: {len}"),
                ));
            }
            byte_buf.resize(len, 0);
            r.read_exact(byte_buf)?;
            pcm_buf.clear();
            pcm_buf.reserve(len / 4);
            for c in byte_buf.chunks_exact(4) {
                pcm_buf.push(f32::from_le_bytes([c[0], c[1], c[2], c[3]]));
            }
            Ok(Some(IncomingFrame::Audio))
        }
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("unknown worker frame tag: {tag}"),
        )),
    }
}

pub fn write_event<W: Write>(w: &mut W, ev: &WorkerEvent) -> std::io::Result<()> {
    let mut line = serde_json::to_string(ev)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    line.push('\n');
    w.write_all(line.as_bytes())?;
    w.flush()
}
