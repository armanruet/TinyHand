use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use tinyhand_core::{HotkeyConfig, HotkeyMode};

const K_CG_EVENT_KEY_DOWN: i32 = 10;
const K_CG_EVENT_KEY_UP: i32 = 11;
const K_CG_EVENT_FLAGS_CHANGED: i32 = 12;

// Generic modifier flags
const FLAG_SHIFT: u64 = 0x0002_0000;
const FLAG_CONTROL: u64 = 0x0004_0000;
const FLAG_OPTION: u64 = 0x0008_0000;
const FLAG_COMMAND: u64 = 0x0010_0000;
const FLAG_SECONDARY_FN: u64 = 0x0080_0000;
const MOD_MASK: u64 = FLAG_SHIFT | FLAG_CONTROL | FLAG_OPTION | FLAG_COMMAND;

// macOS device-dependent side-specific modifier flags (IOKit/hidsystem/IOLLEvent.h)
const NX_DEVICELCTLKEYMASK: u64 = 0x0000_0001;
const NX_DEVICELSHIFTKEYMASK: u64 = 0x0000_0002;
const NX_DEVICERSHIFTKEYMASK: u64 = 0x0000_0004;
const NX_DEVICELCMDKEYMASK: u64 = 0x0000_0008;
const NX_DEVICERCMDKEYMASK: u64 = 0x0000_0010;
const NX_DEVICELALTKEYMASK: u64 = 0x0000_0020;
const NX_DEVICERALTKEYMASK: u64 = 0x0000_0040;
const NX_DEVICERCTLKEYMASK: u64 = 0x0000_2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyAction {
    Start,
    Stop,
    Toggle,
    Cancel,
}

#[derive(Clone, Debug)]
struct ModReq {
    generic_mods: u64,
    device_bits: u64,
    require_fn: bool,
}

impl ModReq {
    fn matches(&self, flags: u64) -> bool {
        if (flags & MOD_MASK) != self.generic_mods {
            return false;
        }
        if (flags & self.device_bits) != self.device_bits {
            return false;
        }
        if self.require_fn && (flags & FLAG_SECONDARY_FN) == 0 {
            return false;
        }
        true
    }
}

#[derive(Clone, Debug)]
enum ParsedShortcut {
    ModifierOnly {
        keycode: u16,
        generic_bit: u64,
        device_bit: u64,
    },
    KeyChord {
        keycode: u16,
        mods: ModReq,
    },
}

#[derive(Clone, Debug)]
struct CompiledHotkeys {
    mode: HotkeyMode,
    transcribe: ParsedShortcut,
    cancel: Option<ParsedShortcut>,
}

impl CompiledHotkeys {
    fn compile(cfg: &HotkeyConfig) -> Self {
        let transcribe = parse_shortcut(&cfg.shortcut).unwrap_or(ParsedShortcut::ModifierOnly {
            keycode: 61,
            generic_bit: FLAG_OPTION,
            device_bit: NX_DEVICERALTKEYMASK,
        });
        let cancel = if cfg.cancel_shortcut.trim().is_empty() {
            None
        } else {
            parse_shortcut(&cfg.cancel_shortcut)
        };
        Self {
            mode: cfg.mode,
            transcribe,
            cancel,
        }
    }
}

fn parse_shortcut(raw: &str) -> Option<ParsedShortcut> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }

    let parts: Vec<&str> = s
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return None;
    }

    if parts.len() == 1 {
        if let Some((keycode, generic_bit, device_bit)) = modifier_only_spec(parts[0]) {
            return Some(ParsedShortcut::ModifierOnly {
                keycode,
                generic_bit,
                device_bit,
            });
        }
    }

    let mut generic_mods = 0u64;
    let mut device_bits = 0u64;
    let mut require_fn = false;
    let mut keycode = None;

    for part in parts {
        match part {
            "right_option" | "roption" | "ralt" => {
                generic_mods |= FLAG_OPTION;
                device_bits |= NX_DEVICERALTKEYMASK;
            }
            "left_option" | "loption" | "lalt" => {
                generic_mods |= FLAG_OPTION;
                device_bits |= NX_DEVICELALTKEYMASK;
            }
            "opt" | "option" | "alt" => {
                generic_mods |= FLAG_OPTION;
            }
            "right_command" | "rcommand" | "rcmd" => {
                generic_mods |= FLAG_COMMAND;
                device_bits |= NX_DEVICERCMDKEYMASK;
            }
            "left_command" | "lcommand" | "lcmd" => {
                generic_mods |= FLAG_COMMAND;
                device_bits |= NX_DEVICELCMDKEYMASK;
            }
            "cmd" | "command" | "meta" | "super" => {
                generic_mods |= FLAG_COMMAND;
            }
            "right_shift" | "rshift" => {
                generic_mods |= FLAG_SHIFT;
                device_bits |= NX_DEVICERSHIFTKEYMASK;
            }
            "left_shift" | "lshift" => {
                generic_mods |= FLAG_SHIFT;
                device_bits |= NX_DEVICELSHIFTKEYMASK;
            }
            "shift" => {
                generic_mods |= FLAG_SHIFT;
            }
            "right_control" | "rctrl" => {
                generic_mods |= FLAG_CONTROL;
                device_bits |= NX_DEVICERCTLKEYMASK;
            }
            "left_control" | "lctrl" => {
                generic_mods |= FLAG_CONTROL;
                device_bits |= NX_DEVICELCTLKEYMASK;
            }
            "ctrl" | "control" => {
                generic_mods |= FLAG_CONTROL;
            }
            "fn" | "globe" => {
                require_fn = true;
            }
            other => {
                keycode = key_name_to_code(other);
            }
        }
    }

    Some(ParsedShortcut::KeyChord {
        keycode: keycode?,
        mods: ModReq {
            generic_mods,
            device_bits,
            require_fn,
        },
    })
}

fn modifier_only_spec(name: &str) -> Option<(u16, u64, u64)> {
    Some(match name {
        "right_option" | "roption" | "ralt" => (61, FLAG_OPTION, NX_DEVICERALTKEYMASK),
        "left_option" | "loption" | "lalt" => (58, FLAG_OPTION, NX_DEVICELALTKEYMASK),
        "right_command" | "rcommand" | "rcmd" => (54, FLAG_COMMAND, NX_DEVICERCMDKEYMASK),
        "left_command" | "lcommand" | "lcmd" => (55, FLAG_COMMAND, NX_DEVICELCMDKEYMASK),
        "right_shift" | "rshift" => (60, FLAG_SHIFT, NX_DEVICERSHIFTKEYMASK),
        "left_shift" | "lshift" => (56, FLAG_SHIFT, NX_DEVICELSHIFTKEYMASK),
        "right_control" | "rctrl" => (62, FLAG_CONTROL, NX_DEVICERCTLKEYMASK),
        "left_control" | "lctrl" => (59, FLAG_CONTROL, NX_DEVICELCTLKEYMASK),
        "fn" | "globe" => (63, FLAG_SECONDARY_FN, 0),
        _ => return None,
    })
}

pub fn key_name_to_code(name: &str) -> Option<u16> {
    Some(match name {
        "a" => 0,
        "s" => 1,
        "d" => 2,
        "f" => 3,
        "h" => 4,
        "g" => 5,
        "z" => 6,
        "x" => 7,
        "c" => 8,
        "v" => 9,
        "b" => 11,
        "q" => 12,
        "w" => 13,
        "e" => 14,
        "r" => 15,
        "y" => 16,
        "t" => 17,
        "1" => 18,
        "2" => 19,
        "3" => 20,
        "4" => 21,
        "6" => 22,
        "5" => 23,
        "=" | "equal" => 24,
        "9" => 25,
        "7" => 26,
        "-" | "minus" => 27,
        "8" => 28,
        "0" => 29,
        "]" | "rbracket" => 30,
        "o" => 31,
        "u" => 32,
        "[" | "lbracket" => 33,
        "i" => 34,
        "p" => 35,
        "return" | "enter" => 36,
        "l" => 37,
        "j" => 38,
        "'" | "quote" => 39,
        "k" => 40,
        ";" | "semicolon" => 41,
        "\\" | "backslash" => 42,
        "," | "comma" => 43,
        "/" | "slash" => 44,
        "n" => 45,
        "m" => 46,
        "." | "period" => 47,
        "tab" => 48,
        "space" => 49,
        "`" | "grave" => 50,
        "backspace" => 51,
        "escape" | "esc" => 53,
        "delete" => 117,
        "left" => 123,
        "right" => 124,
        "down" => 125,
        "up" => 126,
        "f1" => 122,
        "f2" => 120,
        "f3" => 99,
        "f4" => 118,
        "f5" => 96,
        "f6" => 97,
        "f7" => 98,
        "f8" => 100,
        "f9" => 101,
        "f10" => 109,
        "f11" => 103,
        "f12" => 111,
        _ => return None,
    })
}

unsafe extern "C" {
    fn th_hotkey_start(cb: extern "C" fn(i32, u16, u64, bool, i32) -> bool);
    fn th_hotkey_is_active() -> bool;
}

struct HotkeyState {
    hotkeys: CompiledHotkeys,
    is_pressed: bool,
    held_device_bits: u64,
    /// If the user releases the modifier slightly before the key in a Hold chord (e.g. Right Option + ,),
    /// swallow stray autorepeat / key-up of that trigger key for 250ms so no stray `,` gets typed.
    suppress_key_until: Option<(u16, Instant)>,
    /// Privacy-safe diagnostic tuple recorded ONLY on FLAGS_CHANGED (never typed characters).
    last_mod_event: Option<(i32, u16, u64)>,
}

struct GlobalHotkeyCtx {
    state: Mutex<HotkeyState>,
    is_dictating: AtomicBool,
    on_action: Box<dyn Fn(HotkeyAction) + Send + Sync>,
}

static GLOBAL_HOTKEY_CTX: OnceLock<Arc<GlobalHotkeyCtx>> = OnceLock::new();

pub struct HotkeyHandle {
    ctx: Arc<GlobalHotkeyCtx>,
}

impl HotkeyHandle {
    pub fn update(&self, cfg: &HotkeyConfig) {
        if let Ok(mut g) = self.ctx.state.lock() {
            g.hotkeys = CompiledHotkeys::compile(cfg);
            g.is_pressed = false;
        }
    }

    pub fn set_dictating(&self, active: bool) {
        self.ctx.is_dictating.store(active, Ordering::Relaxed);
    }

    pub fn is_tap_active(&self) -> bool {
        unsafe { th_hotkey_is_active() }
    }

    pub fn last_key_debug(&self) -> Option<String> {
        self.ctx
            .state
            .lock()
            .ok()
            .and_then(|g| g.last_mod_event)
            .map(|(src_id, kc, flags)| {
                let src = match src_id {
                    0 => "hid",
                    1 => "session",
                    _ => "nsevent",
                };
                format!("src={src} mod_kc={kc} flags=0x{flags:x}")
            })
    }
}

/// Starts the native macOS main-RunLoop `CGEventTap` (HID -> Session fallback)
/// plus an `NSEvent` global monitor backup so global hotkeys work reliably.
pub fn start_hotkey_listener<F>(initial: &HotkeyConfig, on_action: F) -> HotkeyHandle
where
    F: Fn(HotkeyAction) + Send + Sync + 'static,
{
    let ctx = Arc::new(GlobalHotkeyCtx {
        state: Mutex::new(HotkeyState {
            hotkeys: CompiledHotkeys::compile(initial),
            is_pressed: false,
            held_device_bits: 0,
            suppress_key_until: None,
            last_mod_event: None,
        }),
        is_dictating: AtomicBool::new(false),
        on_action: Box::new(on_action),
    });
    let _ = GLOBAL_HOTKEY_CTX.set(Arc::clone(&ctx));
    unsafe { th_hotkey_start(native_key_callback) };
    HotkeyHandle { ctx }
}

extern "C" fn native_key_callback(
    ev_type: i32,
    keycode: u16,
    raw_flags: u64,
    is_autorepeat: bool,
    source_id: i32,
) -> bool {
    let Some(ctx) = GLOBAL_HOTKEY_CTX.get() else {
        return false;
    };
    let Ok(mut st) = ctx.state.lock() else {
        return false;
    };

    if ev_type == K_CG_EVENT_FLAGS_CHANGED {
        let update_bit = |held: &mut u64, bit: u64, is_down: bool| {
            if is_down {
                *held |= bit;
            } else {
                *held &= !bit;
            }
        };
        match keycode {
            61 => update_bit(
                &mut st.held_device_bits,
                NX_DEVICERALTKEYMASK,
                (raw_flags & FLAG_OPTION) != 0,
            ),
            58 => update_bit(
                &mut st.held_device_bits,
                NX_DEVICELALTKEYMASK,
                (raw_flags & FLAG_OPTION) != 0,
            ),
            54 => update_bit(
                &mut st.held_device_bits,
                NX_DEVICERCMDKEYMASK,
                (raw_flags & FLAG_COMMAND) != 0,
            ),
            55 => update_bit(
                &mut st.held_device_bits,
                NX_DEVICELCMDKEYMASK,
                (raw_flags & FLAG_COMMAND) != 0,
            ),
            60 => update_bit(
                &mut st.held_device_bits,
                NX_DEVICERSHIFTKEYMASK,
                (raw_flags & FLAG_SHIFT) != 0,
            ),
            56 => update_bit(
                &mut st.held_device_bits,
                NX_DEVICELSHIFTKEYMASK,
                (raw_flags & FLAG_SHIFT) != 0,
            ),
            62 => update_bit(
                &mut st.held_device_bits,
                NX_DEVICERCTLKEYMASK,
                (raw_flags & FLAG_CONTROL) != 0,
            ),
            59 => update_bit(
                &mut st.held_device_bits,
                NX_DEVICELCTLKEYMASK,
                (raw_flags & FLAG_CONTROL) != 0,
            ),
            _ => {}
        }
        if (raw_flags & FLAG_OPTION) == 0 {
            st.held_device_bits &= !(NX_DEVICELALTKEYMASK | NX_DEVICERALTKEYMASK);
        }
        if (raw_flags & FLAG_COMMAND) == 0 {
            st.held_device_bits &= !(NX_DEVICELCMDKEYMASK | NX_DEVICERCMDKEYMASK);
        }
        if (raw_flags & FLAG_SHIFT) == 0 {
            st.held_device_bits &= !(NX_DEVICELSHIFTKEYMASK | NX_DEVICERSHIFTKEYMASK);
        }
        if (raw_flags & FLAG_CONTROL) == 0 {
            st.held_device_bits &= !(NX_DEVICELCTLKEYMASK | NX_DEVICERCTLKEYMASK);
        }
    }

    let flags = raw_flags | st.held_device_bits;

    // Privacy-safe zero-alloc telemetry: record modifier FLAGS_CHANGED only (never typed characters)
    if ev_type == K_CG_EVENT_FLAGS_CHANGED {
        st.last_mod_event = Some((source_id, keycode, flags));
    }

    let mut emit: Option<HotkeyAction> = None;
    let mut swallow = false;

    // Cancel shortcut (only active while dictating)
    if ctx.is_dictating.load(Ordering::Relaxed) {
        if let Some(ref cancel) = st.hotkeys.cancel {
            let cancel_hit = match cancel {
                ParsedShortcut::KeyChord { keycode: ck, mods } => {
                    ev_type == K_CG_EVENT_KEY_DOWN && keycode == *ck && mods.matches(flags)
                }
                ParsedShortcut::ModifierOnly {
                    keycode: ck,
                    generic_bit,
                    device_bit,
                } => {
                    ev_type == K_CG_EVENT_FLAGS_CHANGED
                        && keycode == *ck
                        && (flags & generic_bit) != 0
                        && (*device_bit == 0 || (flags & device_bit) != 0)
                }
            };
            if cancel_hit {
                emit = Some(HotkeyAction::Cancel);
                swallow = ev_type == K_CG_EVENT_KEY_DOWN;
            }
        }
    }

    if emit.is_none() {
        let mode = st.hotkeys.mode;
        match st.hotkeys.transcribe.clone() {
            ParsedShortcut::ModifierOnly {
                keycode: target_kc,
                generic_bit,
                device_bit,
            } => {
                if ev_type == K_CG_EVENT_FLAGS_CHANGED && keycode == target_kc {
                    let down = (flags & generic_bit) != 0
                        && (device_bit == 0 || (flags & device_bit) != 0);
                    if down && !st.is_pressed {
                        st.is_pressed = true;
                        // Push-to-Talk only (Toggle mode commented out for future use):
                        // emit = Some(match mode {
                        //     HotkeyMode::PushToTalk => HotkeyAction::Start,
                        //     HotkeyMode::Toggle => HotkeyAction::Toggle,
                        // });
                        let _ = mode;
                        emit = Some(HotkeyAction::Start);
                    } else if !down && st.is_pressed {
                        st.is_pressed = false;
                        // if mode == HotkeyMode::PushToTalk {
                        emit = Some(HotkeyAction::Stop);
                        // }
                    }
                }
            }
            ParsedShortcut::KeyChord {
                keycode: target_kc,
                mods,
            } => {
                // Swallow stray autorepeat / keyup of target_kc briefly if modifier was released first
                if let Some((sup_kc, until)) = st.suppress_key_until {
                    if Instant::now() < until && keycode == sup_kc {
                        if ev_type == K_CG_EVENT_KEY_UP {
                            st.suppress_key_until = None;
                            swallow = true;
                        } else if ev_type == K_CG_EVENT_KEY_DOWN && is_autorepeat {
                            swallow = true;
                        }
                    } else if Instant::now() >= until {
                        st.suppress_key_until = None;
                    }
                }

                if ev_type == K_CG_EVENT_KEY_DOWN && keycode == target_kc && mods.matches(flags) {
                    st.suppress_key_until = None;
                    if !is_autorepeat && !st.is_pressed {
                        st.is_pressed = true;
                        // Push-to-Talk only (Toggle mode commented out for future use):
                        // emit = Some(match mode {
                        //     HotkeyMode::PushToTalk => HotkeyAction::Start,
                        //     HotkeyMode::Toggle => HotkeyAction::Toggle,
                        // });
                        let _ = mode;
                        emit = Some(HotkeyAction::Start);
                    }
                    swallow = true;
                } else if st.is_pressed
                    && ((ev_type == K_CG_EVENT_KEY_UP && keycode == target_kc)
                        || (ev_type == K_CG_EVENT_FLAGS_CHANGED && !mods.matches(flags)))
                {
                    st.is_pressed = false;
                    // if mode == HotkeyMode::PushToTalk {
                    emit = Some(HotkeyAction::Stop);
                    // }
                    if ev_type == K_CG_EVENT_KEY_UP && keycode == target_kc {
                        swallow = true;
                    } else if ev_type == K_CG_EVENT_FLAGS_CHANGED {
                        st.suppress_key_until =
                            Some((target_kc, Instant::now() + std::time::Duration::from_millis(250)));
                    }
                }
            }
        }
    }

    // Drop state lock BEFORE invoking on_action to avoid deadlocks in CGEventTap
    drop(st);
    if let Some(action) = emit {
        (ctx.on_action)(action);
    }

    swallow
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_right_option_period_and_comma() {
        for (spec, expected_kc) in [("right_option+.", 47), ("right_option+,", 43)] {
            let p = parse_shortcut(spec).expect("must parse");
            match p {
                ParsedShortcut::KeyChord { keycode, mods } => {
                    assert_eq!(keycode, expected_kc);
                    assert_eq!(mods.generic_mods, FLAG_OPTION);
                    assert_eq!(mods.device_bits, NX_DEVICERALTKEYMASK);
                }
                _ => panic!("expected key chord for {spec}"),
            }
        }
    }
}
