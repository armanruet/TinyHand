use crate::config::LanguageMode;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DaemonState {
    Idle,
    Loading,
    Listening,
    Finalizing,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub state: DaemonState,
    pub language_mode: LanguageMode,
    pub loaded_pack: Option<String>,
    pub worker_pid: Option<u32>,
    pub daemon_footprint_mb: f32,
    pub worker_footprint_mb: f32,
    pub accessibility_trusted: bool,
    pub hotkey_tap_active: bool,
    pub last_key_debug: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum IpcRequest {
    GetStatus,
    ReloadConfig,
    UnloadModel,
    SetLanguage { mode: LanguageMode },
    ToggleDictation,
    StartDictation,
    StopDictation,
    CancelDictation,
    Quit,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum IpcResponse {
    Ok { message: Option<String> },
    Status(DaemonStatus),
    Error { message: String },
}

pub fn send_ipc(socket_path: &Path, req: &IpcRequest) -> Result<IpcResponse, String> {
    let mut stream = UnixStream::connect(socket_path)
        .map_err(|e| format!("TinyHand daemon not running ({e})"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

    let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .map_err(|e| e.to_string())?;
    stream.flush().map_err(|e| e.to_string())?;

    let mut reader = BufReader::new(stream);
    let mut resp_line = String::new();
    reader
        .read_line(&mut resp_line)
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&resp_line).map_err(|e| format!("invalid daemon response: {e}"))
}
