use std::env;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct UiConfig {
    pub lang: i32,
    pub dark_mode: bool,
    pub accent_index: i32,
    pub ui_scale_index: i32, // 0=90%, 1=100%, 2=110%, 3=120%
    pub show_welcome_on_startup: bool,
    pub show_guide_default: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            lang: 0,
            dark_mode: true,
            accent_index: 0,
            ui_scale_index: 1,
            show_welcome_on_startup: true,
            show_guide_default: false,
        }
    }
}

pub fn scale_from_index(idx: i32) -> f32 {
    match idx {
        0 => 0.90,
        2 => 1.10,
        3 => 1.20,
        _ => 1.00,
    }
}

fn config_file_path() -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("zoom-automatic").join("settings.conf"))
}

impl UiConfig {
    pub fn load() -> Self {
        let mut cfg = Self::default();
        let Some(path) = config_file_path() else {
            return cfg;
        };
        let Ok(content) = fs::read_to_string(path) else {
            return cfg;
        };

        for line in content.lines() {
            if let Some((key, val)) = line.split_once('=') {
                let v = val.trim();
                match key.trim() {
                    "lang" => {
                        if let Ok(n) = v.parse::<i32>() {
                            cfg.lang = n.clamp(0, 2);
                        }
                    }
                    "dark_mode" => cfg.dark_mode = v == "true",
                    "accent_index" => {
                        if let Ok(n) = v.parse::<i32>() {
                            cfg.accent_index = n.clamp(0, 3);
                        }
                    }
                    "ui_scale_index" => {
                        if let Ok(n) = v.parse::<i32>() {
                            cfg.ui_scale_index = n.clamp(0, 3);
                        }
                    }
                    "show_welcome_on_startup" => cfg.show_welcome_on_startup = v == "true",
                    "start_on_configure" => cfg.show_welcome_on_startup = v != "true",
                    "show_guide_default" => cfg.show_guide_default = v == "true",
                    _ => {}
                }
            }
        }
        cfg
    }

    pub fn save(&self) {
        let Some(path) = config_file_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let body = format!(
            "lang={}\ndark_mode={}\naccent_index={}\nui_scale_index={}\nshow_welcome_on_startup={}\nshow_guide_default={}\n",
            self.lang,
            self.dark_mode,
            self.accent_index,
            self.ui_scale_index,
            self.show_welcome_on_startup,
            self.show_guide_default
        );
        let _ = fs::write(path, body);
    }
}
