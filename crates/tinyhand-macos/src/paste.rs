use std::ffi::CString;
use std::sync::Mutex;
use std::time::Duration;
use tinyhand_core::PasteMethod;

type CGEventRef = *mut core::ffi::c_void;
type CGEventSourceRef = *mut core::ffi::c_void;

const K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE: i32 = 1;
const K_CG_HID_EVENT_TAP: u32 = 0;
const K_CG_EVENT_FLAG_MASK_COMMAND: u64 = 0x0010_0000;
const K_VK_ANSI_V: u16 = 9;

/// Serializes paste operations so rapid overlapping dictations cannot race on
/// clipboard snapshot/restore state.
static PASTE_LOCK: Mutex<()> = Mutex::new(());

unsafe extern "C" {
    fn th_pasteboard_snapshot();
    fn th_pasteboard_set_string(utf8: *const core::ffi::c_char);
    fn th_pasteboard_restore_if_unchanged();

    fn CGEventSourceCreate(state_id: i32) -> CGEventSourceRef;
    fn CGEventCreateKeyboardEvent(
        source: CGEventSourceRef,
        virtual_key: u16,
        key_down: bool,
    ) -> CGEventRef;
    fn CGEventSetFlags(event: CGEventRef, flags: u64);
    fn CGEventKeyboardSetUnicodeString(
        event: CGEventRef,
        string_length: usize,
        unicode_string: *const u16,
    );
    fn CGEventPost(tap: u32, event: CGEventRef);
    fn CFRelease(cf: *mut core::ffi::c_void);
}

pub fn set_clipboard_text(text: &str) -> bool {
    let clean: String = text.chars().filter(|&c| c != '\0').collect();
    if clean.is_empty() {
        return false;
    }
    if let Ok(c) = CString::new(clean) {
        unsafe { th_pasteboard_set_string(c.as_ptr()) };
        true
    } else {
        false
    }
}

/// Inserts `text` into the currently focused macOS application using either
/// clipboard-preserving Cmd+V or direct UTF-16 Unicode CGEvent typing.
pub fn inject_text(text: &str, method: PasteMethod, delay_ms: u64, restore_clipboard: bool) {
    let clean: String = text.chars().filter(|&c| c != '\0').collect();
    if clean.is_empty() {
        return;
    }
    let _guard = PASTE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    match method {
        PasteMethod::ClipboardCmdV => {
            if restore_clipboard {
                unsafe { th_pasteboard_snapshot() };
            }
            if !set_clipboard_text(&clean) {
                if restore_clipboard {
                    unsafe { th_pasteboard_restore_if_unchanged() };
                }
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
            post_cmd_v();
            if restore_clipboard {
                let wait = delay_ms.max(40);
                std::thread::sleep(Duration::from_millis(wait));
                unsafe { th_pasteboard_restore_if_unchanged() };
            }
        }
        PasteMethod::DirectTyping => {
            type_unicode_string(&clean);
        }
    }
}

fn post_cmd_v() {
    unsafe {
        let src = CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE);
        let down = CGEventCreateKeyboardEvent(src, K_VK_ANSI_V, true);
        let up = CGEventCreateKeyboardEvent(src, K_VK_ANSI_V, false);
        if !down.is_null() {
            CGEventSetFlags(down, K_CG_EVENT_FLAG_MASK_COMMAND);
            CGEventPost(K_CG_HID_EVENT_TAP, down);
            CFRelease(down);
        }
        std::thread::sleep(Duration::from_millis(12));
        if !up.is_null() {
            CGEventSetFlags(up, K_CG_EVENT_FLAG_MASK_COMMAND);
            CGEventPost(K_CG_HID_EVENT_TAP, up);
            CFRelease(up);
        }
        if !src.is_null() {
            CFRelease(src);
        }
    }
}

fn type_unicode_string(text: &str) {
    let utf16: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        let src = CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE);
        let mut idx = 0;
        while idx < utf16.len() {
            let mut end = (idx + 16).min(utf16.len());
            // Never split a UTF-16 surrogate pair across two CGEvent calls
            if end < utf16.len() && (0xD800..=0xDBFF).contains(&utf16[end - 1]) {
                end -= 1;
            }
            if end == idx {
                end = (idx + 2).min(utf16.len());
            }
            let chunk = &utf16[idx..end];
            let down = CGEventCreateKeyboardEvent(src, 0, true);
            let up = CGEventCreateKeyboardEvent(src, 0, false);
            if !down.is_null() {
                CGEventKeyboardSetUnicodeString(down, chunk.len(), chunk.as_ptr());
                CGEventPost(K_CG_HID_EVENT_TAP, down);
                CFRelease(down);
            }
            if !up.is_null() {
                CGEventKeyboardSetUnicodeString(up, chunk.len(), chunk.as_ptr());
                CGEventPost(K_CG_HID_EVENT_TAP, up);
                CFRelease(up);
            }
            std::thread::sleep(Duration::from_millis(4));
            idx = end;
        }
        if !src.is_null() {
            CFRelease(src);
        }
    }
}
