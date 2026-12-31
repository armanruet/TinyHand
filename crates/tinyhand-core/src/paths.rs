use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub models_dir: PathBuf,
    pub config_path: PathBuf,
    pub socket_path: PathBuf,
    pub ui_pid_path: PathBuf,
}

impl AppPaths {
    pub fn resolve() -> Self {
        let data_dir = if let Ok(custom) = std::env::var("TINYHAND_DATA_DIR") {
            PathBuf::from(custom)
        } else if let Ok(home) = std::env::var("HOME") {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("TinyHand")
        } else {
            PathBuf::from(".tinyhand")
        };

        let models_dir = data_dir.join("models");
        let config_path = data_dir.join("config.toml");
        let socket_path = data_dir.join("daemon.sock");
        let ui_pid_path = data_dir.join("ui.pid");

        Self {
            data_dir,
            models_dir,
            config_path,
            socket_path,
            ui_pid_path,
        }
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.models_dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.data_dir, std::fs::Permissions::from_mode(0o700));
        }
        Ok(())
    }
}
