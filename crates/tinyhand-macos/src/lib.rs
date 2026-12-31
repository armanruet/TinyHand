pub mod accessibility;
pub mod hotkey;
pub mod launch_agent;
pub mod paste;

use std::ffi::CString;
use std::sync::OnceLock;
use tinyhand_core::{DaemonState, HotkeyMode, LanguageMode};

pub use accessibility::{
    MicPermission, is_accessibility_trusted, microphone_permission, open_accessibility_settings,
    open_microphone_settings, request_microphone_permission,
};
pub use hotkey::{HotkeyAction, HotkeyHandle, start_hotkey_listener};
pub use launch_agent::{is_launch_at_login_enabled, set_launch_at_login};
pub use paste::{inject_text, set_clipboard_text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    ToggleDictation,
    SetMode(HotkeyMode),
    SetLanguage(LanguageMode),
    UnloadModel,
    OpenSettings,
    OpenModels,
    Quit,
}

type MenuCallback = Box<dyn Fn(MenuAction) + Send + Sync>;
static MENU_CALLBACK: OnceLock<MenuCallback> = OnceLock::new();

unsafe extern "C" {
    fn th_app_init(cb: extern "C" fn(i32));
    fn th_app_run();
    fn th_app_quit();
    fn th_tray_update(
        state: i32,
        lang_mode: i32,
        hotkey_mode: i32,
        summary_utf8: *const core::ffi::c_char,
    );
    fn th_hud_update(
        state: i32,
        audio_level: f32,
        lang_badge_utf8: *const core::ffi::c_char,
        preview_utf8: *const core::ffi::c_char,
    );
    fn th_activate_pid(pid: i32);
    fn th_system_audio_mute_begin();
    fn th_system_audio_mute_end();
    fn th_shortcut_capture_start();
    fn th_shortcut_capture_stop();
    fn th_shortcut_capture_poll(buf: *mut core::ffi::c_char, buf_len: i32) -> i32;
}

extern "C" fn on_native_menu_action(action_id: i32) {
    let action = match action_id {
        1 => MenuAction::ToggleDictation,
        2 => MenuAction::SetLanguage(LanguageMode::English),
        3 => MenuAction::SetLanguage(LanguageMode::Bengali),
        4 => MenuAction::SetLanguage(LanguageMode::Auto),
        6 => MenuAction::UnloadModel,
        7 => MenuAction::OpenSettings,
        9 => MenuAction::OpenModels,
        10 => MenuAction::Quit,
        11 => MenuAction::SetMode(HotkeyMode::PushToTalk),
        12 => MenuAction::SetMode(HotkeyMode::Toggle),
        _ => return,
    };
    if let Some(cb) = MENU_CALLBACK.get() {
        cb(action);
    }
}

pub fn activate_pid(pid: u32) {
    unsafe { th_activate_pid(pid as i32) };
}

pub fn mute_system_audio_begin() {
    unsafe { th_system_audio_mute_begin() };
}

pub fn mute_system_audio_end() {
    unsafe { th_system_audio_mute_end() };
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShortcutCapturePoll {
    Waiting,
    HoldingModifiers(String),
    Captured(String),
}

pub fn start_shortcut_capture() {
    unsafe { th_shortcut_capture_start() };
}

pub fn stop_shortcut_capture() {
    unsafe { th_shortcut_capture_stop() };
}

pub fn poll_shortcut_capture() -> ShortcutCapturePoll {
    let mut buf = [0u8; 128];
    let code = unsafe {
        th_shortcut_capture_poll(buf.as_mut_ptr() as *mut core::ffi::c_char, buf.len() as i32)
    };
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let text = String::from_utf8_lossy(&buf[..end]).to_string();
    match code {
        1 => ShortcutCapturePoll::HoldingModifiers(text),
        2 => ShortcutCapturePoll::Captured(text),
        _ => ShortcutCapturePoll::Waiting,
    }
}

pub fn init_app<F>(on_menu: F)
where
    F: Fn(MenuAction) + Send + Sync + 'static,
{
    let _ = MENU_CALLBACK.set(Box::new(on_menu));
    unsafe { th_app_init(on_native_menu_action) };
}

pub fn run_app_loop() {
    unsafe { th_app_run() };
}

pub fn quit_app() {
    unsafe { th_app_quit() };
}

fn state_to_i32(state: DaemonState) -> i32 {
    match state {
        DaemonState::Idle => 0,
        DaemonState::Loading => 1,
        DaemonState::Listening => 2,
        DaemonState::Finalizing => 3,
    }
}

pub fn update_tray(state: DaemonState, lang: LanguageMode, mode: HotkeyMode, summary: &str) {
    let lang_i32 = match lang {
        LanguageMode::English => 0,
        LanguageMode::Bengali => 1,
        LanguageMode::Auto => 2,
    };
    let mode_i32 = match mode {
        HotkeyMode::PushToTalk => 0,
        HotkeyMode::Toggle => 1,
    };
    if let Ok(c) = CString::new(summary) {
        unsafe { th_tray_update(state_to_i32(state), lang_i32, mode_i32, c.as_ptr()) };
    }
}

pub fn update_hud(state: DaemonState, audio_level: f32, lang_badge: &str, preview: &str) {
    let badge_c = CString::new(lang_badge).unwrap_or_else(|_| CString::new("EN").unwrap());
    let preview_c = CString::new(preview).unwrap_or_else(|_| CString::new("").unwrap());
    unsafe {
        th_hud_update(
            state_to_i32(state),
            audio_level,
            badge_c.as_ptr(),
            preview_c.as_ptr(),
        )
    };
}
