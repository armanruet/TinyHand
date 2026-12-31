use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::os::unix::net::UnixListener;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tinyhand_audio::{AudioCapture, ChimeKind, Resampler16k, play_chime_async};
use tinyhand_core::models::{ModelAsset, ModelId, pack_for_lang};
use tinyhand_core::worker_proto::{WorkerCommand, WorkerEvent, write_audio, write_command};
use tinyhand_core::{
    AppPaths, Config, DaemonState, DaemonStatus, IpcRequest, IpcResponse, LanguageMode,
    phys_footprint_mb,
};
use tinyhand_macos::{
    HotkeyAction, HotkeyHandle, MenuAction, activate_pid, init_app, inject_text,
    is_accessibility_trusted, mute_system_audio_begin, mute_system_audio_end, quit_app,
    run_app_loop, start_hotkey_listener, update_hud, update_tray,
};

enum CoreMsg {
    Hotkey(HotkeyAction),
    Menu(MenuAction),
    Ipc {
        req: IpcRequest,
        reply: Sender<IpcResponse>,
    },
    WorkerEv {
        worker_gen: u64,
        ev: WorkerEvent,
    },
    WorkerExited(u64),
}

enum WorkerOutbound {
    Cmd(WorkerCommand),
    Audio(Vec<f32>),
}

struct RunningWorker {
    gen_id: u64,
    child: Child,
    pid: u32,
    tx: Option<SyncSender<WorkerOutbound>>,
    pack_name: String,
    langs: Vec<String>,
    ready: bool,
    footprint_mb: f32,
    has_para: bool,
    threads: usize,
    beam: usize,
}

impl RunningWorker {
    fn send_cmd(&self, cmd: WorkerCommand) -> bool {
        self.tx
            .as_ref()
            .is_some_and(|tx| tx.try_send(WorkerOutbound::Cmd(cmd)).is_ok())
    }

    fn send_audio(&self, pcm: &[f32]) -> bool {
        if pcm.is_empty() {
            return true;
        }
        self.tx
            .as_ref()
            .is_some_and(|tx| tx.try_send(WorkerOutbound::Audio(pcm.to_vec())).is_ok())
    }
}

struct ActiveDictation {
    capture: Option<AudioCapture>,
    resampler: Resampler16k,
    raw_scratch: Vec<f32>,
    pcm16_scratch: Vec<f32>,
    /// Bounded pre-roll (~6s max at 16 kHz = 384 KB) used for parallel cold-start
    /// and seamless Auto EN/BN pack switching.
    preroll_16k: Vec<f32>,
    session_started_on_worker: bool,
    detected_lang: Option<String>,
    live_preview: String,
    pending_finish_after_ready: bool,
    switching_pack_for: Option<String>,
}

const MAX_PREROLL_SAMPLES: usize = 16_000 * 6; // 6s max = 384 KB
const MAX_IPC_LINE_BYTES: u64 = 16 * 1024;

pub fn run_daemon() -> Result<(), String> {
    let paths = AppPaths::resolve();
    paths.ensure_dirs().map_err(|e| e.to_string())?;

    if paths.socket_path.exists() {
        if tinyhand_core::ipc::send_ipc(&paths.socket_path, &IpcRequest::GetStatus).is_ok() {
            return Err("TinyHand daemon is already running".into());
        }
        let _ = std::fs::remove_file(&paths.socket_path);
    }

    let config = Config::load_or_default(&paths.config_path);
    if !paths.config_path.exists() {
        let _ = config.save(&paths.config_path);
    }

    let (tx, rx) = mpsc::channel::<CoreMsg>();

    let tx_menu = tx.clone();
    init_app(move |action| {
        let _ = tx_menu.send(CoreMsg::Menu(action));
    });

    let tx_hk = tx.clone();
    let hotkey_handle = start_hotkey_listener(&config.hotkey, move |action| {
        let _ = tx_hk.send(CoreMsg::Hotkey(action));
    });

    spawn_ipc_server(paths.socket_path.clone(), tx.clone())?;

    // Coordinator thread uses adaptive recv_timeout:
    // - 0 wakeups/sec when Idle with no warm worker (allows macOS App Nap)
    // - Single exact wakeup for idle model unload when a warm worker exists
    // - 40 ms cadence ONLY while actively dictating
    let tx_core = tx.clone();
    std::thread::Builder::new()
        .name("tinyhand-core".into())
        .spawn(move || {
            let mut daemon = DaemonCore::new(paths, config, hotkey_handle, tx_core);
            daemon.run(rx);
        })
        .map_err(|e| e.to_string())?;

    run_app_loop();
    Ok(())
}

fn spawn_ipc_server(socket_path: std::path::PathBuf, tx: Sender<CoreMsg>) -> Result<(), String> {
    let listener = UnixListener::bind(&socket_path)
        .map_err(|e| format!("failed to bind IPC socket {}: {e}", socket_path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600));
    }

    std::thread::Builder::new()
        .name("tinyhand-ipc".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

                let mut line = String::new();
                let mut limited = (&stream).take(MAX_IPC_LINE_BYTES);
                let mut reader = BufReader::new(&mut limited);
                if reader.read_line(&mut line).is_ok() && !line.trim().is_empty() {
                    let resp = match serde_json::from_str::<IpcRequest>(&line) {
                        Ok(req) => {
                            let (rtx, rrx) = mpsc::channel();
                            if tx.send(CoreMsg::Ipc { req, reply: rtx }).is_ok() {
                                rrx.recv_timeout(Duration::from_secs(3)).unwrap_or_else(|_| {
                                    IpcResponse::Error {
                                        message: "daemon timed out".into(),
                                    }
                                })
                            } else {
                                IpcResponse::Error {
                                    message: "daemon shutting down".into(),
                                }
                            }
                        }
                        Err(e) => IpcResponse::Error {
                            message: format!("bad IPC request: {e}"),
                        },
                    };
                    if let Ok(mut out) = serde_json::to_string(&resp) {
                        out.push('\n');
                        let mut s = stream;
                        let _ = s.write_all(out.as_bytes());
                        let _ = s.flush();
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

struct DaemonCore {
    paths: AppPaths,
    config: Config,
    hotkey_handle: HotkeyHandle,
    tx: Sender<CoreMsg>,
    state: DaemonState,
    worker: Option<RunningWorker>,
    next_worker_gen: u64,
    active: Option<ActiveDictation>,
    warm_capture: Option<AudioCapture>,
    hud_visible: bool,
    last_activity: Instant,
    last_error: Option<String>,
    ui_child: Arc<Mutex<Option<Child>>>,
}

impl DaemonCore {
    fn new(
        paths: AppPaths,
        config: Config,
        hotkey_handle: HotkeyHandle,
        tx: Sender<CoreMsg>,
    ) -> Self {
        for suffix in ["history.sqlite", "history.sqlite-wal", "history.sqlite-shm"] {
            let _ = std::fs::remove_file(paths.data_dir.join(suffix));
        }
        let mut core = Self {
            paths,
            config,
            hotkey_handle,
            tx,
            state: DaemonState::Idle,
            worker: None,
            next_worker_gen: 1,
            active: None,
            warm_capture: None,
            hud_visible: false,
            last_activity: Instant::now(),
            last_error: None,
            ui_child: Arc::new(Mutex::new(None)),
        };
        core.refresh_tray();
        core
    }

    fn next_timeout(&self) -> Option<Duration> {
        if self.state != DaemonState::Idle {
            return Some(Duration::from_millis(40));
        }
        if let (Some(secs), Some(_)) = (self.config.unload_after_secs, &self.worker) {
            let deadline = Duration::from_secs(secs);
            let elapsed = self.last_activity.elapsed();
            return Some(deadline.saturating_sub(elapsed).max(Duration::from_millis(50)));
        }
        // Check if UI child is open so we can reap it promptly when closed
        if let Ok(g) = self.ui_child.lock() {
            if g.is_some() {
                return Some(Duration::from_secs(2));
            }
        }
        None // Block indefinitely with 0 CPU wakeups while completely idle!
    }

    fn run(&mut self, rx: Receiver<CoreMsg>) {
        loop {
            let msg = match self.next_timeout() {
                Some(dur) => match rx.recv_timeout(dur) {
                    Ok(m) => Some(m),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                None => match rx.recv() {
                    Ok(m) => Some(m),
                    Err(_) => break,
                },
            };

            match msg {
                Some(CoreMsg::Hotkey(act)) => self.handle_hotkey(act),
                Some(CoreMsg::Menu(act)) => self.handle_menu(act),
                Some(CoreMsg::Ipc { req, reply }) => {
                    let resp = self.handle_ipc(req);
                    let _ = reply.send(resp);
                }
                Some(CoreMsg::WorkerEv { worker_gen, ev }) => {
                    // Ignore stale events from killed/swapped worker generations
                    if self.worker.as_ref().is_some_and(|w| w.gen_id == worker_gen) {
                        self.handle_worker_event(ev);
                    }
                }
                Some(CoreMsg::WorkerExited(worker_gen)) => {
                    if self.worker.as_ref().is_some_and(|w| w.gen_id == worker_gen) {
                        if let Some(mut w) = self.worker.take() {
                            w.tx = None;
                            let _ = w.child.kill();
                            let _ = w.child.wait();
                        }
                        if self.state != DaemonState::Idle {
                            self.last_error = Some("ASR worker exited unexpectedly".into());
                            self.cancel_dictation(false);
                        }
                        self.refresh_tray();
                    }
                }
                None => self.on_tick(),
            }
        }
    }

    fn reap_ui_child(&mut self) {
        if let Ok(mut guard) = self.ui_child.lock() {
            if let Some(ref mut ch) = *guard {
                if ch.try_wait().ok().flatten().is_some() {
                    *guard = None;
                }
            }
        }
    }

    fn handle_hotkey(&mut self, action: HotkeyAction) {
        match action {
            HotkeyAction::Start => {
                if self.state == DaemonState::Idle {
                    self.start_dictation();
                }
            }
            HotkeyAction::Stop => {
                if matches!(self.state, DaemonState::Listening | DaemonState::Loading) {
                    self.finish_dictation();
                }
            }
            HotkeyAction::Toggle => match self.state {
                DaemonState::Idle => self.start_dictation(),
                DaemonState::Listening | DaemonState::Loading => self.finish_dictation(),
                DaemonState::Finalizing => {}
            },
            HotkeyAction::Cancel => {
                if self.state != DaemonState::Idle {
                    self.cancel_dictation(true);
                }
            }
        }
    }

    fn handle_menu(&mut self, action: MenuAction) {
        match action {
            MenuAction::ToggleDictation => self.handle_hotkey(HotkeyAction::Toggle),
            MenuAction::SetMode(mode) => {
                self.config.hotkey.mode = mode;
                self.hotkey_handle.update(&self.config.hotkey);
                let _ = self.config.save(&self.paths.config_path);
                self.refresh_tray();
            }
            MenuAction::SetLanguage(mode) => {
                self.config.language = mode;
                let _ = self.config.save(&self.paths.config_path);
                self.refresh_tray();
            }
            MenuAction::UnloadModel => {
                if self.state == DaemonState::Idle {
                    self.unload_worker();
                }
            }
            MenuAction::OpenSettings => self.spawn_ui("settings"),
            MenuAction::OpenModels => self.spawn_ui("models"),
            MenuAction::Quit => self.shutdown(),
        }
    }

    fn handle_ipc(&mut self, req: IpcRequest) -> IpcResponse {
        self.reap_ui_child();
        match req {
            IpcRequest::GetStatus => IpcResponse::Status(self.build_status()),
            IpcRequest::ReloadConfig => {
                self.config = Config::load_or_default(&self.paths.config_path);
                self.hotkey_handle.update(&self.config.hotkey);
                if !self.config.keep_mic_warm {
                    self.warm_capture = None;
                }
                if self.state == DaemonState::Idle {
                    let want_para = self.config.enable_tinypar
                        && ModelAsset::by_id(ModelId::TinyPar).is_installed(&self.paths.models_dir);
                    let want_threads = self.config.threads.clamp(1, 8);
                    let want_beam = self.config.beam_width.clamp(1, 8);
                    if let Some(ref w) = self.worker {
                        if w.has_para != want_para || w.threads != want_threads || w.beam != want_beam
                        {
                            self.unload_worker();
                        }
                    }
                }
                self.refresh_tray();
                IpcResponse::Ok { message: None }
            }
            IpcRequest::UnloadModel => {
                if self.state == DaemonState::Idle {
                    self.unload_worker();
                    IpcResponse::Ok {
                        message: Some("Model unloaded".into()),
                    }
                } else {
                    IpcResponse::Error {
                        message: "Cannot unload while dictating".into(),
                    }
                }
            }
            IpcRequest::SetLanguage { mode } => {
                self.config.language = mode;
                let _ = self.config.save(&self.paths.config_path);
                self.refresh_tray();
                IpcResponse::Ok { message: None }
            }
            IpcRequest::ToggleDictation => {
                self.handle_hotkey(HotkeyAction::Toggle);
                IpcResponse::Ok { message: None }
            }
            IpcRequest::StartDictation => {
                self.handle_hotkey(HotkeyAction::Start);
                IpcResponse::Ok { message: None }
            }
            IpcRequest::StopDictation => {
                self.handle_hotkey(HotkeyAction::Stop);
                IpcResponse::Ok { message: None }
            }
            IpcRequest::CancelDictation => {
                self.handle_hotkey(HotkeyAction::Cancel);
                IpcResponse::Ok { message: None }
            }
            IpcRequest::Quit => {
                self.shutdown();
                IpcResponse::Ok { message: None }
            }
        }
    }

    fn available_installed_langs(&self) -> Vec<String> {
        let mut out = Vec::new();
        if ModelAsset::by_id(ModelId::English).is_installed(&self.paths.models_dir) {
            out.push("en".to_string());
        }
        if ModelAsset::by_id(ModelId::Bengali).is_installed(&self.paths.models_dir) {
            out.push("bn".to_string());
        }
        out
    }

    fn choose_pack_for_start(&self) -> Result<(&'static ModelAsset, String), String> {
        let vad = ModelAsset::by_id(ModelId::SileroVad);
        if !vad.is_installed(&self.paths.models_dir) {
            return Err("Silero VAD is not installed. Open Models to download it.".into());
        }

        match self.config.language {
            LanguageMode::English => {
                let pack = ModelAsset::by_id(ModelId::English);
                if !pack.is_installed(&self.paths.models_dir) {
                    return Err("English pack is not installed. Open Models to download it.".into());
                }
                Ok((pack, "en".into()))
            }
            LanguageMode::Bengali => {
                let pack = ModelAsset::by_id(ModelId::Bengali);
                if !pack.is_installed(&self.paths.models_dir) {
                    return Err("Bengali pack is not installed. Open Models to download it.".into());
                }
                Ok((pack, "bn".into()))
            }
            LanguageMode::Auto => {
                if let Some(ref w) = self.worker {
                    if w.pack_name == ModelAsset::by_id(ModelId::Bengali).filename {
                        return Ok((ModelAsset::by_id(ModelId::Bengali), "auto".into()));
                    }
                    if w.pack_name == ModelAsset::by_id(ModelId::English).filename {
                        return Ok((ModelAsset::by_id(ModelId::English), "auto".into()));
                    }
                }
                if ModelAsset::by_id(ModelId::English).is_installed(&self.paths.models_dir) {
                    Ok((ModelAsset::by_id(ModelId::English), "auto".into()))
                } else if ModelAsset::by_id(ModelId::Bengali).is_installed(&self.paths.models_dir) {
                    Ok((ModelAsset::by_id(ModelId::Bengali), "auto".into()))
                } else {
                    Err(
                        "No language pack installed. Open Models to download English or Bengali."
                            .into(),
                    )
                }
            }
        }
    }

    fn start_dictation(&mut self) {
        let (target_pack, lang_mode_str) = match self.choose_pack_for_start() {
            Ok(v) => v,
            Err(e) => {
                self.last_error = Some(e);
                self.refresh_tray();
                self.spawn_ui("models");
                return;
            }
        };

        let capture = if let Some(mut warm) = self.warm_capture.take() {
            let mut discard = Vec::new();
            warm.drain_into(&mut discard);
            warm
        } else {
            match AudioCapture::start(self.config.input_device.as_deref()) {
                Ok(c) => c,
                Err(e) => {
                    self.last_error = Some(e);
                    self.refresh_tray();
                    return;
                }
            }
        };
        let sr = capture.sample_rate();

        self.last_error = None;
        self.last_activity = Instant::now();

        let want_para = self.config.enable_tinypar
            && ModelAsset::by_id(ModelId::TinyPar).is_installed(&self.paths.models_dir);
        let want_threads = self.config.threads.clamp(1, 8);
        let want_beam = self.config.beam_width.clamp(1, 8);

        let need_new_worker = match &self.worker {
            Some(w) => {
                w.pack_name != target_pack.filename
                    || w.has_para != want_para
                    || w.threads != want_threads
                    || w.beam != want_beam
            }
            None => true,
        };

        if need_new_worker {
            self.unload_worker();
            if let Err(e) = self.spawn_worker(target_pack, want_para) {
                self.last_error = Some(e);
                drop(capture);
                self.refresh_tray();
                return;
            }
        }

        // Start audio feedback & mute only after capture and worker spawn both succeeded
        if self.config.play_chimes {
            play_chime_async(ChimeKind::Start, self.config.chime_volume);
        }
        if self.config.mute_while_recording {
            mute_system_audio_begin();
        }

        let worker_ready = self.worker.as_ref().is_some_and(|w| w.ready);
        self.state = if worker_ready {
            DaemonState::Listening
        } else {
            DaemonState::Loading
        };

        let preroll_cap = if !worker_ready || lang_mode_str == "auto" {
            16_000 * 2
        } else {
            0
        };
        let mut active = ActiveDictation {
            capture: Some(capture),
            resampler: Resampler16k::new(sr),
            raw_scratch: Vec::with_capacity(4096),
            pcm16_scratch: Vec::with_capacity(2048),
            preroll_16k: Vec::with_capacity(preroll_cap),
            session_started_on_worker: false,
            detected_lang: self.config.language.as_lang_code().map(str::to_string),
            live_preview: String::new(),
            pending_finish_after_ready: false,
            switching_pack_for: None,
        };

        if worker_ready {
            self.send_start_session(&mut active, &lang_mode_str);
        }

        self.hotkey_handle.set_dictating(true);
        self.active = Some(active);
        self.update_hud_now(0.0);
        self.refresh_tray();
    }

    fn send_start_session(&mut self, active: &mut ActiveDictation, lang_mode: &str) {
        let avail = self.available_installed_langs();
        if let Some(ref w) = self.worker {
            let cmd = WorkerCommand::StartSession {
                lang_mode: lang_mode.to_string(),
                available_langs: avail,
                custom_words: self.config.custom_words.clone(),
            };
            if w.send_cmd(cmd) {
                active.session_started_on_worker = true;
                if !active.preroll_16k.is_empty() {
                    let _ = w.send_audio(&active.preroll_16k);
                    if lang_mode != "auto" {
                        active.preroll_16k.clear();
                    }
                }
            }
        }
    }

    fn finish_dictation(&mut self) {
        let session_started = {
            let Some(ref mut active) = self.active else {
                return;
            };
            if let Some(mut cap) = active.capture.take() {
                active.raw_scratch.clear();
                cap.drain_into(&mut active.raw_scratch);
                active.pcm16_scratch.clear();
                active
                    .resampler
                    .process(&active.raw_scratch, &mut active.pcm16_scratch);
                if !active.pcm16_scratch.is_empty() {
                    if active.preroll_16k.len() + active.pcm16_scratch.len() <= MAX_PREROLL_SAMPLES
                    {
                        active.preroll_16k.extend_from_slice(&active.pcm16_scratch);
                    }
                    if active.session_started_on_worker {
                        if let Some(ref w) = self.worker {
                            let _ = w.send_audio(&active.pcm16_scratch);
                        }
                    }
                }
                if self.config.keep_mic_warm {
                    self.warm_capture = Some(cap);
                } else {
                    drop(cap);
                }
            }
            if !active.session_started_on_worker {
                active.pending_finish_after_ready = true;
            }
            active.session_started_on_worker
        };

        if self.config.mute_while_recording {
            mute_system_audio_end();
        }
        if self.config.play_chimes {
            play_chime_async(ChimeKind::Stop, self.config.chime_volume);
        }

        self.state = DaemonState::Finalizing;
        self.update_hud_now(0.0);
        self.refresh_tray();

        if session_started {
            if let Some(ref w) = self.worker {
                let _ = w.send_cmd(WorkerCommand::Finish);
            }
        }
    }

    fn cancel_dictation(&mut self, play_sound: bool) {
        if let Some(mut active) = self.active.take() {
            if let Some(cap) = active.capture.take() {
                if self.config.keep_mic_warm {
                    self.warm_capture = Some(cap);
                } else {
                    drop(cap);
                }
            }
        }
        if let Some(ref w) = self.worker {
            if w.ready {
                let _ = w.send_cmd(WorkerCommand::Cancel);
            }
        }
        if self.config.mute_while_recording {
            mute_system_audio_end();
        }
        if play_sound && self.config.play_chimes {
            play_chime_async(ChimeKind::Cancel, self.config.chime_volume);
        }
        self.hotkey_handle.set_dictating(false);
        self.state = DaemonState::Idle;
        self.last_activity = Instant::now();
        self.hide_hud_if_visible();
        self.refresh_tray();
    }

    fn on_tick(&mut self) {
        self.reap_ui_child();

        let mut hud_level = 0.0f32;
        if let Some(ref mut active) = self.active {
            if let Some(ref mut cap) = active.capture {
                hud_level = cap.level();
                active.raw_scratch.clear();
                cap.drain_into(&mut active.raw_scratch);
                if !active.raw_scratch.is_empty() {
                    active.pcm16_scratch.clear();
                    active
                        .resampler
                        .process(&active.raw_scratch, &mut active.pcm16_scratch);
                    if !active.pcm16_scratch.is_empty() {
                        let need_preroll = !active.session_started_on_worker
                            || (self.config.language == LanguageMode::Auto
                                && active.detected_lang.is_none());
                        if need_preroll
                            && active.preroll_16k.len() + active.pcm16_scratch.len()
                                <= MAX_PREROLL_SAMPLES
                        {
                            active.preroll_16k.extend_from_slice(&active.pcm16_scratch);
                        }
                        if active.session_started_on_worker {
                            if let Some(ref w) = self.worker {
                                let _ = w.send_audio(&active.pcm16_scratch);
                            }
                        }
                    }
                }
            }
        }

        if self.state != DaemonState::Idle {
            self.update_hud_now(hud_level);
        } else if let (Some(secs), Some(_)) = (self.config.unload_after_secs, &self.worker) {
            if self.last_activity.elapsed() >= Duration::from_secs(secs) {
                self.unload_worker();
            }
        }
    }

    fn handle_worker_event(&mut self, ev: WorkerEvent) {
        match ev {
            WorkerEvent::Ready {
                pack_name,
                langs,
                pid,
                footprint_mb,
            } => {
                if let Some(ref mut w) = self.worker {
                    if w.pid == pid {
                        w.pack_name = pack_name;
                        w.langs = langs;
                        w.ready = true;
                        w.footprint_mb = footprint_mb;
                    }
                }
                if let Some(mut active) = self.active.take() {
                    let lang_mode = if let Some(forced) = active.switching_pack_for.take() {
                        active.detected_lang = Some(forced.clone());
                        forced
                    } else {
                        match self.config.language {
                            LanguageMode::English => "en".into(),
                            LanguageMode::Bengali => "bn".into(),
                            LanguageMode::Auto => "auto".into(),
                        }
                    };
                    self.send_start_session(&mut active, &lang_mode);
                    if active.pending_finish_after_ready {
                        active.pending_finish_after_ready = false;
                        self.state = DaemonState::Finalizing;
                        if let Some(ref w) = self.worker {
                            let _ = w.send_cmd(WorkerCommand::Finish);
                        }
                    } else {
                        self.state = DaemonState::Listening;
                    }
                    self.active = Some(active);
                }
                self.refresh_tray();
            }
            WorkerEvent::Pong { footprint_mb } => {
                if let Some(ref mut w) = self.worker {
                    w.footprint_mb = footprint_mb;
                }
            }
            WorkerEvent::DetectedLang { lang } => {
                if let Some(ref mut active) = self.active {
                    active.detected_lang = Some(lang);
                    active.preroll_16k.clear();
                    active.preroll_16k.shrink_to_fit();
                }
            }
            WorkerEvent::NeedPackSwitch { target_lang } => {
                if let Some(target_pack) = pack_for_lang(&target_lang) {
                    if target_pack.is_installed(&self.paths.models_dir) {
                        let want_para = self.config.enable_tinypar
                            && ModelAsset::by_id(ModelId::TinyPar)
                                .is_installed(&self.paths.models_dir);
                        let was_finalizing = self.state == DaemonState::Finalizing;
                        self.unload_worker();
                        if let Some(ref mut active) = self.active {
                            active.session_started_on_worker = false;
                            active.switching_pack_for = Some(target_lang);
                            active.pending_finish_after_ready = was_finalizing;
                        }
                        if !was_finalizing {
                            self.state = DaemonState::Loading;
                        }
                        if let Err(e) = self.spawn_worker(target_pack, want_para) {
                            self.last_error = Some(e);
                            self.cancel_dictation(false);
                        }
                        self.refresh_tray();
                        return;
                    }
                }
                // Target pack unavailable: abort cleanly instead of wedging in Finalizing
                self.last_error = Some(format!(
                    "Detected language '{target_lang}' is not installed."
                ));
                self.cancel_dictation(false);
            }
            WorkerEvent::Partial {
                committed,
                open,
                tail,
            } => {
                if let Some(ref mut active) = self.active {
                    let mut preview = String::new();
                    for part in [committed, open, tail] {
                        let t = part.trim();
                        if !t.is_empty() {
                            if !preview.is_empty() {
                                preview.push(' ');
                            }
                            preview.push_str(t);
                        }
                    }
                    active.live_preview = preview;
                }
            }
            WorkerEvent::Final {
                text,
                lang: _,
                footprint_mb,
            } => {
                if let Some(ref mut w) = self.worker {
                    w.footprint_mb = footprint_mb;
                }
                self.hotkey_handle.set_dictating(false);
                self.active = None;
                self.state = DaemonState::Idle;
                self.last_activity = Instant::now();
                self.hide_hud_if_visible();

                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    let paste_text = trimmed.to_string();
                    let method = self.config.paste_method;
                    let delay = self.config.paste_delay_ms;
                    let restore = self.config.restore_clipboard;
                    std::thread::spawn(move || {
                        inject_text(&paste_text, method, delay, restore);
                    });
                }

                if self.config.unload_after_secs == Some(0) {
                    self.unload_worker();
                }
                self.refresh_tray();
            }
            WorkerEvent::Error { message } => {
                self.last_error = Some(message);
                if self.state != DaemonState::Idle {
                    self.cancel_dictation(false);
                }
                self.refresh_tray();
            }
        }
    }

    fn spawn_worker(&mut self, pack: &ModelAsset, with_para: bool) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut child = Command::new(exe)
            .arg("--worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("failed to spawn ASR worker: {e}"))?;

        let worker_gen = self.next_worker_gen;
        self.next_worker_gen = self.next_worker_gen.wrapping_add(1);
        let pid = child.id();
        let stdin = child.stdin.take().ok_or("worker stdin missing")?;
        let stdout = child.stdout.take().ok_or("worker stdout missing")?;

        let threads = self.config.threads.clamp(1, 8);
        let beam = self.config.beam_width.clamp(1, 8);
        let lid_asset = ModelAsset::by_id(ModelId::TinyLid);
        let lid_path = if lid_asset.is_installed(&self.paths.models_dir) {
            Some(
                lid_asset
                    .local_path(&self.paths.models_dir)
                    .to_string_lossy()
                    .into(),
            )
        } else {
            None
        };

        let init = WorkerCommand::Init {
            pack_path: pack.local_path(&self.paths.models_dir).to_string_lossy().into(),
            pack_name: pack.filename.to_string(),
            vad_path: ModelAsset::by_id(ModelId::SileroVad)
                .local_path(&self.paths.models_dir)
                .to_string_lossy()
                .into(),
            para_path: if with_para {
                Some(
                    ModelAsset::by_id(ModelId::TinyPar)
                        .local_path(&self.paths.models_dir)
                        .to_string_lossy()
                        .into(),
                )
            } else {
                None
            },
            lid_path,
            threads,
            beam,
        };

        // Dedicated non-blocking writer thread prevents pipe backpressure from stalling daemon
        let (wtx, wrx) = mpsc::sync_channel::<WorkerOutbound>(64);
        wtx.send(WorkerOutbound::Cmd(init))
            .map_err(|e| e.to_string())?;
        std::thread::Builder::new()
            .name("tinyhand-worker-tx".into())
            .spawn(move || {
                let mut writer = BufWriter::new(stdin);
                while let Ok(msg) = wrx.recv() {
                    let res = match msg {
                        WorkerOutbound::Cmd(cmd) => write_command(&mut writer, &cmd),
                        WorkerOutbound::Audio(pcm) => write_audio(&mut writer, &pcm),
                    };
                    if res.is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;

        // Background stdout reader tagged with worker_gen
        let tx_ev = self.tx.clone();
        std::thread::Builder::new()
            .name("tinyhand-worker-rx".into())
            .spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    match serde_json::from_str::<WorkerEvent>(&line) {
                        Ok(ev) => {
                            if tx_ev
                                .send(CoreMsg::WorkerEv { worker_gen, ev })
                                .is_err()
                            {
                                break;
                            }
                        }
                        Err(e) => {
                            eprintln!("[tinyhand] ignoring malformed worker stdout: {e}");
                        }
                    }
                }
                let _ = tx_ev.send(CoreMsg::WorkerExited(worker_gen));
            })
            .map_err(|e| e.to_string())?;

        self.worker = Some(RunningWorker {
            gen_id: worker_gen,
            child,
            pid,
            tx: Some(wtx),
            pack_name: pack.filename.to_string(),
            langs: Vec::new(),
            ready: false,
            footprint_mb: 0.0,
            has_para: with_para,
            threads,
            beam,
        });
        Ok(())
    }

    fn unload_worker(&mut self) {
        if let Some(mut w) = self.worker.take() {
            // Drop writer channel first so tinyhand-worker-tx exits immediately without blocking
            w.tx = None;
            let _ = w.child.kill();
            let _ = w.child.wait();
        }
        self.refresh_tray();
    }

    fn spawn_ui(&mut self, tab: &str) {
        if let Ok(mut guard) = self.ui_child.lock() {
            if let Some(ref mut ch) = *guard {
                if ch.try_wait().ok().flatten().is_none() {
                    activate_pid(ch.id());
                    return;
                }
                *guard = None;
            }
            let exe = match std::env::current_exe() {
                Ok(p) => p,
                Err(_) => return,
            };
            let ui_bin = exe
                .parent()
                .map(|d| d.join("tinyhand-ui"))
                .unwrap_or_else(|| "tinyhand-ui".into());
            if let Ok(child) = Command::new(ui_bin).arg("--tab").arg(tab).spawn() {
                *guard = Some(child);
            }
        }
    }

    fn hide_hud_if_visible(&mut self) {
        if self.hud_visible {
            self.hud_visible = false;
            update_hud(DaemonState::Idle, 0.0, "", "");
        }
    }

    fn update_hud_now(&mut self, level: f32) {
        if !self.config.show_hud {
            self.hide_hud_if_visible();
            return;
        }
        self.hud_visible = true;
        let badge = if let Some(ref a) = self.active {
            match a.detected_lang.as_deref() {
                Some("en") => "EN",
                Some("bn") => "BN",
                _ => "AUTO",
            }
        } else {
            match self.config.language {
                LanguageMode::English => "EN",
                LanguageMode::Bengali => "BN",
                LanguageMode::Auto => "AUTO",
            }
        };
        let preview = if self.config.show_live_preview {
            self.active
                .as_ref()
                .map(|a| a.live_preview.as_str())
                .unwrap_or("")
        } else {
            ""
        };
        update_hud(self.state, level, badge, preview);
    }

    fn build_status(&self) -> DaemonStatus {
        let daemon_mb = phys_footprint_mb();
        let (loaded_pack, worker_pid, worker_mb) = match &self.worker {
            Some(w) => (Some(w.pack_name.clone()), Some(w.pid), w.footprint_mb),
            None => (None, None, 0.0),
        };
        DaemonStatus {
            state: self.state,
            language_mode: self.config.language,
            loaded_pack,
            worker_pid,
            daemon_footprint_mb: daemon_mb,
            worker_footprint_mb: worker_mb,
            accessibility_trusted: is_accessibility_trusted(false),
            hotkey_tap_active: self.hotkey_handle.is_tap_active(),
            last_key_debug: self.hotkey_handle.last_key_debug(),
            last_error: self.last_error.clone(),
        }
    }

    fn refresh_tray(&mut self) {
        let daemon_mb = phys_footprint_mb();
        let summary = if let Some(ref err) = self.last_error {
            format!("Notice: {err}")
        } else if let Some(ref w) = self.worker {
            let total = daemon_mb + w.footprint_mb;
            let state_str = match self.state {
                DaemonState::Idle => "Ready",
                DaemonState::Loading => "Loading",
                DaemonState::Listening => "Listening",
                DaemonState::Finalizing => "Transcribing",
            };
            format!("{state_str} • {} • {:.0} MiB", w.pack_name, total)
        } else {
            format!("Idle • Model unloaded • {:.1} MiB", daemon_mb)
        };
        update_tray(
            self.state,
            self.config.language,
            self.config.hotkey.mode,
            &summary,
        );
    }

    fn shutdown(&mut self) {
        mute_system_audio_end();
        self.warm_capture = None;
        self.unload_worker();
        if let Ok(mut guard) = self.ui_child.lock() {
            if let Some(mut ch) = guard.take() {
                let _ = ch.try_wait();
            }
        }
        let _ = std::fs::remove_file(&self.paths.socket_path);
        quit_app();
    }
}
