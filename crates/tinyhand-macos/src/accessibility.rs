use std::ffi::CString;

unsafe extern "C" {
    fn th_accessibility_trusted(prompt: bool) -> bool;
    fn th_microphone_status() -> i32;
    fn th_request_microphone_access();
    fn th_open_url(url_utf8: *const core::ffi::c_char);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MicPermission {
    Authorized,
    NotDetermined,
    Denied,
}

pub fn is_accessibility_trusted(prompt: bool) -> bool {
    unsafe { th_accessibility_trusted(prompt) }
}

pub fn microphone_permission() -> MicPermission {
    match unsafe { th_microphone_status() } {
        1 => MicPermission::Authorized,
        -1 => MicPermission::Denied,
        _ => MicPermission::NotDetermined,
    }
}

pub fn request_microphone_permission() {
    unsafe { th_request_microphone_access() }
}

pub fn open_accessibility_settings() {
    open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility");
}

pub fn open_microphone_settings() {
    open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone");
}

fn open_url(url: &str) {
    if let Ok(c) = CString::new(url) {
        unsafe { th_open_url(c.as_ptr()) }
    }
}
