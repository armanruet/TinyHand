use std::path::{Path, PathBuf};

const LABEL: &str = "com.tinyhand.app";

fn plist_path() -> Result<PathBuf, String> {
    let home = std::env::var("HOME").map_err(|_| "HOME not set".to_string())?;
    Ok(PathBuf::from(home)
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{LABEL}.plist")))
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn is_launch_at_login_enabled() -> bool {
    plist_path().map(|p| p.exists()).unwrap_or(false)
}

pub fn set_launch_at_login(enabled: bool, daemon_exe: &Path) -> Result<(), String> {
    let path = plist_path()?;
    if !enabled {
        if path.exists() {
            std::fs::remove_file(&path)
                .map_err(|e| format!("failed to remove LaunchAgent: {e}"))?;
        }
        return Ok(());
    }
    let canonical = daemon_exe
        .canonicalize()
        .map_err(|e| format!("cannot resolve TinyHand binary path: {e}"))?;
    if !canonical.is_absolute() {
        return Err("LaunchAgent binary path must be absolute".into());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let exe_escaped = xml_escape(&canonical.to_string_lossy());
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe_escaped}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <false/>
</dict>
</plist>
"#
    );
    std::fs::write(&path, plist).map_err(|e| format!("failed to write LaunchAgent: {e}"))?;
    Ok(())
}
