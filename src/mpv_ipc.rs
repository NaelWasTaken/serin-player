use serde_json::{json, Value};
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub struct MediaTrack {
    pub id: i64,
    pub track_type: String, // "video" | "audio" | "sub"
    pub title: String,
    pub lang: String,
    pub selected: bool,
}

impl MediaTrack {
    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        parts.push(format!("#{}", self.id));
        if !self.title.is_empty() {
            parts.push(self.title.clone());
        }
        if !self.lang.is_empty() {
            parts.push(format!("[{}]", self.lang));
        }
        parts.join(" ")
    }
}

#[derive(Debug, Clone, Default)]
pub struct MpvState {
    pub running: bool,
    pub connected: bool,
    pub paused: bool,
    pub muted: bool,
    pub time_pos: f64,
    pub duration: f64,
    pub volume: f64,
    pub speed: f64,
    pub filename: String,
    pub current_sub: Option<i64>,
    pub current_audio: Option<i64>,
    pub tracks: Vec<MediaTrack>,
    pub eof_reached: bool,
    pub ontop: bool,
    pub last_error: Option<String>,
}

#[derive(Debug)]
pub enum MpvCommand {
    LoadFile { path: String, start_sec: f64 },
    TogglePause,
    SeekRelative(f64),
    SeekAbsolute(f64),
    SetVolume(f64),
    ToggleMute,
    SetSpeed(f64),
    SetSubTrack(Option<i64>),
    SetAudioTrack(i64),
    ToggleFullscreen,
    ToggleOnTop,
    Screenshot,
    Quit,
}

#[derive(Debug)]
pub enum MpvEvent {
    State(MpvState),
    EndedEof,
    Error(String),
    Disconnected,
}

fn find_file_recursive(dir: &Path, filename_lower: &str, max_depth: usize) -> Option<PathBuf> {
    if max_depth == 0 || !dir.is_dir() {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.eq_ignore_ascii_case(filename_lower) {
                    return Some(path);
                }
            }
        } else if path.is_dir() {
            subdirs.push(path);
        }
    }
    for sub in subdirs {
        if let Some(found) = find_file_recursive(&sub, filename_lower, max_depth - 1) {
            return Some(found);
        }
    }
    None
}

pub fn find_mpv_executable(custom_path: &str) -> Option<PathBuf> {
    let trimmed = custom_path.trim().trim_matches('"');
    if !trimmed.is_empty() {
        let p = PathBuf::from(trimmed);
        if p.is_file() {
            return Some(p);
        }
        if p.is_dir() {
            for name in ["mpv.exe", "mpv"] {
                let candidate = p.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            for c in [
                dir.join("mpv.exe"),
                dir.join("mpv").join("mpv.exe"),
                dir.join("mpv"),
            ] {
                if c.is_file() {
                    return Some(c);
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        for path in [
            r"C:\Program Files\mpv\mpv.exe",
            r"C:\Program Files\mpv player\mpv.exe",
            r"C:\Program Files\MPV Player\mpv.exe",
            r"C:\Program Files\mpv.net\mpv.exe",
            r"C:\Program Files (x86)\mpv\mpv.exe",
            r"C:\Program Files (x86)\mpv player\mpv.exe",
            r"C:\mpv\mpv.exe",
            r"C:\mpv-x86_64\mpv.exe",
            r"C:\ProgramData\chocolatey\bin\mpv.exe",
        ] {
            let p = PathBuf::from(path);
            if p.is_file() {
                return Some(p);
            }
        }

        if let Some(local_app_data) = env::var_os("LOCALAPPDATA") {
            let lad = PathBuf::from(local_app_data);
            let winget_link = lad.join("Microsoft").join("WinGet").join("Links").join("mpv.exe");
            if winget_link.is_file() {
                return Some(winget_link);
            }
            let winget_packages = lad.join("Microsoft").join("WinGet").join("Packages");
            if let Some(found) = find_file_recursive(&winget_packages, "mpv.exe", 4) {
                return Some(found);
            }
            let programs_dir = lad.join("Programs");
            if let Some(found) = find_mpv_in_matching_subdirs(&programs_dir) {
                return Some(found);
            }
        }

        if let Some(user_profile) = env::var_os("USERPROFILE") {
            let up = PathBuf::from(user_profile);
            for c in [
                up.join("scoop").join("apps").join("mpv").join("current").join("mpv.exe"),
                up.join("scoop").join("shims").join("mpv.exe"),
            ] {
                if c.is_file() {
                    return Some(c);
                }
            }
        }

        for env_key in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
            if let Some(base) = env::var_os(env_key) {
                if let Some(found) = find_mpv_in_matching_subdirs(&PathBuf::from(base)) {
                    return Some(found);
                }
            }
        }

        if let Some(path_var) = env::var_os("PATH") {
            for dir in env::split_paths(&path_var) {
                let candidate = dir.join("mpv.exe");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }

        if let Ok(output) = Command::new("where")
            .arg("mpv.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            if output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                for line in stdout.lines() {
                    let p = PathBuf::from(line.trim());
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Some(path_var) = env::var_os("PATH") {
            for dir in env::split_paths(&path_var) {
                let candidate = dir.join("mpv");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    None
}

#[cfg(target_os = "windows")]
fn find_mpv_in_matching_subdirs(base: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(base).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if name.contains("mpv") {
            if let Some(found) = find_file_recursive(&path, "mpv.exe", 3) {
                return Some(found);
            }
        }
    }
    None
}

fn ensure_mpv_input_conf() -> Option<PathBuf> {
    let dir = dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("serin-player");
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("input.conf");
    let content = "UP add volume 5
DOWN add volume -5
RIGHT seek 10
LEFT seek -10
s seek 85
";
    if fs::write(&path, content).is_ok() {
        Some(path)
    } else {
        None
    }
}

pub struct MpvController {
    cmd_tx: Sender<MpvCommand>,
    evt_rx: Receiver<MpvEvent>,
}

impl MpvController {
    pub fn spawn(
        mpv_exe: &Path,
        initial_file: &Path,
        start_sec: f64,
        hwdec: bool,
        volume: f64,
    ) -> Result<Self, String> {
        #[cfg(target_os = "windows")]
        let pipe_path = format!(r"\\.\pipe\serin-mpv-{}", std::process::id());
        #[cfg(not(target_os = "windows"))]
        let pipe_path = format!("/tmp/serin-mpv-{}.sock", std::process::id());

        let mut cmd = Command::new(mpv_exe);
        cmd.arg(format!("--input-ipc-server={pipe_path}"))
            .arg("--idle=no")
            .arg("--keep-open=yes")
            .arg("--force-window=yes")
            .arg("--osc=yes")
            .arg("--sub-auto=fuzzy")
            .arg(format!("--volume={:.0}", volume.clamp(0.0, 150.0)));

        if let Some(conf_path) = ensure_mpv_input_conf() {
            cmd.arg(format!("--input-conf={}", conf_path.display()));
        }
        if hwdec {
            cmd.arg("--hwdec=auto-safe");
        }
        if start_sec > 2.0 {
            cmd.arg(format!("--start={start_sec:.1}"));
        }
        cmd.arg(initial_file);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let child = cmd
            .spawn()
            .map_err(|e| format!("Gagal menjalankan mpv ({}): {e}", mpv_exe.display()))?;

        let (cmd_tx, cmd_rx) = mpsc::channel::<MpvCommand>();
        let (evt_tx, evt_rx) = mpsc::channel::<MpvEvent>();

        thread::spawn(move || {
            run_ipc_worker(child, pipe_path, cmd_rx, evt_tx);
        });

        Ok(Self { cmd_tx, evt_rx })
    }

    pub fn send(&self, cmd: MpvCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn try_recv(&self) -> Option<MpvEvent> {
        self.evt_rx.try_recv().ok()
    }
}

fn send_json_line(writer: &mut impl Write, payload: Value) -> bool {
    if let Ok(mut s) = serde_json::to_string(&payload) {
        s.push('\n');
        writer.write_all(s.as_bytes()).is_ok() && writer.flush().is_ok()
    } else {
        false
    }
}

fn run_ipc_worker(
    mut child: Child,
    pipe_path: String,
    cmd_rx: Receiver<MpvCommand>,
    evt_tx: Sender<MpvEvent>,
) {
    let mut state = MpvState {
        running: true,
        speed: 1.0,
        volume: 100.0,
        ..Default::default()
    };

    let mut connected_stream = None;
    for _ in 0..40 {
        if let Ok(Some(_)) = child.try_wait() {
            let _ = evt_tx.send(MpvEvent::Disconnected);
            return;
        }
        #[cfg(target_os = "windows")]
        let attempt = OpenOptions::new().read(true).write(true).open(&pipe_path);
        #[cfg(not(target_os = "windows"))]
        let attempt = std::os::unix::net::UnixStream::connect(&pipe_path);

        if let Ok(stream) = attempt {
            connected_stream = Some(stream);
            break;
        }
        thread::sleep(Duration::from_millis(120));
    }

    let Some(stream) = connected_stream else {
        let _ = evt_tx.send(MpvEvent::Error(
            "Tidak bisa terhubung ke IPC pipe mpv.".to_string(),
        ));
        let _ = evt_tx.send(MpvEvent::Disconnected);
        return;
    };

    let Ok(read_stream) = stream.try_clone() else {
        let _ = evt_tx.send(MpvEvent::Disconnected);
        return;
    };

    let mut writer = stream;
    state.connected = true;
    let _ = evt_tx.send(MpvEvent::State(state.clone()));

    let (line_tx, line_rx) = mpsc::channel::<String>();
    thread::spawn(move || {
        let reader = BufReader::new(read_stream);
        for line in reader.lines() {
            match line {
                Ok(l) if !l.trim().is_empty() => {
                    if line_tx.send(l).is_err() {
                        break;
                    }
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    });

    for (id, prop) in [
        (1, "time-pos"),
        (2, "duration"),
        (3, "pause"),
        (4, "volume"),
        (5, "mute"),
        (6, "speed"),
        (7, "eof-reached"),
        (8, "sid"),
        (9, "aid"),
        (10, "filename"),
        (11, "track-list"),
        (12, "ontop"),
    ] {
        let _ = send_json_line(&mut writer, json!({ "command": ["observe_property", id, prop] }));
    }

    let mut last_emit = std::time::Instant::now();
    let mut dirty = false;
    let mut eof_sent_for_current = false;

    loop {
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }

        while let Ok(cmd) = cmd_rx.try_recv() {
            let payload = match cmd {
                MpvCommand::LoadFile { path, start_sec } => {
                    eof_sent_for_current = false;
                    state.eof_reached = false;
                    if start_sec > 2.0 {
                        let opts = format!("start={start_sec:.1}");
                        json!({ "command": ["loadfile", path, "replace", -1, opts] })
                    } else {
                        json!({ "command": ["loadfile", path, "replace"] })
                    }
                }
                MpvCommand::TogglePause => json!({ "command": ["cycle", "pause"] }),
                MpvCommand::SeekRelative(sec) => {
                    json!({ "command": ["seek", sec, "relative"] })
                }
                MpvCommand::SeekAbsolute(sec) => {
                    json!({ "command": ["seek", sec.max(0.0), "absolute"] })
                }
                MpvCommand::SetVolume(vol) => {
                    json!({ "command": ["set_property", "volume", vol.clamp(0.0, 150.0)] })
                }
                MpvCommand::ToggleMute => json!({ "command": ["cycle", "mute"] }),
                MpvCommand::SetSpeed(spd) => {
                    json!({ "command": ["set_property", "speed", spd.clamp(0.25, 4.0)] })
                }
                MpvCommand::SetSubTrack(sid) => match sid {
                    Some(id) => json!({ "command": ["set_property", "sid", id] }),
                    None => json!({ "command": ["set_property", "sid", "no"] }),
                },
                MpvCommand::SetAudioTrack(aid) => {
                    json!({ "command": ["set_property", "aid", aid] })
                }
                MpvCommand::ToggleFullscreen => json!({ "command": ["cycle", "fullscreen"] }),
                MpvCommand::ToggleOnTop => json!({ "command": ["cycle", "ontop"] }),
                MpvCommand::Screenshot => json!({ "command": ["screenshot"] }),
                MpvCommand::Quit => {
                    let _ = send_json_line(&mut writer, json!({ "command": ["quit"] }));
                    let _ = evt_tx.send(MpvEvent::Disconnected);
                    return;
                }
            };
            if !send_json_line(&mut writer, payload) {
                let _ = evt_tx.send(MpvEvent::Disconnected);
                return;
            }
        }

        while let Ok(line) = line_rx.try_recv() {
            if let Ok(val) = serde_json::from_str::<Value>(&line) {
                let event = val.get("event").and_then(|v| v.as_str()).unwrap_or("");
                match event {
                    "property-change" => {
                        let name = val.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        let data = val.get("data");
                        match name {
                            "time-pos" => {
                                if let Some(d) = data.and_then(|v| v.as_f64()) {
                                    state.time_pos = d;
                                    dirty = true;
                                }
                            }
                            "duration" => {
                                if let Some(d) = data.and_then(|v| v.as_f64()) {
                                    state.duration = d;
                                    dirty = true;
                                }
                            }
                            "pause" => {
                                if let Some(b) = data.and_then(|v| v.as_bool()) {
                                    state.paused = b;
                                    dirty = true;
                                }
                            }
                            "volume" => {
                                if let Some(d) = data.and_then(|v| v.as_f64()) {
                                    state.volume = d;
                                    dirty = true;
                                }
                            }
                            "mute" => {
                                if let Some(b) = data.and_then(|v| v.as_bool()) {
                                    state.muted = b;
                                    dirty = true;
                                }
                            }
                            "speed" => {
                                if let Some(d) = data.and_then(|v| v.as_f64()) {
                                    state.speed = d;
                                    dirty = true;
                                }
                            }
                            "eof-reached" => {
                                if let Some(b) = data.and_then(|v| v.as_bool()) {
                                    state.eof_reached = b;
                                    if b && !eof_sent_for_current && state.duration > 1.0 {
                                        eof_sent_for_current = true;
                                        let _ = evt_tx.send(MpvEvent::EndedEof);
                                    }
                                    dirty = true;
                                }
                            }
                            "sid" => {
                                state.current_sub = data.and_then(|v| v.as_i64());
                                dirty = true;
                            }
                            "aid" => {
                                state.current_audio = data.and_then(|v| v.as_i64());
                                dirty = true;
                            }
                            "ontop" => {
                                if let Some(b) = data.and_then(|v| v.as_bool()) {
                                    state.ontop = b;
                                    dirty = true;
                                }
                            }
                            "filename" => {
                                if let Some(s) = data.and_then(|v| v.as_str()) {
                                    state.filename = s.to_string();
                                    dirty = true;
                                }
                            }
                            "track-list" => {
                                if let Some(arr) = data.and_then(|v| v.as_array()) {
                                    state.tracks = parse_tracks(arr);
                                    dirty = true;
                                }
                            }
                            _ => {}
                        }
                    }
                    "start-file" => {
                        eof_sent_for_current = false;
                        state.eof_reached = false;
                        dirty = true;
                    }
                    _ => {}
                }
            }
        }

        if dirty && last_emit.elapsed() >= Duration::from_millis(120) {
            let _ = evt_tx.send(MpvEvent::State(state.clone()));
            last_emit = std::time::Instant::now();
            dirty = false;
        }

        thread::sleep(Duration::from_millis(40));
    }

    let _ = evt_tx.send(MpvEvent::Disconnected);
}

fn parse_tracks(arr: &[Value]) -> Vec<MediaTrack> {
    let mut out = Vec::new();
    for item in arr {
        let Some(id) = item.get("id").and_then(|v| v.as_i64()) else {
            continue;
        };
        let track_type = item
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let title = item
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let lang = item
            .get("lang")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let selected = item
            .get("selected")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        out.push(MediaTrack {
            id,
            track_type,
            title,
            lang,
            selected,
        });
    }
    out
}
