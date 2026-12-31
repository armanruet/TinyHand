mod downloader;

use downloader::{DownloadMap, DownloadState, start_download};
use eframe::egui;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tinyhand_audio::list_input_devices;
use tinyhand_core::ipc::{IpcRequest, IpcResponse, send_ipc};
use tinyhand_core::{
    AppPaths, Config, DaemonState, DaemonStatus, LanguageMode, MODEL_ASSETS, ModelAsset, ModelId,
    PasteMethod, format_shortcut_display,
};
use tinyhand_macos::{
    MicPermission, ShortcutCapturePoll, is_accessibility_trusted, is_launch_at_login_enabled,
    microphone_permission, open_accessibility_settings, open_microphone_settings,
    poll_shortcut_capture, request_microphone_permission, set_launch_at_login,
    start_shortcut_capture, stop_shortcut_capture,
};

// Handy-inspired warm charcoal + rose-pink palette
const BG_WINDOW: egui::Color32 = egui::Color32::from_rgb(30, 30, 33);
const BG_SIDEBAR: egui::Color32 = egui::Color32::from_rgb(26, 26, 29);
const BG_CARD: egui::Color32 = egui::Color32::from_rgb(37, 37, 41);
const BG_CONTROL: egui::Color32 = egui::Color32::from_rgb(46, 46, 51);
const BORDER_SUBTLE: egui::Color32 = egui::Color32::from_rgb(54, 54, 60);
const BORDER_CONTROL: egui::Color32 = egui::Color32::from_rgb(72, 72, 80);
const DIVIDER: egui::Color32 = egui::Color32::from_rgb(48, 48, 54);
const ACCENT: egui::Color32 = egui::Color32::from_rgb(198, 122, 159);
const ACCENT_BRIGHT: egui::Color32 = egui::Color32::from_rgb(232, 154, 194);
const TEXT_PRIMARY: egui::Color32 = egui::Color32::from_rgb(238, 238, 242);
const TEXT_MUTED: egui::Color32 = egui::Color32::from_rgb(142, 142, 152);
const TEXT_DIM: egui::Color32 = egui::Color32::from_rgb(112, 112, 122);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    General,
    Models,
    Advanced,
    About,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RecordTarget {
    Transcribe,
    Cancel,
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let initial_tab = args
        .iter()
        .position(|a| a == "--tab")
        .and_then(|i| args.get(i + 1))
        .map(|s| match s.as_str() {
            "models" => Tab::Models,
            "memory" | "advanced" => Tab::Advanced,
            "about" => Tab::About,
            _ => Tab::General,
        })
        .unwrap_or(Tab::General);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("TinyHand")
            .with_inner_size([740.0, 580.0])
            .with_min_inner_size([640.0, 480.0]),
        ..Default::default()
    };

    eframe::run_native(
        "TinyHand",
        options,
        Box::new(move |cc| {
            install_bengali_font(&cc.egui_ctx);
            apply_handy_theme(&cc.egui_ctx);
            let app_icon = load_embedded_icon(&cc.egui_ctx);
            Ok(Box::new(TinyHandUi::new(initial_tab, app_icon)))
        }),
    )
}

fn load_embedded_icon(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    const ICON_PNG: &[u8] = include_bytes!("../assets/icon_128.png");
    let mut decoder = png::Decoder::new(ICON_PNG);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let pixels = &buf[..info.buffer_size()];
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [info.width as usize, info.height as usize],
        pixels,
    );
    Some(ctx.load_texture("tinyhand_app_icon", image, egui::TextureOptions::LINEAR))
}

fn install_bengali_font(ctx: &egui::Context) {
    let candidates = [
        "/System/Library/Fonts/KohinoorBangla.ttc",
        "/System/Library/Fonts/Supplemental/Bangla Sangam MN.ttc",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts
                .font_data
                .insert("bangla".to_owned(), egui::FontData::from_owned(bytes));
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .push("bangla".to_owned());
            ctx.set_fonts(fonts);
            break;
        }
    }
}

fn apply_handy_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_WINDOW;
    visuals.panel_fill = BG_WINDOW;
    visuals.extreme_bg_color = egui::Color32::from_rgb(24, 24, 27);
    visuals.faint_bg_color = BG_CARD;
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);

    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(8.0);

    visuals.widgets.inactive.bg_fill = BG_CONTROL;
    visuals.widgets.inactive.weak_bg_fill = BG_CONTROL;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, BORDER_CONTROL);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.rounding = egui::Rounding::same(7.0);

    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(58, 58, 65);
    visuals.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(58, 58, 65);
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, ACCENT);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.hovered.rounding = egui::Rounding::same(7.0);

    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(66, 66, 74);
    visuals.widgets.active.weak_bg_fill = egui::Color32::from_rgb(66, 66, 74);
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, ACCENT_BRIGHT);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.active.rounding = egui::Rounding::same(7.0);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    ctx.set_style(style);
}

struct TinyHandUi {
    paths: AppPaths,
    config: Config,
    tab: Tab,
    app_icon: Option<egui::TextureHandle>,
    status: Option<DaemonStatus>,
    status_err: Option<String>,
    last_poll: Instant,
    downloads: DownloadMap,
    custom_words_input: String,
    recording: Option<RecordTarget>,
    live_mod_preview: String,
    launch_at_login: bool,
    input_devices: Vec<String>,
    toast: Option<(String, Instant)>,
}

impl TinyHandUi {
    fn new(tab: Tab, app_icon: Option<egui::TextureHandle>) -> Self {
        let paths = AppPaths::resolve();
        let _ = paths.ensure_dirs();
        let config = Config::load_or_default(&paths.config_path);
        let custom_words_input = config.custom_words.join(", ");
        let input_devices = list_input_devices();
        let mut app = Self {
            paths,
            config,
            tab,
            app_icon,
            status: None,
            status_err: None,
            last_poll: Instant::now() - Duration::from_secs(10),
            downloads: Arc::new(Mutex::new(HashMap::new())),
            custom_words_input,
            recording: None,
            live_mod_preview: String::new(),
            launch_at_login: is_launch_at_login_enabled(),
            input_devices,
            toast: None,
        };
        app.poll_daemon();
        app
    }

    fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    fn start_recording(&mut self, target: RecordTarget) {
        if self.recording == Some(target) {
            self.stop_recording();
            return;
        }
        self.recording = Some(target);
        self.live_mod_preview.clear();
        start_shortcut_capture();
    }

    fn stop_recording(&mut self) {
        self.recording = None;
        self.live_mod_preview.clear();
        stop_shortcut_capture();
    }

    fn save_and_reload(&mut self) {
        self.config.custom_words = self
            .custom_words_input
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        match self.config.save(&self.paths.config_path) {
            Ok(()) => {
                let _ = send_ipc(&self.paths.socket_path, &IpcRequest::ReloadConfig);
                self.set_toast("Saved");
            }
            Err(e) => self.set_toast(format!("Save error: {e}")),
        }
    }

    fn poll_daemon(&mut self) {
        self.last_poll = Instant::now();
        match send_ipc(&self.paths.socket_path, &IpcRequest::GetStatus) {
            Ok(IpcResponse::Status(st)) => {
                self.status = Some(st);
                self.status_err = None;
            }
            Ok(IpcResponse::Error { message }) => {
                self.status_err = Some(message);
            }
            Ok(_) => {}
            Err(e) => {
                self.status = None;
                self.status_err = Some(e);
            }
        }
    }
}

impl Drop for TinyHandUi {
    fn drop(&mut self) {
        stop_shortcut_capture();
    }
}

impl eframe::App for TinyHandUi {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.last_poll.elapsed() >= Duration::from_secs(1) {
            self.poll_daemon();
        }

        // Poll native macOS NSEvent shortcut recorder when active
        if let Some(target) = self.recording {
            ctx.request_repaint_after(Duration::from_millis(30));
            match poll_shortcut_capture() {
                ShortcutCapturePoll::Waiting => {
                    self.live_mod_preview.clear();
                }
                ShortcutCapturePoll::HoldingModifiers(mods) => {
                    self.live_mod_preview = format!("{} + ...", format_shortcut_display(&mods));
                }
                ShortcutCapturePoll::Captured(spec) => {
                    self.recording = None;
                    self.live_mod_preview.clear();
                    match target {
                        RecordTarget::Transcribe => {
                            if spec != "escape" {
                                self.config.hotkey.shortcut = spec;
                                self.save_and_reload();
                            }
                        }
                        RecordTarget::Cancel => {
                            self.config.hotkey.cancel_shortcut = spec;
                            self.save_and_reload();
                        }
                    }
                }
            }
        }

        let downloading = self
            .downloads
            .lock()
            .map(|g| {
                g.values()
                    .any(|s| matches!(s, DownloadState::Downloading { .. }))
            })
            .unwrap_or(false);
        if downloading {
            ctx.request_repaint_after(Duration::from_millis(350));
        } else if self.tab == Tab::Advanced {
            ctx.request_repaint_after(Duration::from_secs(1));
        }

        // --- Bottom Handy-style Status Footer ---
        egui::TopBottomPanel::bottom("handy_footer")
            .frame(
                egui::Frame::none()
                    .fill(BG_SIDEBAR)
                    .inner_margin(egui::Margin::symmetric(14.0, 8.0))
                    .stroke(egui::Stroke::new(1.0, DIVIDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (dot_color, status_text) = match &self.status {
                        Some(st) => {
                            let dot = match st.state {
                                DaemonState::Listening => egui::Color32::from_rgb(240, 88, 96),
                                DaemonState::Loading | DaemonState::Finalizing => {
                                    egui::Color32::from_rgb(240, 178, 72)
                                }
                                DaemonState::Idle => {
                                    if st.loaded_pack.is_some() {
                                        egui::Color32::from_rgb(106, 206, 134)
                                    } else {
                                        TEXT_DIM
                                    }
                                }
                            };
                            let pack = st
                                .loaded_pack
                                .as_deref()
                                .unwrap_or("Model unloaded (0 MiB)");
                            (dot, format!("TinyASR • {pack}"))
                        }
                        None => (
                            egui::Color32::from_rgb(230, 145, 78),
                            "Daemon offline".to_string(),
                        ),
                    };

                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4.0, dot_color);
                    ui.label(egui::RichText::new(status_text).size(12.0).color(TEXT_MUTED));

                    if let Some((ref msg, at)) = self.toast {
                        if at.elapsed() < Duration::from_secs(3) {
                            ui.add_space(10.0);
                            ui.label(egui::RichText::new(msg).size(11.5).color(ACCENT_BRIGHT));
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new("v0.1.0").size(12.0).color(TEXT_DIM));
                        if let Some(ref st) = self.status {
                            let total = st.daemon_footprint_mb + st.worker_footprint_mb;
                            ui.label(egui::RichText::new("•").size(12.0).color(TEXT_DIM));
                            ui.label(
                                egui::RichText::new(format!("RAM: {total:.1} MiB"))
                                    .size(12.0)
                                    .color(TEXT_MUTED),
                            );
                        }
                    });
                });
            });

        // --- Left Handy-style Navigation Sidebar ---
        egui::SidePanel::left("handy_sidebar")
            .exact_width(172.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(BG_SIDEBAR)
                    .inner_margin(egui::Margin::symmetric(14.0, 16.0))
                    .stroke(egui::Stroke::new(1.0, DIVIDER)),
            )
            .show(ctx, |ui| {
                // Brand header with custom TinyHand squircle icon + wordmark
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    if let Some(ref tex) = self.app_icon {
                        ui.add(
                            egui::Image::new(tex)
                                .fit_to_exact_size(egui::vec2(34.0, 34.0))
                                .rounding(egui::Rounding::same(8.0)),
                        );
                    }
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new("tinyhand")
                            .size(20.0)
                            .strong()
                            .color(ACCENT_BRIGHT),
                    );
                });
                ui.add_space(18.0);

                for (tab, icon, label) in [
                    (Tab::General, "✋", "General"),
                    (Tab::Models, "▦", "Models"),
                    (Tab::Advanced, "⚙", "Advanced"),
                    (Tab::About, "ⓘ", "About"),
                ] {
                    if sidebar_nav_button(ui, self.tab == tab, icon, label) {
                        if self.tab != tab {
                            self.stop_recording();
                            self.tab = tab;
                        }
                    }
                    ui.add_space(4.0);
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.label(
                        egui::RichText::new("Window exits on close\n(0 MiB idle UI RAM)")
                            .size(10.5)
                            .color(TEXT_DIM),
                    );
                });
            });

        // --- Central Content Area ---
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG_WINDOW)
                    .inner_margin(egui::Margin::symmetric(24.0, 18.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.tab {
                        Tab::General => self.render_general(ui),
                        Tab::Models => self.render_models(ui),
                        Tab::Advanced => self.render_advanced(ui),
                        Tab::About => self.render_about(ui),
                    });
            });
    }
}

impl TinyHandUi {
    fn render_general(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;

        // Read Accessibility trust from the DAEMON (avoid false positive on tinyhand-ui itself!)
        let ax_ok = self
            .status
            .as_ref()
            .map(|s| s.accessibility_trusted)
            .unwrap_or_else(|| is_accessibility_trusted(false));
        let mic_st = microphone_permission();
        if !ax_ok || mic_st != MicPermission::Authorized {
            egui::Frame::none()
                .fill(egui::Color32::from_rgba_unmultiplied(210, 130, 45, 28))
                .stroke(egui::Stroke::new(
                    1.0,
                    egui::Color32::from_rgb(175, 115, 50),
                ))
                .rounding(egui::Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new("macOS Permissions Needed")
                            .strong()
                            .color(egui::Color32::from_rgb(245, 195, 115)),
                    );
                    ui.add_space(4.0);
                    if !ax_ok {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(
                                    "Accessibility (global hotkeys & Cmd+V paste): Missing",
                                )
                                .size(12.5),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button("Grant Accessibility").clicked() {
                                        let _ = is_accessibility_trusted(true);
                                        open_accessibility_settings();
                                    }
                                },
                            );
                        });
                    }
                    if mic_st != MicPermission::Authorized {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(format!("Microphone: {mic_st:?}")).size(12.5),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button("Open Mic Settings").clicked() {
                                        request_microphone_permission();
                                        open_microphone_settings();
                                    }
                                },
                            );
                        });
                    }
                });
            ui.add_space(14.0);
        }

        // --- GENERAL SECTION ---
        section_header(ui, "GENERAL");
        settings_card(ui, |ui| {
            // Row 1: Transcribe Shortcut
            setting_row(
                ui,
                "Transcribe Shortcut",
                "Click to record any key chord (e.g. Right Option + ,) or tap a single modifier key (e.g. Right Option, Fn).",
                |ui| {
                    if reset_icon_button(ui, "Reset to Right Option + ,") {
                        self.stop_recording();
                        self.config.hotkey.shortcut = "right_option+,".to_string();
                        changed = true;
                    }
                    let is_rec = self.recording == Some(RecordTarget::Transcribe);
                    let label = if is_rec {
                        if self.live_mod_preview.is_empty() {
                            "Press keys...".to_string()
                        } else {
                            self.live_mod_preview.clone()
                        }
                    } else {
                        format_shortcut_display(&self.config.hotkey.shortcut)
                    };
                    if shortcut_pill_button(ui, &label, is_rec) {
                        self.start_recording(RecordTarget::Transcribe);
                    }
                },
            );

            card_divider(ui);

            // Row 2: Shortcut Behavior — Push-to-Talk only (Toggle mode commented out for future use)
            setting_row(
                ui,
                "Shortcut Behavior",
                "Hold the shortcut while speaking and release to paste.",
                |ui| {
                    ui.label(
                        egui::RichText::new("Hold (Push-to-Talk)")
                            .size(13.0)
                            .color(TEXT_MUTED),
                    );
                    /* Toggle mode commented out for now:
                    let current = match self.config.hotkey.mode {
                        HotkeyMode::PushToTalk => "Hold",
                        HotkeyMode::Toggle => "Toggle",
                    };
                    egui::ComboBox::from_id_salt("shortcut_behavior")
                        .width(170.0)
                        .selected_text(current)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_value(
                                    &mut self.config.hotkey.mode,
                                    HotkeyMode::PushToTalk,
                                    "Hold",
                                )
                                .changed()
                            {
                                changed = true;
                            }
                            if ui
                                .selectable_value(
                                    &mut self.config.hotkey.mode,
                                    HotkeyMode::Toggle,
                                    "Toggle",
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        });
                    */
                },
            );

            card_divider(ui);

            // Row 3: Cancel Shortcut
            setting_row(
                ui,
                "Cancel Shortcut",
                "Press while dictating to abort immediately without pasting.",
                |ui| {
                    if reset_icon_button(ui, "Reset to Escape") {
                        self.stop_recording();
                        self.config.hotkey.cancel_shortcut = "escape".to_string();
                        changed = true;
                    }
                    let is_rec = self.recording == Some(RecordTarget::Cancel);
                    let label = if is_rec {
                        if self.live_mod_preview.is_empty() {
                            "Press keys...".to_string()
                        } else {
                            self.live_mod_preview.clone()
                        }
                    } else {
                        format_shortcut_display(&self.config.hotkey.cancel_shortcut)
                    };
                    if shortcut_pill_button(ui, &label, is_rec) {
                        self.start_recording(RecordTarget::Cancel);
                    }
                },
            );
        });

        ui.add_space(16.0);

        // --- LANGUAGES SECTION ---
        section_header(ui, "LANGUAGES");
        settings_card(ui, |ui| {
            let en_ok = ModelAsset::by_id(ModelId::English).is_installed(&self.paths.models_dir);
            let bn_ok = ModelAsset::by_id(ModelId::Bengali).is_installed(&self.paths.models_dir);
            let lid_ok = ModelAsset::by_id(ModelId::TinyLid).is_installed(&self.paths.models_dir);

            setting_row(
                ui,
                "Preferred Language",
                "Switch between English, Bengali, or automatic EN/BN detection via TinyLID.",
                |ui| {
                    for (mode, label) in [
                        (LanguageMode::Auto, "Auto (EN / BN)"),
                        (LanguageMode::Bengali, "বাংলা (Bengali)"),
                        (LanguageMode::English, "English"),
                    ] {
                        if lang_chip(ui, self.config.language == mode, label) {
                            self.config.language = mode;
                            changed = true;
                        }
                    }
                },
            );

            ui.add_space(2.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let note = if en_ok && bn_ok && lid_ok {
                    "English, Bengali & Auto TinyLID packs installed offline."
                } else {
                    "Install missing packs in the Models tab for full EN/BN offline support."
                };
                ui.label(egui::RichText::new(note).size(11.5).color(TEXT_DIM));
            });
        });

        ui.add_space(16.0);

        // --- SOUND SECTION ---
        section_header(ui, "SOUND");
        settings_card(ui, |ui| {
            // Microphone picker + refresh button
            setting_row(
                ui,
                "Microphone",
                "Audio input device opened on demand during dictation.",
                |ui| {
                    if reset_icon_button(ui, "Refresh microphones") {
                        self.input_devices = list_input_devices();
                        self.set_toast("Refreshed microphones");
                    }
                    let current = self
                        .config
                        .input_device
                        .clone()
                        .unwrap_or_else(|| "Default".to_string());
                    egui::ComboBox::from_id_salt("mic_picker")
                        .width(170.0)
                        .selected_text(current)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_value(&mut self.config.input_device, None, "Default")
                                .changed()
                            {
                                changed = true;
                            }
                            for dev in &self.input_devices {
                                if ui
                                    .selectable_value(
                                        &mut self.config.input_device,
                                        Some(dev.clone()),
                                        dev,
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                        });
                },
            );

            card_divider(ui);

            // Mute While Recording
            setting_row(
                ui,
                "Mute While Recording",
                "Temporarily mutes macOS system output audio while recording and restores it automatically.",
                |ui| {
                    changed |= toggle_switch(ui, &mut self.config.mute_while_recording);
                },
            );

            card_divider(ui);

            // Audio Feedback
            setting_row(
                ui,
                "Audio Feedback",
                "Plays a subtle chime when recording starts, stops, or cancels (zero idle audio RAM).",
                |ui| {
                    changed |= toggle_switch(ui, &mut self.config.play_chimes);
                },
            );

            card_divider(ui);

            // Volume slider (dimmed when Audio Feedback is off, matching Handy)
            ui.add_enabled_ui(self.config.play_chimes, |ui| {
                setting_row(
                    ui,
                    "Volume",
                    "Volume of the start/stop audio feedback chimes.",
                    |ui| {
                        let pct = (self.config.chime_volume * 100.0).round() as i32;
                        ui.label(
                            egui::RichText::new(format!("{pct}%"))
                                .size(12.5)
                                .color(if self.config.play_chimes {
                                    TEXT_PRIMARY
                                } else {
                                    TEXT_DIM
                                }),
                        );
                        ui.add_space(6.0);
                        changed |= handy_slider(ui, &mut self.config.chime_volume, 0.0..=1.0, 140.0);
                    },
                );
            });
        });

        if changed {
            self.save_and_reload();
        }
    }

    fn render_models(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            section_header(ui, "TINYASR MODELS (ENGLISH & BENGALI)");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Download Missing").clicked() {
                    for asset in MODEL_ASSETS {
                        if !asset.is_installed(&self.paths.models_dir) {
                            start_download(
                                asset,
                                self.paths.models_dir.clone(),
                                Arc::clone(&self.downloads),
                            );
                        }
                    }
                }
            });
        });

        ui.label(
            egui::RichText::new(
                "Each INT4 pack is decompressed once on disk and streamed tensor-by-tensor at runtime. At most one pack stays in RAM.",
            )
            .size(12.0)
            .color(TEXT_MUTED),
        );
        ui.add_space(10.0);

        let dl_snapshot = self.downloads.lock().unwrap().clone();
        settings_card(ui, |ui| {
            for (idx, asset) in MODEL_ASSETS.iter().enumerate() {
                if idx > 0 {
                    card_divider(ui);
                }
                let installed = asset.is_installed(&self.paths.models_dir);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new(asset.label)
                                .size(13.5)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.label(
                            egui::RichText::new(asset.description)
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{}  •  Download {:.1} MiB  •  Disk {:.1} MiB",
                                asset.filename, asset.download_mb, asset.disk_mb
                            ))
                            .size(11.0)
                            .color(TEXT_DIM),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        match dl_snapshot.get(&asset.id) {
                            Some(DownloadState::Downloading {
                                bytes_written,
                                expected_mb,
                            }) => {
                                let mb = *bytes_written as f32 / (1024.0 * 1024.0);
                                let frac = (mb / expected_mb.max(0.1)).clamp(0.0, 1.0);
                                ui.add(
                                    egui::ProgressBar::new(frac)
                                        .fill(ACCENT)
                                        .desired_width(145.0)
                                        .text(format!("{mb:.1} / {expected_mb:.1} MiB")),
                                );
                            }
                            Some(DownloadState::Error(err)) => {
                                if ui.button("Retry").clicked() {
                                    start_download(
                                        asset,
                                        self.paths.models_dir.clone(),
                                        Arc::clone(&self.downloads),
                                    );
                                }
                                ui.label(
                                    egui::RichText::new(err)
                                        .size(11.0)
                                        .color(egui::Color32::LIGHT_RED),
                                );
                            }
                            _ => {
                                if installed {
                                    if !asset.required && ui.button("Delete").clicked() {
                                        let _ = send_ipc(
                                            &self.paths.socket_path,
                                            &IpcRequest::UnloadModel,
                                        );
                                        let _ = std::fs::remove_file(
                                            asset.local_path(&self.paths.models_dir),
                                        );
                                        self.set_toast(format!("Removed {}", asset.filename));
                                    }
                                    ui.label(
                                        egui::RichText::new("Installed")
                                            .size(12.0)
                                            .color(egui::Color32::from_rgb(106, 206, 134)),
                                    );
                                } else if ui.button("Download").clicked() {
                                    start_download(
                                        asset,
                                        self.paths.models_dir.clone(),
                                        Arc::clone(&self.downloads),
                                    );
                                }
                            }
                        }
                    });
                });
            }
        });
    }

    fn render_advanced(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;

        // --- MEMORY & PERFORMANCE ---
        section_header(ui, "MEMORY & PERFORMANCE");
        settings_card(ui, |ui| {
            // Live memory readout + Unload Now
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    if let Some(ref st) = self.status {
                        let total = st.daemon_footprint_mb + st.worker_footprint_mb;
                        ui.label(
                            egui::RichText::new(format!("Background RAM: {total:.1} MiB"))
                                .size(13.5)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "Daemon: {:.1} MiB   •   ASR Worker: {:.1} MiB ({})",
                                st.daemon_footprint_mb,
                                st.worker_footprint_mb,
                                st.loaded_pack.as_deref().unwrap_or("unloaded")
                            ))
                            .size(11.5)
                            .color(TEXT_MUTED),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new("Daemon offline")
                                .size(13.0)
                                .color(TEXT_MUTED),
                        );
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Unload Model Now").clicked() {
                        match send_ipc(&self.paths.socket_path, &IpcRequest::UnloadModel) {
                            Ok(IpcResponse::Ok { .. }) => {
                                self.set_toast("Worker terminated — RAM returned to macOS");
                                self.poll_daemon();
                            }
                            Ok(IpcResponse::Error { message }) => self.set_toast(message),
                            Err(e) => self.set_toast(e),
                            _ => {}
                        }
                    }
                });
            });

            card_divider(ui);

            // Auto-Unload Timeout
            setting_row(
                ui,
                "Unload Model After Idle",
                "Terminates the isolated ASR worker after inactivity, guaranteeing 100% OS memory reclamation. Cold reload takes ~140 ms in parallel while you speak.",
                |ui| {
                    let label = match self.config.unload_after_secs {
                        Some(0) => "Immediate (0s)",
                        Some(60) => "1 minute",
                        Some(120) => "2 minutes",
                        Some(300) => "5 minutes",
                        Some(_) => "Custom",
                        None => "Never",
                    };
                    egui::ComboBox::from_id_salt("unload_timeout")
                        .width(150.0)
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            for (val, txt) in [
                                (Some(0), "Immediate (0s)"),
                                (Some(60), "1 minute"),
                                (Some(120), "2 minutes"),
                                (Some(300), "5 minutes"),
                                (None, "Never"),
                            ] {
                                if ui
                                    .selectable_value(&mut self.config.unload_after_secs, val, txt)
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                        });
                },
            );

            card_divider(ui);

            // CPU Threads
            setting_row(
                ui,
                "Inference CPU Threads",
                "Caps TinyASR worker threads (default 4).",
                |ui| {
                    ui.label(
                        egui::RichText::new(format!("{}", self.config.threads))
                            .size(12.5)
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    let mut t = self.config.threads as f32;
                    if handy_slider(ui, &mut t, 1.0..=8.0, 120.0) {
                        self.config.threads = t.round() as usize;
                        changed = true;
                    }
                },
            );

            card_divider(ui);

            // Beam Width
            setting_row(
                ui,
                "Second-Pass Beam Width",
                "4 = highest accuracy (default), 1 = greedy fastest.",
                |ui| {
                    ui.label(
                        egui::RichText::new(format!("{}", self.config.beam_width))
                            .size(12.5)
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    let mut b = self.config.beam_width as f32;
                    if handy_slider(ui, &mut b, 1.0..=4.0, 120.0) {
                        self.config.beam_width = b.round() as usize;
                        changed = true;
                    }
                },
            );
        });

        ui.add_space(16.0);

        // --- HUD & DICTATION ---
        section_header(ui, "OVERLAY & DICTATION");
        settings_card(ui, |ui| {
            setting_row(
                ui,
                "Floating HUD Pill",
                "Shows a non-focus-stealing waveform pill while recording (destroyed when hidden).",
                |ui| {
                    changed |= toggle_switch(ui, &mut self.config.show_hud);
                },
            );
            card_divider(ui);
            setting_row(
                ui,
                "Live Preview in HUD",
                "Streams partial English & Bengali words live inside the floating pill.",
                |ui| {
                    changed |= toggle_switch(ui, &mut self.config.show_live_preview);
                },
            );
            card_divider(ui);
            setting_row(
                ui,
                "TinyPar Paragraphing",
                "Automatically formats paragraph breaks on long dictations (>300 chars).",
                |ui| {
                    changed |= toggle_switch(ui, &mut self.config.enable_tinypar);
                },
            );
            card_divider(ui);
            setting_row(
                ui,
                "Custom Hotwords",
                "Comma-separated names or jargon boosted via TinyASR context biasing.",
                |ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.custom_words_input)
                                .hint_text("TinyHand, Dhaka, Rust")
                                .desired_width(220.0),
                        )
                        .lost_focus()
                    {
                        changed = true;
                    }
                },
            );
            card_divider(ui);
            setting_row(
                ui,
                "Keep Microphone Warm",
                "Bluetooth headset fallback (keeps mic stream open; increases idle RAM and shows macOS orange dot).",
                |ui| {
                    changed |= toggle_switch(ui, &mut self.config.keep_mic_warm);
                },
            );
            card_divider(ui);
            setting_row(
                ui,
                "Launch at Login",
                "Starts TinyHand automatically via macOS LaunchAgent when you log in.",
                |ui| {
                    if toggle_switch(ui, &mut self.launch_at_login) {
                        let daemon_exe = std::env::current_exe()
                            .ok()
                            .and_then(|p| p.parent().map(|d| d.join("tinyhand")))
                            .unwrap_or_else(|| "tinyhand".into());
                        match set_launch_at_login(self.launch_at_login, &daemon_exe) {
                            Ok(()) => {
                                self.config.launch_at_login = self.launch_at_login;
                                changed = true;
                            }
                            Err(e) => {
                                self.launch_at_login = is_launch_at_login_enabled();
                                self.set_toast(e);
                            }
                        }
                    }
                },
            );
        });

        ui.add_space(16.0);

        // --- PASTE ---
        section_header(ui, "PASTE");
        settings_card(ui, |ui| {
            setting_row(
                ui,
                "Paste Method",
                "Clipboard + Cmd+V is fastest and works best with Bengali script; Direct Typing avoids clipboard entirely.",
                |ui| {
                    let txt = match self.config.paste_method {
                        PasteMethod::ClipboardCmdV => "Clipboard + Cmd+V",
                        PasteMethod::DirectTyping => "Direct Unicode Typing",
                    };
                    egui::ComboBox::from_id_salt("paste_method")
                        .width(170.0)
                        .selected_text(txt)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_value(
                                    &mut self.config.paste_method,
                                    PasteMethod::ClipboardCmdV,
                                    "Clipboard + Cmd+V",
                                )
                                .changed()
                            {
                                changed = true;
                            }
                            if ui
                                .selectable_value(
                                    &mut self.config.paste_method,
                                    PasteMethod::DirectTyping,
                                    "Direct Unicode Typing",
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        });
                },
            );
            if self.config.paste_method == PasteMethod::ClipboardCmdV {
                card_divider(ui);
                setting_row(
                    ui,
                    "Restore Clipboard",
                    "Restores your previous clipboard contents after pasting the dictation.",
                    |ui| {
                        changed |= toggle_switch(ui, &mut self.config.restore_clipboard);
                    },
                );
                card_divider(ui);
                setting_row(
                    ui,
                    "Paste Delay",
                    "Wait time before restoring clipboard (increase if an app misses pastes).",
                    |ui| {
                        ui.label(
                            egui::RichText::new(format!("{} ms", self.config.paste_delay_ms))
                                .size(12.5)
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(6.0);
                        let mut d = self.config.paste_delay_ms as f32;
                        if handy_slider(ui, &mut d, 40.0..=250.0, 120.0) {
                            self.config.paste_delay_ms = d.round() as u64;
                            changed = true;
                        }
                    },
                );
            }
        });

        if changed {
            self.save_and_reload();
        }
    }

    fn render_about(&mut self, ui: &mut egui::Ui) {
        section_header(ui, "ABOUT TINYHAND");
        settings_card(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(ref tex) = self.app_icon {
                    ui.add(
                        egui::Image::new(tex)
                            .fit_to_exact_size(egui::vec2(48.0, 48.0))
                            .rounding(egui::Rounding::same(11.0)),
                    );
                    ui.add_space(8.0);
                }
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("TinyHand v0.1.0")
                            .size(18.0)
                            .strong()
                            .color(ACCENT_BRIGHT),
                    );
                    ui.label(
                        egui::RichText::new("Ultra-low-RAM offline dictation for macOS")
                            .size(12.5)
                            .color(TEXT_MUTED),
                    );
                });
            });
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(
                    "Ultra-low-RAM offline macOS dictation powered exclusively by dkaraush/tinyasr (INT4 Zipformer2/Zapformer, Silero VAD, TinyLID, TinyPar) with pure Rust + native AppKit.",
                )
                .size(13.0)
                .color(TEXT_MUTED),
            );
            ui.add_space(10.0);
            card_divider(ui);
            setting_row(ui, "Data Directory", "Where config and TinyASR models live (zero transcript history stored).", |ui| {
                ui.label(
                    egui::RichText::new(self.paths.data_dir.to_string_lossy())
                        .size(11.5)
                        .color(TEXT_MUTED),
                );
            });
            card_divider(ui);
            setting_row(ui, "ASR Engine", "Pure Rust zero-dependency INT4 recognizer.", |ui| {
                ui.label(
                    egui::RichText::new("dkaraush/tinyasr (Apache-2.0)")
                        .size(12.0)
                        .color(TEXT_PRIMARY),
                );
            });
            card_divider(ui);
            setting_row(ui, "UI Memory Architecture", "Ephemeral child process.", |ui| {
                ui.label(
                    egui::RichText::new("Exits completely on close (0 MiB idle)")
                        .size(12.0)
                        .color(egui::Color32::from_rgb(106, 206, 134)),
                );
            });
        });
    }
}

// --- Handy-style Reusable UI Primitives ---

fn sidebar_nav_button(ui: &mut egui::Ui, active: bool, icon: &str, label: &str) -> bool {
    let desired = egui::vec2(ui.available_width(), 34.0);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    let bg = if active {
        ACCENT
    } else if resp.hovered() {
        egui::Color32::from_rgb(40, 40, 45)
    } else {
        egui::Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, egui::Rounding::same(8.0), bg);

    let text_color = if active {
        egui::Color32::WHITE
    } else {
        TEXT_PRIMARY
    };
    ui.painter().text(
        egui::pos2(rect.min.x + 14.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        icon,
        egui::FontId::proportional(14.5),
        text_color,
    );
    ui.painter().text(
        egui::pos2(rect.min.x + 38.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.5),
        text_color,
    );
    resp.clicked()
}

fn section_header(ui: &mut egui::Ui, title: &str) {
    ui.label(
        egui::RichText::new(title)
            .size(11.0)
            .strong()
            .color(TEXT_MUTED),
    );
    ui.add_space(6.0);
}

fn settings_card(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(egui::Stroke::new(1.0, BORDER_SUBTLE))
        .rounding(egui::Rounding::same(10.0))
        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
}

fn card_divider(ui: &mut egui::Ui) {
    ui.add_space(4.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, DIVIDER);
    ui.add_space(4.0);
}

fn setting_row(
    ui: &mut egui::Ui,
    title: &str,
    tooltip: &str,
    right_control: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        ui.label(egui::RichText::new(title).size(13.5).color(TEXT_PRIMARY));
        let info = ui.label(egui::RichText::new("ⓘ").size(12.0).color(TEXT_DIM));
        info.on_hover_text(tooltip);

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            right_control(ui);
        });
    });
}

fn shortcut_pill_button(ui: &mut egui::Ui, label: &str, recording: bool) -> bool {
    let text = egui::RichText::new(label)
        .size(13.0)
        .strong()
        .color(if recording {
            ACCENT_BRIGHT
        } else {
            TEXT_PRIMARY
        });
    let btn = egui::Button::new(text)
        .fill(if recording {
            egui::Color32::from_rgba_unmultiplied(198, 122, 159, 36)
        } else {
            BG_CONTROL
        })
        .stroke(egui::Stroke::new(
            if recording { 1.5 } else { 1.0 },
            if recording { ACCENT_BRIGHT } else { BORDER_CONTROL },
        ))
        .rounding(egui::Rounding::same(7.0))
        .min_size(egui::vec2(124.0, 28.0));
    ui.add(btn).clicked()
}

fn reset_icon_button(ui: &mut egui::Ui, tooltip: &str) -> bool {
    let btn = egui::Button::new(egui::RichText::new("↻").size(15.0).color(TEXT_MUTED))
        .frame(false)
        .min_size(egui::vec2(24.0, 24.0));
    ui.add(btn).on_hover_text(tooltip).clicked()
}

fn lang_chip(ui: &mut egui::Ui, active: bool, label: &str) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .size(12.5)
            .color(if active { egui::Color32::WHITE } else { TEXT_PRIMARY }),
    )
    .fill(if active { ACCENT } else { BG_CONTROL })
    .stroke(egui::Stroke::new(
        1.0,
        if active { ACCENT_BRIGHT } else { BORDER_CONTROL },
    ))
    .rounding(egui::Rounding::same(7.0))
    .min_size(egui::vec2(0.0, 26.0));
    ui.add(btn).clicked()
}

/// Sleek macOS / Handy-style pill toggle switch (white knob + rose accent track).
fn toggle_switch(ui: &mut egui::Ui, on: &mut bool) -> bool {
    let desired = egui::vec2(40.0, 22.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let how_on = ui.ctx().animate_bool_responsive(resp.id, *on);
    let radius = rect.height() * 0.5;
    let track_bg = if *on {
        ACCENT
    } else {
        egui::Color32::from_rgb(64, 64, 72)
    };
    ui.painter().rect_filled(rect, radius, track_bg);
    let knob_x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
    ui.painter().circle_filled(
        egui::pos2(knob_x, rect.center().y),
        radius - 2.5,
        egui::Color32::WHITE,
    );
    resp.changed()
}

/// Sleek Handy-style rose-accented horizontal slider.
fn handy_slider(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    width: f32,
) -> bool {
    let desired = egui::vec2(width, 20.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, egui::Sense::click_and_drag());
    let min = *range.start();
    let max = *range.end();
    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            let new_val = min + t * (max - min);
            if (*value - new_val).abs() > 1e-4 {
                *value = new_val;
                resp.mark_changed();
            }
        }
    }
    let t = ((*value - min) / (max - min).max(1e-6)).clamp(0.0, 1.0);
    let track_h = 5.0;
    let track_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(rect.width(), track_h));
    ui.painter()
        .rect_filled(track_rect, track_h * 0.5, egui::Color32::from_rgb(66, 66, 74));

    let fill_w = (rect.width() * t).max(track_h);
    let fill_rect = egui::Rect::from_min_size(track_rect.min, egui::vec2(fill_w, track_h));
    ui.painter().rect_filled(fill_rect, track_h * 0.5, ACCENT);

    let knob_x = rect.left() + rect.width() * t;
    ui.painter().circle_filled(
        egui::pos2(knob_x, rect.center().y),
        7.5,
        egui::Color32::from_rgb(205, 205, 214),
    );
    resp.changed()
}
