use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};

pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "avi", "webm", "mov", "m4v", "ts", "m2ts", "flv", "wmv", "ogv", "mpg", "mpeg",
];

#[derive(Debug, Clone)]
pub struct Episode {
    pub path: PathBuf,
    pub display_name: String,
    pub file_name: String,
    pub folder_name: String,
    pub size_bytes: u64,
}

impl Episode {
    pub fn from_path(path: PathBuf) -> Self {
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let display_name = path
            .file_stem()
            .map(|n| clean_display_name(&n.to_string_lossy()))
            .unwrap_or_else(|| file_name.clone());
        let folder_name = path
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let size_bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);

        Self {
            path,
            display_name,
            file_name,
            folder_name,
            size_bytes,
        }
    }

    pub fn formatted_size(&self) -> String {
        let mb = self.size_bytes as f64 / (1024.0 * 1024.0);
        if mb >= 1024.0 {
            format!("{:.2} GB", mb / 1024.0)
        } else {
            format!("{:.0} MB", mb)
        }
    }
}

pub fn is_video_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| {
            let lower = ext.to_ascii_lowercase();
            VIDEO_EXTENSIONS.iter().any(|&v| v == lower)
        })
        .unwrap_or(false)
}

pub fn scan_folder(root: &Path) -> Vec<Episode> {
    let mut files = Vec::new();
    collect_videos_recursive(root, &mut files, 0);
    files.sort_by(|a, b| natural_cmp(&a.file_name, &b.file_name));
    files
}

fn collect_videos_recursive(dir: &Path, out: &mut Vec<Episode>, depth: usize) {
    if depth > 6 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_videos_recursive(&path, out, depth + 1);
        } else if path.is_file() && is_video_file(&path) {
            out.push(Episode::from_path(path));
        }
    }
}

pub fn clean_display_name(raw: &str) -> String {
    raw.replace(['_', '.'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Natural sort comparison so "Ep 2" comes before "Ep 10" and "S01E03" before "S01E11".
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ia = a.chars().peekable();
    let mut ib = b.chars().peekable();

    loop {
        match (ia.peek(), ib.peek()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&ca), Some(&cb)) => {
                if ca.is_ascii_digit() && cb.is_ascii_digit() {
                    let mut sa = String::new();
                    while let Some(&c) = ia.peek() {
                        if c.is_ascii_digit() {
                            sa.push(c);
                            ia.next();
                        } else {
                            break;
                        }
                    }
                    let mut sb = String::new();
                    while let Some(&c) = ib.peek() {
                        if c.is_ascii_digit() {
                            sb.push(c);
                            ib.next();
                        } else {
                            break;
                        }
                    }
                    let na = sa.trim_start_matches('0');
                    let nb = sb.trim_start_matches('0');
                    let ord = na.len().cmp(&nb.len()).then_with(|| na.cmp(nb));
                    if ord != Ordering::Equal {
                        return ord;
                    }
                    // Tie-breaker for leading zero length (e.g. "01" vs "1")
                    let len_ord = sa.len().cmp(&sb.len());
                    if len_ord != Ordering::Equal {
                        return len_ord;
                    }
                } else {
                    let la = ca.to_ascii_lowercase();
                    let lb = cb.to_ascii_lowercase();
                    if la != lb {
                        return la.cmp(&lb);
                    }
                    ia.next();
                    ib.next();
                }
            }
        }
    }
}

pub fn format_time(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "00:00".to_string();
    }
    let total = seconds.round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_natural_sort_episodes() {
        let mut names = vec![
            "Anime - Ep 10.mkv",
            "Anime - Ep 2.mkv",
            "Anime - Ep 1.mkv",
            "Anime - Ep 12.mkv",
            "Anime - Ep 3.mkv",
        ];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            vec![
                "Anime - Ep 1.mkv",
                "Anime - Ep 2.mkv",
                "Anime - Ep 3.mkv",
                "Anime - Ep 10.mkv",
                "Anime - Ep 12.mkv",
            ]
        );
    }

    #[test]
    fn test_format_time() {
        assert_eq!(format_time(65.0), "01:05");
        assert_eq!(format_time(3661.0), "01:01:01");
        assert_eq!(format_time(-5.0), "00:00");
    }

    #[test]
    fn test_video_extensions() {
        assert!(is_video_file(Path::new("episode01.MKV")));
        assert!(is_video_file(Path::new("episode02.mp4")));
        assert!(!is_video_file(Path::new("subtitle.ass")));
    }
}
