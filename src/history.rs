use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct EpisodeProgress {
    pub position_sec: f64,
    pub duration_sec: f64,
    pub watched: bool,
    pub last_played_unix: u64,
}

impl EpisodeProgress {
    pub fn ratio(&self) -> f32 {
        if self.duration_sec <= 0.0 {
            return 0.0;
        }
        (self.position_sec / self.duration_sec).clamp(0.0, 1.0) as f32
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub auto_next: bool,
    pub auto_resume: bool,
    pub skip_intro_sec: f64,
    pub default_volume: f64,
    pub hwdec: bool,
    pub always_on_top: bool,
    pub custom_mpv_path: String,
    pub last_folder: Option<String>,
    pub last_episode_by_folder: HashMap<String, String>,
    pub episodes: HashMap<String, EpisodeProgress>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            auto_next: true,
            auto_resume: true,
            skip_intro_sec: 85.0,
            default_volume: 100.0,
            hwdec: true,
            always_on_top: false,
            custom_mpv_path: String::new(),
            last_folder: None,
            last_episode_by_folder: HashMap::new(),
            episodes: HashMap::new(),
        }
    }
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        let base = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("serin-player");
        let _ = fs::create_dir_all(&base);
        base.join("history.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(content) = fs::read_to_string(&path) {
            if let Ok(cfg) = serde_json::from_str::<AppConfig>(&content) {
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let path = Self::config_path();
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }

    pub fn episode_key(path: &Path) -> String {
        path.to_string_lossy().to_string()
    }

    pub fn update_progress(&mut self, path: &Path, position: f64, duration: f64) {
        if duration <= 1.0 {
            return;
        }
        let key = Self::episode_key(path);
        let entry = self.episodes.entry(key).or_default();
        entry.position_sec = position.max(0.0);
        entry.duration_sec = duration;
        if position / duration >= 0.90 {
            entry.watched = true;
        }
        entry.last_played_unix = current_unix_secs();
    }

    pub fn toggle_watched(&mut self, path: &Path) {
        let key = Self::episode_key(path);
        let entry = self.episodes.entry(key).or_default();
        entry.watched = !entry.watched;
        if entry.watched && entry.duration_sec > 0.0 {
            entry.position_sec = entry.duration_sec;
        } else if !entry.watched {
            entry.position_sec = 0.0;
        }
        entry.last_played_unix = current_unix_secs();
    }

    pub fn get_progress(&self, path: &Path) -> Option<&EpisodeProgress> {
        self.episodes.get(&Self::episode_key(path))
    }

    pub fn record_last_episode(&mut self, folder: &Path, episode: &Path) {
        let folder_key = folder.to_string_lossy().to_string();
        self.last_folder = Some(folder_key.clone());
        self.last_episode_by_folder
            .insert(folder_key, episode.to_string_lossy().to_string());
    }

    pub fn last_episode_for(&self, folder: &Path) -> Option<PathBuf> {
        let folder_key = folder.to_string_lossy().to_string();
        self.last_episode_by_folder.get(&folder_key).map(PathBuf::from)
    }
}

fn current_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
