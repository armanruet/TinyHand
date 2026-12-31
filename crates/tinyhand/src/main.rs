mod daemon;
mod worker;

use tinyhand_core::ipc::{IpcRequest, IpcResponse, send_ipc};
use tinyhand_core::{AppPaths, LanguageMode};

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--worker") {
        if let Err(e) = worker::run_worker() {
            eprintln!("[tinyhand-worker] fatal: {e}");
            std::process::exit(1);
        }
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--ctl") {
        let cmd = args.get(pos + 1).map(String::as_str).unwrap_or("status");
        let paths = AppPaths::resolve();
        let req = match cmd {
            "status" => IpcRequest::GetStatus,
            "toggle" => IpcRequest::ToggleDictation,
            "start" => IpcRequest::StartDictation,
            "stop" => IpcRequest::StopDictation,
            "cancel" => IpcRequest::CancelDictation,
            "unload" => IpcRequest::UnloadModel,
            "reload" => IpcRequest::ReloadConfig,
            "quit" => IpcRequest::Quit,
            "lang" => {
                let l = args.get(pos + 2).map(String::as_str).unwrap_or("en");
                let mode = match l {
                    "bn" | "bengali" => LanguageMode::Bengali,
                    "auto" => LanguageMode::Auto,
                    _ => LanguageMode::English,
                };
                IpcRequest::SetLanguage { mode }
            }
            other => {
                eprintln!(
                    "Unknown --ctl command '{other}'. Valid: status | toggle | start | stop | cancel | unload | reload | lang <en|bn|auto> | quit"
                );
                std::process::exit(2);
            }
        };
        match send_ipc(&paths.socket_path, &req) {
            Ok(IpcResponse::Status(st)) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&st).unwrap_or_else(|_| format!("{st:?}"))
                );
            }
            Ok(IpcResponse::Ok { message }) => {
                if let Some(m) = message {
                    println!("{m}");
                } else {
                    println!("OK");
                }
            }
            Ok(IpcResponse::Error { message }) => {
                eprintln!("Error: {message}");
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return;
    }

    if let Err(e) = daemon::run_daemon() {
        eprintln!("[tinyhand] {e}");
        std::process::exit(1);
    }
}
