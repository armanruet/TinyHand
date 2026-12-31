use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyMode {
    PushToTalk,
    Toggle,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    pub mode: HotkeyMode,
    /// Modifier-only or side-aware key-chord spec:
    /// Examples: "right_option", "right_option+.", "right_command", "fn", "cmd+shift+space"
    pub shortcut: String,
    /// Shortcut to cancel active recording without pasting (default: "escape")
    pub cancel_shortcut: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            mode: HotkeyMode::PushToTalk,
            shortcut: "right_option+,".to_string(),
            cancel_shortcut: "escape".to_string(),
        }
    }
}

/// Formats an internal shortcut spec like `"right_option+."` into a readable macOS label
/// like `"Right Option + ."`.
pub fn format_shortcut_display(spec: &str) -> String {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return "None".to_string();
    }
    trimmed
        .split('+')
        .map(|part| match part.trim().to_ascii_lowercase().as_str() {
            "right_option" | "roption" | "ralt" => "Right Option".to_string(),
            "left_option" | "loption" | "lalt" => "Left Option".to_string(),
            "option" | "opt" | "alt" => "Option".to_string(),
            "right_command" | "rcommand" | "rcmd" => "Right Cmd".to_string(),
            "left_command" | "lcommand" | "lcmd" => "Left Cmd".to_string(),
            "cmd" | "command" | "meta" | "super" => "Cmd".to_string(),
            "right_shift" | "rshift" => "Right Shift".to_string(),
            "left_shift" | "lshift" => "Left Shift".to_string(),
            "shift" => "Shift".to_string(),
            "right_control" | "rctrl" => "Right Ctrl".to_string(),
            "left_control" | "lctrl" => "Left Ctrl".to_string(),
            "ctrl" | "control" => "Ctrl".to_string(),
            "fn" | "globe" => "Fn".to_string(),
            "escape" | "esc" => "Escape".to_string(),
            "space" => "Space".to_string(),
            "return" | "enter" => "Return".to_string(),
            "tab" => "Tab".to_string(),
            "backspace" => "Backspace".to_string(),
            "delete" => "Delete".to_string(),
            "left" => "←".to_string(),
            "right" => "→".to_string(),
            "up" => "↑".to_string(),
            "down" => "↓".to_string(),
            other if other.len() == 1 => other.to_ascii_uppercase(),
            other => {
                let mut c = other.chars();
                match c.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
                    None => String::new(),
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LanguageMode {
    English,
    Bengali,
    Auto,
}

impl LanguageMode {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Bengali => "Bengali",
            Self::Auto => "Auto (English / Bengali)",
        }
    }

    pub fn as_lang_code(self) -> Option<&'static str> {
        match self {
            Self::English => Some("en"),
            Self::Bengali => Some("bn"),
            Self::Auto => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PasteMethod {
    ClipboardCmdV,
    DirectTyping,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub hotkey: HotkeyConfig,
    pub language: LanguageMode,
    pub enable_tinypar: bool,
    pub beam_width: usize,
    pub threads: usize,
    pub custom_words: Vec<String>,
    /// Unload worker process after N idle seconds.
    /// `Some(0)` = unload immediately after each dictation, `None` = keep warm forever.
    pub unload_after_secs: Option<u64>,
    pub show_hud: bool,
    pub show_live_preview: bool,
    pub play_chimes: bool,
    pub chime_volume: f32,
    pub mute_while_recording: bool,
    pub paste_method: PasteMethod,
    pub paste_delay_ms: u64,
    pub restore_clipboard: bool,
    pub input_device: Option<String>,
    pub keep_mic_warm: bool,
    pub launch_at_login: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: HotkeyConfig::default(),
            language: LanguageMode::English,
            enable_tinypar: true,
            beam_width: 4,
            threads: 4,
            custom_words: Vec::new(),
            unload_after_secs: Some(120),
            show_hud: true,
            show_live_preview: true,
            play_chimes: true,
            chime_volume: 1.0,
            mute_while_recording: false,
            paste_method: PasteMethod::ClipboardCmdV,
            paste_delay_ms: 90,
            restore_clipboard: true,
            input_device: None,
            keep_mic_warm: false,
            launch_at_login: false,
        }
    }
}

impl Config {
    pub fn load_or_default(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(s) => toml::from_str(&s).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let body = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, body).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
        Ok(())
    }
}
