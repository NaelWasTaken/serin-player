use crate::history::AppConfig;
use crate::mpv_ipc::{find_mpv_executable, MpvCommand, MpvController, MpvEvent, MpvState};
use crate::playlist::{format_time, is_video_file, scan_folder, Episode, VIDEO_EXTENSIONS};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, Margin, Pos2, Rect, RichText, Stroke, Vec2,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// Windows 11 Media Player inspired Obsidian Fluent palette
const BG_STAGE: Color32 = Color32::from_rgb(12, 13, 16);
const BG_DECK: Color32 = Color32::from_rgb(20, 22, 27);
const BG_SURFACE: Color32 = Color32::from_rgb(27, 30, 37);
const BG_HOVER: Color32 = Color32::from_rgb(38, 42, 52);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(44, 48, 59);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(245, 246, 248);
const TEXT_SECONDARY: Color32 = Color32::from_rgb(154, 160, 174);
const TEXT_MUTED: Color32 = Color32::from_rgb(108, 114, 128);
const ACCENT: Color32 = Color32::from_rgb(76, 154, 255);
const ACCENT_ACTIVE: Color32 = Color32::from_rgb(30, 52, 86);
const EMERALD: Color32 = Color32::from_rgb(52, 211, 153);
const AMBER: Color32 = Color32::from_rgb(245, 158, 11);
const AMBER_BG: Color32 = Color32::from_rgb(40, 30, 18);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RepeatMode {
    Off,
    All,
    One,
}

impl RepeatMode {
    fn next(self) -> Self {
        match self {
            RepeatMode::Off => RepeatMode::All,
            RepeatMode::All => RepeatMode::One,
            RepeatMode::One => RepeatMode::Off,
        }
    }

    fn label(self) -> &'static str {
        match self {
            RepeatMode::Off => "Repeat Off",
            RepeatMode::All => "Repeat All",
            RepeatMode::One => "Repeat 1",
        }
    }
}

pub struct SerinApp {
    config: AppConfig,
    current_folder: Option<PathBuf>,
    episodes: Vec<Episode>,
    current_index: Option<usize>,
    search_query: String,
    mpv_path: Option<PathBuf>,
    mpv: Option<MpvController>,
    mpv_state: MpvState,
    status_message: String,
    show_settings: bool,
    show_queue: bool,
    repeat_mode: RepeatMode,
    shuffle: bool,
    last_history_save: Instant,
    seeking_drag: Option<f64>,
    // Animation state
    start_instant: Instant,
    viz_energy: f32,
    toast_text: String,
    toast_until: Option<Instant>,
}

impl SerinApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_wmp_fluent_theme(&cc.egui_ctx);

        let config = AppConfig::load();
        let mpv_path = find_mpv_executable(&config.custom_mpv_path);

        let mut app = Self {
            config,
            current_folder: None,
            episodes: Vec::new(),
            current_index: None,
            search_query: String::new(),
            mpv_path,
            mpv: None,
            mpv_state: MpvState {
                volume: 100.0,
                speed: 1.0,
                ..Default::default()
            },
            status_message: String::new(),
            show_settings: false,
            show_queue: true,
            repeat_mode: RepeatMode::All,
            shuffle: false,
            last_history_save: Instant::now(),
            seeking_drag: None,
            start_instant: Instant::now(),
            viz_energy: 0.15,
            toast_text: String::new(),
            toast_until: None,
        };
        app.mpv_state.volume = app.config.default_volume;

        if let Some(folder_str) = app.config.last_folder.clone() {
            let folder = PathBuf::from(&folder_str);
            if folder.is_dir() {
                app.load_folder(&folder, false);
            }
        }

        if let Some(p) = &app.mpv_path {
            app.status_message = format!("Engine siap: {}", p.display());
        } else {
            app.status_message =
                "mpv.exe belum terdeteksi. Klik Cari Ulang atau atur di Pengaturan.".to_string();
        }

        app
    }

    fn show_toast(&mut self, text: impl Into<String>) {
        self.toast_text = text.into();
        self.toast_until = Some(Instant::now() + Duration::from_millis(1400));
    }

    fn rescan_mpv(&mut self) {
        self.mpv_path = find_mpv_executable(&self.config.custom_mpv_path);
        if let Some(p) = &self.mpv_path {
            self.status_message = format!("Engine ditemukan: {}", p.display());
            self.show_toast("Engine mpv siap");
        } else {
            self.status_message =
                "mpv.exe masih belum ditemukan. Pilih lokasi manual di Pengaturan.".to_string();
        }
    }

    fn adjust_volume(&mut self, delta: f64) {
        let base = if self.mpv.is_some() {
            self.mpv_state.volume
        } else {
            self.config.default_volume
        };
        let next_vol = (base + delta).clamp(0.0, 150.0);
        self.config.default_volume = next_vol;
        self.mpv_state.volume = next_vol;
        if let Some(ctrl) = &self.mpv {
            ctrl.send(MpvCommand::SetVolume(next_vol));
        }
        self.config.save();
        self.show_toast(format!("Volume {:.0}%", next_vol));
    }

    fn load_folder(&mut self, folder: &Path, auto_select_resume: bool) {
        let eps = scan_folder(folder);
        if eps.is_empty() {
            self.status_message = format!("Tidak ada file video di {}", folder.to_string_lossy());
            return;
        }
        self.current_folder = Some(folder.to_path_buf());
        self.episodes = eps;

        if let Some(last_ep) = self.config.last_episode_for(folder) {
            self.current_index = self.episodes.iter().position(|e| e.path == last_ep);
        } else {
            self.current_index = Some(0);
        }

        self.config.last_folder = Some(folder.to_string_lossy().to_string());
        self.config.save();
        self.status_message = format!("{} episode dimuat.", self.episodes.len());
        self.show_toast(format!("{} episode dimuat", self.episodes.len()));

        if auto_select_resume {
            if let Some(idx) = self.current_index {
                self.play_episode(idx);
            }
        }
    }

    fn open_single_file(&mut self, file: PathBuf) {
        if !is_video_file(&file) {
            self.status_message = "Format file belum didukung.".to_string();
            return;
        }
        if let Some(parent) = file.parent() {
            let eps = scan_folder(parent);
            if let Some(idx) = eps.iter().position(|e| e.path == file) {
                self.current_folder = Some(parent.to_path_buf());
                self.episodes = eps;
                self.play_episode(idx);
                return;
            }
        }
        self.episodes = vec![Episode::from_path(file)];
        self.current_folder = None;
        self.play_episode(0);
    }

    fn play_episode(&mut self, index: usize) {
        let Some(ep) = self.episodes.get(index).cloned() else {
            return;
        };

        let Some(mpv_exe) = self
            .mpv_path
            .clone()
            .or_else(|| find_mpv_executable(&self.config.custom_mpv_path))
        else {
            self.show_settings = true;
            self.status_message = "mpv.exe belum ditemukan. Atur path di Pengaturan.".to_string();
            return;
        };
        self.mpv_path = Some(mpv_exe.clone());

        let start_sec = if self.config.auto_resume {
            self.config
                .get_progress(&ep.path)
                .filter(|p| !p.watched && p.position_sec > 5.0)
                .map(|p| p.position_sec)
                .unwrap_or(0.0)
        } else {
            0.0
        };

        self.current_index = Some(index);
        if let Some(folder) = &self.current_folder {
            self.config.record_last_episode(folder, &ep.path);
            self.config.save();
        }

        if let Some(controller) = &self.mpv {
            controller.send(MpvCommand::LoadFile {
                path: ep.path.to_string_lossy().to_string(),
                start_sec,
            });
        } else {
            match MpvController::spawn(
                &mpv_exe,
                &ep.path,
                start_sec,
                self.config.hwdec,
                self.config.default_volume,
            ) {
                Ok(ctrl) => {
                    self.mpv = Some(ctrl);
                    self.mpv_state.running = true;
                    self.mpv_state.paused = false;
                }
                Err(err) => {
                    self.status_message = err;
                    return;
                }
            }
        }

        if start_sec > 5.0 {
            self.status_message = format!("Melanjutkan dari {}", format_time(start_sec));
            self.show_toast(format!("Lanjut dari {}", format_time(start_sec)));
        } else {
            self.status_message = format!("Memutar episode {}", index + 1);
            self.show_toast(format!("Episode {}", index + 1));
        }
    }

    fn pick_shuffle_index(&self, current: usize) -> Option<usize> {
        let len = self.episodes.len();
        if len == 0 {
            return None;
        }
        if len == 1 {
            return Some(0);
        }
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as usize)
            .unwrap_or(1);
        let mut next = seed % len;
        if next == current {
            next = (next + 1) % len;
        }
        Some(next)
    }

    fn play_next(&mut self) {
        if self.episodes.is_empty() {
            return;
        }
        let current = self.current_index.unwrap_or(0);
        if self.shuffle {
            if let Some(next) = self.pick_shuffle_index(current) {
                self.play_episode(next);
            }
            return;
        }
        if current + 1 < self.episodes.len() {
            self.play_episode(current + 1);
        } else if self.repeat_mode == RepeatMode::All {
            self.play_episode(0);
        } else {
            self.status_message = "Sudah berada di episode terakhir.".to_string();
        }
    }

    fn play_prev(&mut self) {
        if let Some(idx) = self.current_index {
            if idx > 0 {
                self.play_episode(idx - 1);
            } else if self.repeat_mode == RepeatMode::All && !self.episodes.is_empty() {
                self.play_episode(self.episodes.len() - 1);
            }
        }
    }

    fn poll_mpv_events(&mut self) {
        let mut events = Vec::new();
        if let Some(ctrl) = &self.mpv {
            while let Some(ev) = ctrl.try_recv() {
                events.push(ev);
            }
        }

        let mut disconnected = false;
        let mut ended_eof = false;

        for ev in events {
            match ev {
                MpvEvent::State(st) => {
                    self.mpv_state = st;
                    if self.last_history_save.elapsed() >= Duration::from_secs(3) {
                        self.save_current_progress();
                        self.last_history_save = Instant::now();
                    }
                }
                MpvEvent::EndedEof => ended_eof = true,
                MpvEvent::Error(msg) => self.status_message = msg,
                MpvEvent::Disconnected => disconnected = true,
            }
        }

        if ended_eof {
            self.save_current_progress();
            match self.repeat_mode {
                RepeatMode::One => {
                    if let Some(ctrl) = &self.mpv {
                        ctrl.send(MpvCommand::SeekAbsolute(0.0));
                        ctrl.send(MpvCommand::TogglePause);
                    }
                }
                RepeatMode::All | RepeatMode::Off => {
                    if self.config.auto_next {
                        self.play_next();
                    }
                }
            }
        }

        if disconnected {
            self.save_current_progress();
            self.mpv = None;
            self.mpv_state.running = false;
            self.mpv_state.connected = false;
        }
    }

    fn save_current_progress(&mut self) {
        if let Some(idx) = self.current_index {
            if let Some(ep) = self.episodes.get(idx) {
                if self.mpv_state.duration > 1.0 {
                    self.config
                        .update_progress(&ep.path, self.mpv_state.time_pos, self.mpv_state.duration);
                    self.config.save();
                }
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() || self.show_settings {
            return;
        }

        let (vol_up, vol_down, next_p, prev_p, loop_p, shuf_p, space_p, right_p, left_p, skip_p, mute_p, fs_p, cap_p) =
            ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::ArrowDown),
                    i.key_pressed(egui::Key::N),
                    i.key_pressed(egui::Key::P),
                    i.key_pressed(egui::Key::L),
                    i.key_pressed(egui::Key::R),
                    i.key_pressed(egui::Key::Space),
                    i.key_pressed(egui::Key::ArrowRight),
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::S),
                    i.key_pressed(egui::Key::M),
                    i.key_pressed(egui::Key::F),
                    i.key_pressed(egui::Key::C),
                )
            });

        // Arrow Up / Down now directly control Volume (+/-5%)
        if vol_up {
            self.adjust_volume(5.0);
        }
        if vol_down {
            self.adjust_volume(-5.0);
        }

        if loop_p {
            self.repeat_mode = self.repeat_mode.next();
            self.show_toast(self.repeat_mode.label());
        }
        if shuf_p {
            self.shuffle = !self.shuffle;
            self.show_toast(if self.shuffle {
                "Shuffle Aktif"
            } else {
                "Shuffle Mati"
            });
        }
        if next_p {
            self.play_next();
        }
        if prev_p {
            self.play_prev();
        }

        let mut pending_toast: Option<String> = None;
        if let Some(ctrl) = &self.mpv {
            if space_p {
                ctrl.send(MpvCommand::TogglePause);
                pending_toast = Some(if self.mpv_state.paused {
                    "Play".to_string()
                } else {
                    "Jeda".to_string()
                });
            }
            if right_p {
                ctrl.send(MpvCommand::SeekRelative(10.0));
                pending_toast = Some("+10s".to_string());
            }
            if left_p {
                ctrl.send(MpvCommand::SeekRelative(-10.0));
                pending_toast = Some("-10s".to_string());
            }
            if skip_p {
                ctrl.send(MpvCommand::SeekRelative(self.config.skip_intro_sec));
                pending_toast = Some(format!("Skip OP +{:.0}s", self.config.skip_intro_sec));
            }
            if mute_p {
                ctrl.send(MpvCommand::ToggleMute);
                pending_toast = Some(if self.mpv_state.muted {
                    "Suara Aktif".to_string()
                } else {
                    "Mute".to_string()
                });
            }
            if fs_p {
                ctrl.send(MpvCommand::ToggleFullscreen);
            }
            if cap_p {
                ctrl.send(MpvCommand::Screenshot);
                pending_toast = Some("Screenshot disimpan".to_string());
            }
        }
        if let Some(msg) = pending_toast {
            self.show_toast(msg);
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if let Some(first) = dropped.into_iter().next() {
            if first.is_dir() {
                self.load_folder(&first, true);
            } else if first.is_file() {
                self.open_single_file(first);
            }
        }
    }

    fn render_top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top_bar")
            .exact_height(46.0)
            .frame(
                egui::Frame::new()
                    .fill(BG_DECK)
                    .inner_margin(Margin::symmetric(18, 6))
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new("Serin Media Player")
                            .font(FontId::proportional(15.0))
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(10.0);
                    let (dot_color, dot_text) = if self.mpv_path.is_some() {
                        (EMERALD, "mpv siap")
                    } else {
                        (AMBER, "mpv belum terdeteksi")
                    };
                    draw_dot(ui, dot_color, 3.2);
                    ui.label(RichText::new(dot_text).size(11.0).color(TEXT_SECONDARY));

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if small_pill(ui, "Pengaturan", false).clicked() {
                            self.show_settings = !self.show_settings;
                        }
                        if small_pill(
                            ui,
                            if self.mpv_state.ontop {
                                "Pin: On"
                            } else {
                                "Pin"
                            },
                            self.mpv_state.ontop,
                        )
                        .clicked()
                        {
                            let mut sent = false;
                            if let Some(ctrl) = &self.mpv {
                                ctrl.send(MpvCommand::ToggleOnTop);
                                sent = true;
                            }
                            if sent {
                                self.show_toast("Toggle Always on Top");
                            }
                        }
                        if ui
                            .add_enabled(
                                self.mpv.is_some(),
                                egui::Button::new(RichText::new("Snapshot").size(11.5))
                                    .fill(BG_SURFACE)
                                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                                    .corner_radius(CornerRadius::same(12))
                                    .min_size(Vec2::new(0.0, 26.0)),
                            )
                            .clicked()
                        {
                            let mut sent = false;
                            if let Some(ctrl) = &self.mpv {
                                ctrl.send(MpvCommand::Screenshot);
                                sent = true;
                            }
                            if sent {
                                self.show_toast("Screenshot disimpan");
                            }
                        }
                        if small_pill(ui, "File", false).clicked() {
                            if let Some(file) = rfd::FileDialog::new()
                                .add_filter("Video Files", VIDEO_EXTENSIONS)
                                .pick_file()
                            {
                                self.open_single_file(file);
                            }
                        }
                        if small_pill(ui, "Folder Batch", true).clicked() {
                            if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                self.load_folder(&folder, false);
                            }
                        }
                    });
                });
            });
    }

    fn render_bottom_deck(&mut self, ctx: &egui::Context) {
        let mut play_prev = false;
        let mut play_next = false;

        egui::TopBottomPanel::bottom("wmp_deck")
            .exact_height(114.0)
            .frame(
                egui::Frame::new()
                    .fill(BG_DECK)
                    .inner_margin(Margin::symmetric(20, 10))
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                // Row 1: Full-width Windows Media Player seek bar
                let duration = self.mpv_state.duration.max(0.0);
                let mut display_pos = self.seeking_drag.unwrap_or(self.mpv_state.time_pos);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format_time(display_pos))
                            .size(11.0)
                            .color(TEXT_SECONDARY),
                    );
                    let remaining_text = if duration > display_pos {
                        format!("-{}", format_time(duration - display_pos))
                    } else {
                        format_time(duration)
                    };
                    let slider_w = (ui.available_width() - 62.0).max(120.0);
                    let old_w = ui.spacing().slider_width;
                    ui.spacing_mut().slider_width = slider_w;
                    let resp = ui.add_enabled(
                        self.mpv.is_some() && duration > 0.0,
                        egui::Slider::new(&mut display_pos, 0.0..=duration.max(1.0))
                            .show_value(false),
                    );
                    ui.spacing_mut().slider_width = old_w;
                    if resp.dragged() {
                        self.seeking_drag = Some(display_pos);
                    }
                    if resp.drag_stopped() {
                        if let Some(ctrl) = &self.mpv {
                            ctrl.send(MpvCommand::SeekAbsolute(display_pos));
                        }
                        self.seeking_drag = None;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(remaining_text).size(11.0).color(TEXT_MUTED));
                    });
                });

                ui.add_space(8.0);

                // Row 2: Classic-Modern WMP Control Bar
                ui.horizontal(|ui| {
                    let active = self.mpv.is_some();
                    let has_eps = !self.episodes.is_empty();

                    // Left: Track selectors & Speed
                    let current_speed = if self.mpv_state.speed > 0.0 {
                        self.mpv_state.speed
                    } else {
                        1.0
                    };
                    egui::ComboBox::from_id_salt("deck_speed")
                        .selected_text(format!("{current_speed:.2}x"))
                        .width(66.0)
                        .show_ui(ui, |ui| {
                            for spd in [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0] {
                                if ui
                                    .selectable_label(
                                        (current_speed - spd).abs() < 0.01,
                                        format!("{spd:.2}x"),
                                    )
                                    .clicked()
                                {
                                    let mut sent = false;
                                    if let Some(ctrl) = &self.mpv {
                                        ctrl.send(MpvCommand::SetSpeed(spd));
                                        sent = true;
                                    }
                                    if sent {
                                        self.show_toast(format!("Kecepatan {spd:.2}x"));
                                    }
                                }
                            }
                        });

                    let sub_tracks: Vec<_> = self
                        .mpv_state
                        .tracks
                        .iter()
                        .filter(|t| t.track_type == "sub")
                        .cloned()
                        .collect();
                    let sub_label = self
                        .mpv_state
                        .current_sub
                        .and_then(|sid| sub_tracks.iter().find(|t| t.id == sid))
                        .map(|t| format!("Sub #{}", t.id))
                        .unwrap_or_else(|| "Sub Off".to_string());
                    egui::ComboBox::from_id_salt("deck_sub")
                        .selected_text(sub_label)
                        .width(86.0)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(self.mpv_state.current_sub.is_none(), "Off")
                                .clicked()
                            {
                                if let Some(ctrl) = &self.mpv {
                                    ctrl.send(MpvCommand::SetSubTrack(None));
                                }
                            }
                            for tr in &sub_tracks {
                                if ui
                                    .selectable_label(
                                        self.mpv_state.current_sub == Some(tr.id),
                                        tr.label(),
                                    )
                                    .clicked()
                                {
                                    if let Some(ctrl) = &self.mpv {
                                        ctrl.send(MpvCommand::SetSubTrack(Some(tr.id)));
                                    }
                                }
                            }
                        });

                    let audio_tracks: Vec<_> = self
                        .mpv_state
                        .tracks
                        .iter()
                        .filter(|t| t.track_type == "audio")
                        .cloned()
                        .collect();
                    let audio_label = self
                        .mpv_state
                        .current_audio
                        .and_then(|aid| audio_tracks.iter().find(|t| t.id == aid))
                        .map(|t| format!("Aud #{}", t.id))
                        .unwrap_or_else(|| "Audio".to_string());
                    egui::ComboBox::from_id_salt("deck_audio")
                        .selected_text(audio_label)
                        .width(78.0)
                        .show_ui(ui, |ui| {
                            for tr in &audio_tracks {
                                if ui
                                    .selectable_label(
                                        self.mpv_state.current_audio == Some(tr.id),
                                        tr.label(),
                                    )
                                    .clicked()
                                {
                                    if let Some(ctrl) = &self.mpv {
                                        ctrl.send(MpvCommand::SetAudioTrack(tr.id));
                                    }
                                }
                            }
                        });

                    ui.add_space(12.0);

                    // Center: Transport Cluster
                    if small_pill(ui, "Shuf", self.shuffle).clicked() {
                        self.shuffle = !self.shuffle;
                        self.show_toast(if self.shuffle {
                            "Shuffle Aktif"
                        } else {
                            "Shuffle Mati"
                        });
                    }
                    if ui
                        .add_enabled(has_eps, deck_btn("Prev", 48.0))
                        .clicked()
                    {
                        play_prev = true;
                    }
                    if ui
                        .add_enabled(active, deck_btn("-10", 42.0))
                        .clicked()
                    {
                        let mut sent = false;
                        if let Some(ctrl) = &self.mpv {
                            ctrl.send(MpvCommand::SeekRelative(-10.0));
                            sent = true;
                        }
                        if sent {
                            self.show_toast("-10s");
                        }
                    }

                    // WMP Signature Circular/Pill Primary Play Button
                    let play_text = if active {
                        if self.mpv_state.paused {
                            "Play"
                        } else {
                            "Jeda"
                        }
                    } else {
                        "Play"
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(play_text)
                                    .size(13.5)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(ACCENT)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(22))
                            .min_size(Vec2::new(68.0, 40.0)),
                        )
                        .clicked()
                    {
                        if let Some(ctrl) = &self.mpv {
                            ctrl.send(MpvCommand::TogglePause);
                        } else if let Some(idx) = self.current_index {
                            self.play_episode(idx);
                        } else if !self.episodes.is_empty() {
                            self.play_episode(0);
                        }
                    }

                    if ui
                        .add_enabled(active, deck_btn("+10", 42.0))
                        .clicked()
                    {
                        let mut sent = false;
                        if let Some(ctrl) = &self.mpv {
                            ctrl.send(MpvCommand::SeekRelative(10.0));
                            sent = true;
                        }
                        if sent {
                            self.show_toast("+10s");
                        }
                    }
                    if ui
                        .add_enabled(has_eps, deck_btn("Next", 48.0))
                        .clicked()
                    {
                        play_next = true;
                    }
                    if small_pill(ui, self.repeat_mode.label(), self.repeat_mode != RepeatMode::Off)
                        .clicked()
                    {
                        self.repeat_mode = self.repeat_mode.next();
                        self.show_toast(self.repeat_mode.label());
                    }
                    if ui
                        .add_enabled(
                            active,
                            deck_btn(&format!("Skip {:.0}s", self.config.skip_intro_sec), 68.0),
                        )
                        .clicked()
                    {
                        let skip_sec = self.config.skip_intro_sec;
                        let mut sent = false;
                        if let Some(ctrl) = &self.mpv {
                            ctrl.send(MpvCommand::SeekRelative(skip_sec));
                            sent = true;
                        }
                        if sent {
                            self.show_toast(format!("Skip OP +{skip_sec:.0}s"));
                        }
                    }

                    // Right: Volume, Mute, Fullscreen, Queue toggle
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if small_pill(ui, if self.show_queue { "Queue On" } else { "Queue" }, self.show_queue)
                            .clicked()
                        {
                            self.show_queue = !self.show_queue;
                        }
                        if ui
                            .add_enabled(active, deck_btn("Full", 42.0))
                            .clicked()
                        {
                            if let Some(ctrl) = &self.mpv {
                                ctrl.send(MpvCommand::ToggleFullscreen);
                            }
                        }

                        let mut vol = if active {
                            self.mpv_state.volume
                        } else {
                            self.config.default_volume
                        };
                        let old_w = ui.spacing().slider_width;
                        ui.spacing_mut().slider_width = 76.0;
                        if ui
                            .add(egui::Slider::new(&mut vol, 0.0..=150.0).show_value(false))
                            .changed()
                        {
                            self.config.default_volume = vol;
                            self.mpv_state.volume = vol;
                            if let Some(ctrl) = &self.mpv {
                                ctrl.send(MpvCommand::SetVolume(vol));
                            }
                            self.show_toast(format!("Volume {:.0}%", vol));
                        }
                        ui.spacing_mut().slider_width = old_w;

                        let vol_label = if self.mpv_state.muted {
                            "Mute".to_string()
                        } else {
                            format!("{:.0}%", vol)
                        };
                        if ui.add_enabled(active, deck_btn(&vol_label, 44.0)).clicked() {
                            if let Some(ctrl) = &self.mpv {
                                ctrl.send(MpvCommand::ToggleMute);
                            }
                        }
                    });
                });

                ui.add_space(6.0);
                // Bottom micro legend (pure ASCII, zero box glyphs)
                ui.label(
                    RichText::new(
                        "Space Play/Jeda  ·  Left/Right +/-10s  ·  Up/Down Vol +/-5%  ·  S Skip OP  ·  N/P Next/Prev  ·  M Mute  ·  L Repeat  ·  R Shuffle  ·  C Snapshot  ·  F Fullscreen",
                    )
                    .size(10.5)
                    .color(TEXT_MUTED),
                );
            });

        if play_prev {
            self.play_prev();
        }
        if play_next {
            self.play_next();
        }
    }

    fn render_queue_panel(&mut self, ctx: &egui::Context) {
        if !self.show_queue {
            return;
        }
        let mut play_clicked: Option<usize> = None;
        let mut toggle_watched_path: Option<PathBuf> = None;

        egui::SidePanel::right("queue_panel")
            .default_width(310.0)
            .min_width(240.0)
            .max_width(430.0)
            .frame(
                egui::Frame::new()
                    .fill(BG_DECK)
                    .inner_margin(Margin::symmetric(14, 14))
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                let watched_count = self
                    .episodes
                    .iter()
                    .filter(|e| {
                        self.config
                            .get_progress(&e.path)
                            .map(|p| p.watched)
                            .unwrap_or(false)
                    })
                    .count();
                let total = self.episodes.len();

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Play Queue")
                            .font(FontId::proportional(14.5))
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{watched_count}/{total}"))
                                .size(11.5)
                                .color(TEXT_SECONDARY),
                        );
                    });
                });

                if let Some(folder) = &self.current_folder {
                    let name = folder
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| folder.to_string_lossy().to_string());
                    ui.add(
                        egui::Label::new(RichText::new(name).size(11.0).color(TEXT_MUTED))
                            .truncate(),
                    );
                }

                if total > 0 {
                    ui.add_space(6.0);
                    let overall = watched_count as f32 / total as f32;
                    ui.add(
                        egui::ProgressBar::new(overall)
                            .desired_height(3.0)
                            .fill(EMERALD),
                    );
                }

                ui.add_space(10.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.search_query)
                        .hint_text("Cari episode...")
                        .margin(Margin::symmetric(10, 6))
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(8.0);

                if self.episodes.is_empty() {
                    ui.add_space(24.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Queue kosong").size(13.0).color(TEXT_SECONDARY));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Tarik folder batch ke sini\natau klik Folder Batch.")
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                    });
                    return;
                }

                let query = self.search_query.trim().to_ascii_lowercase();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (idx, ep) in self.episodes.iter().enumerate() {
                        if !query.is_empty()
                            && !ep.display_name.to_ascii_lowercase().contains(&query)
                            && !ep.file_name.to_ascii_lowercase().contains(&query)
                        {
                            continue;
                        }

                        let is_current = self.current_index == Some(idx);
                        let progress = self.config.get_progress(&ep.path);
                        let watched = progress.map(|p| p.watched).unwrap_or(false);
                        let ratio = progress.map(|p| p.ratio()).unwrap_or(0.0);

                        let fill = if is_current {
                            ACCENT_ACTIVE
                        } else {
                            Color32::TRANSPARENT
                        };
                        let border = if is_current {
                            Stroke::new(1.0, ACCENT.linear_multiply(0.5))
                        } else {
                            Stroke::NONE
                        };

                        egui::Frame::new()
                            .fill(fill)
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(10, 8))
                            .stroke(border)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let dot = if watched {
                                        EMERALD
                                    } else if is_current || ratio > 0.01 {
                                        ACCENT
                                    } else {
                                        BORDER_SUBTLE
                                    };
                                    draw_dot(ui, dot, 3.2);
                                    ui.add_space(3.0);

                                    ui.vertical(|ui| {
                                        if ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new(&ep.display_name)
                                                        .size(12.5)
                                                        .color(if watched && !is_current {
                                                            TEXT_SECONDARY
                                                        } else {
                                                            TEXT_PRIMARY
                                                        }),
                                                )
                                                .truncate()
                                                .sense(egui::Sense::click()),
                                            )
                                            .clicked()
                                        {
                                            play_clicked = Some(idx);
                                        }
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(ep.formatted_size())
                                                    .size(10.5)
                                                    .color(TEXT_MUTED),
                                            );
                                            if watched {
                                                ui.label(
                                                    RichText::new("Selesai")
                                                        .size(10.5)
                                                        .color(EMERALD),
                                                );
                                            } else if let Some(p) = progress {
                                                if p.position_sec > 5.0 {
                                                    ui.label(
                                                        RichText::new(format_time(p.position_sec))
                                                            .size(10.5)
                                                            .color(ACCENT),
                                                    );
                                                }
                                            }
                                        });
                                    });

                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let mark = if watched { "Reset" } else { "Cek" };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(mark)
                                                        .size(10.5)
                                                        .color(TEXT_SECONDARY),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            toggle_watched_path = Some(ep.path.clone());
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("Play")
                                                        .size(10.5)
                                                        .color(ACCENT),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            play_clicked = Some(idx);
                                        }
                                    });
                                });

                                if ratio > 0.01 && !watched {
                                    ui.add_space(4.0);
                                    ui.add(
                                        egui::ProgressBar::new(ratio)
                                            .desired_height(2.5)
                                            .fill(ACCENT),
                                    );
                                }
                            });
                        ui.add_space(2.0);
                    }
                });
            });

        if let Some(idx) = play_clicked {
            self.play_episode(idx);
        }
        if let Some(path) = toggle_watched_path {
            self.config.toggle_watched(&path);
            self.config.save();
        }
    }

    fn render_stage(&mut self, ctx: &egui::Context) {
        let is_playing = self.mpv_state.running && !self.mpv_state.paused;
        let target_energy = if is_playing { 1.0 } else { 0.14 };
        self.viz_energy += (target_energy - self.viz_energy) * 0.12;
        let t = self.start_instant.elapsed().as_secs_f32();

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_STAGE).inner_margin(Margin::same(24)))
            .show(ctx, |ui| {
                // Missing engine strip only when needed
                if self.mpv_path.is_none() {
                    egui::Frame::new()
                        .fill(AMBER_BG)
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(16, 10))
                        .stroke(Stroke::new(1.0, AMBER.linear_multiply(0.5)))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Engine mpv.exe belum terdeteksi — klik Cari Ulang atau atur di Pengaturan.")
                                        .size(12.0)
                                        .color(Color32::from_rgb(253, 224, 150)),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if small_pill(ui, "Cari Ulang", false).clicked() {
                                        self.rescan_mpv();
                                    }
                                });
                            });
                        });
                    ui.add_space(12.0);
                }

                // Animated toast overlay for volume / playback feedback
                if let Some(until) = self.toast_until {
                    let now = Instant::now();
                    if now < until {
                        let remaining = (until - now).as_secs_f32();
                        let alpha = (remaining / 0.35).clamp(0.0, 1.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let bg = Color32::from_rgba_unmultiplied(
                                    30,
                                    52,
                                    86,
                                    (235.0 * alpha) as u8,
                                );
                                let fg = Color32::from_rgba_unmultiplied(
                                    245,
                                    246,
                                    248,
                                    (255.0 * alpha) as u8,
                                );
                                egui::Frame::new()
                                    .fill(bg)
                                    .corner_radius(CornerRadius::same(14))
                                    .inner_margin(Margin::symmetric(14, 6))
                                    .stroke(Stroke::new(
                                        1.0,
                                        Color32::from_rgba_unmultiplied(
                                            76,
                                            154,
                                            255,
                                            (160.0 * alpha) as u8,
                                        ),
                                    ))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(&self.toast_text).size(12.0).strong().color(fg));
                                    });
                            });
                        });
                        ctx.request_repaint_after(Duration::from_millis(33));
                    } else {
                        self.toast_until = None;
                    }
                }

                // Centered WMP Stage with animated ambient equalizer
                let avail = ui.available_size();
                ui.vertical_centered(|ui| {
                    ui.add_space((avail.y * 0.14).max(16.0));

                    // Animated equalizer visualizer bars
                    let viz_size = Vec2::new(280.0, 84.0);
                    let (viz_rect, _) = ui.allocate_exact_size(viz_size, egui::Sense::hover());
                    paint_visualizer(ui.painter(), viz_rect, t, self.viz_energy);

                    ui.add_space(22.0);

                    let current_ep = self.current_index.and_then(|i| self.episodes.get(i));
                    let (badge, title, subtitle) = if let Some(ep) = current_ep {
                        let idx = self.current_index.unwrap_or(0) + 1;
                        let folder = if ep.folder_name.is_empty() {
                            "Batch Series".to_string()
                        } else {
                            ep.folder_name.clone()
                        };
                        let state_label = if self.mpv_state.running {
                            if self.mpv_state.paused {
                                "TERJEDA"
                            } else {
                                "SEDANG DIPUTAR"
                            }
                        } else {
                            "SIAP DIPUTAR"
                        };
                        (
                            state_label,
                            ep.display_name.clone(),
                            format!("{folder}  ·  Episode {idx} dari {}", self.episodes.len()),
                        )
                    } else {
                        (
                            "WINDOWS MEDIA STYLE",
                            "Serin Media Player".to_string(),
                            "Pilih Folder Batch atau tarik file video ke jendela ini".to_string(),
                        )
                    };

                    ui.label(
                        RichText::new(badge)
                            .size(11.0)
                            .strong()
                            .color(if is_playing { EMERALD } else { ACCENT }),
                    );
                    ui.add_space(8.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(title)
                                .font(FontId::proportional(24.0))
                                .strong()
                                .color(TEXT_PRIMARY),
                        )
                        .wrap(),
                    );
                    ui.add_space(4.0);
                    ui.label(RichText::new(subtitle).size(13.0).color(TEXT_SECONDARY));

                    if !self.status_message.is_empty() {
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new(&self.status_message)
                                .size(11.5)
                                .color(if self.mpv_path.is_some() {
                                    TEXT_MUTED
                                } else {
                                    AMBER
                                }),
                        );
                    }
                });
            });

        if is_playing || (self.viz_energy - target_energy).abs() > 0.02 {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    fn render_settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = self.show_settings;
        egui::Window::new("Pengaturan")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.checkbox(&mut self.config.auto_next, "Otomatis putar episode berikutnya");
                ui.checkbox(
                    &mut self.config.auto_resume,
                    "Lanjutkan dari timestamp terakhir",
                );
                ui.checkbox(
                    &mut self.config.hwdec,
                    "Hardware decoding (--hwdec=auto-safe)",
                );

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label("Durasi Skip OP (detik):");
                    ui.add(
                        egui::DragValue::new(&mut self.config.skip_intro_sec)
                            .range(10.0..=300.0)
                            .speed(1.0),
                    );
                });

                ui.add_space(10.0);
                ui.label("Lokasi kustom mpv.exe (opsional):");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.config.custom_mpv_path)
                            .desired_width(260.0),
                    );
                    if ui.button("Cari...").clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .add_filter("Executable", &["exe"])
                            .pick_file()
                        {
                            self.config.custom_mpv_path = p.to_string_lossy().to_string();
                            self.rescan_mpv();
                        }
                    }
                });

                ui.add_space(6.0);
                if let Some(p) = &self.mpv_path {
                    ui.label(
                        RichText::new(format!("Terdeteksi: {}", p.display()))
                            .size(11.0)
                            .color(EMERALD),
                    );
                } else {
                    ui.label(
                        RichText::new("Status: belum ditemukan")
                            .size(11.0)
                            .color(AMBER),
                    );
                }

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.button("Cari Ulang mpv").clicked() {
                        self.rescan_mpv();
                    }
                    if ui.button("Cek Update").clicked() {
                        launch_updater();
                    }
                    if small_pill(ui, "Simpan", true).clicked() {
                        self.config.save();
                        self.rescan_mpv();
                        self.show_settings = false;
                    }
                });
            });
        self.show_settings = open;
    }
}

impl eframe::App for SerinApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_mpv_events();
        self.handle_dropped_files(ctx);
        self.handle_shortcuts(ctx);

        self.render_top_bar(ctx);
        self.render_bottom_deck(ctx);
        self.render_queue_panel(ctx);
        self.render_stage(ctx);
        self.render_settings_window(ctx);

        if self.mpv.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_current_progress();
        if let Some(ctrl) = &self.mpv {
            ctrl.send(MpvCommand::Quit);
        }
    }
}

fn paint_visualizer(painter: &egui::Painter, rect: Rect, t: f32, energy: f32) {
    // Soft ambient glow halo behind visualizer
    let glow = Color32::from_rgba_unmultiplied(76, 154, 255, (28.0 * energy) as u8);
    painter.circle_filled(rect.center(), 46.0 + 8.0 * energy, glow);

    let bar_count = 19usize;
    let gap = 5.0;
    let bar_w = (rect.width() - gap * (bar_count as f32 - 1.0)) / bar_count as f32;
    let center_y = rect.center().y;

    for i in 0..bar_count {
        let norm = i as f32 / (bar_count - 1) as f32;
        let bell = 1.0 - ((norm - 0.5) * 2.0).abs().powf(1.4);
        let wave = ((t * 3.4 + i as f32 * 0.58).sin() * 0.5 + 0.5)
            * ((t * 1.7 + i as f32 * 0.27).cos() * 0.35 + 0.65);
        let min_h = 6.0;
        let max_h = rect.height() * 0.88;
        let h = min_h + (max_h - min_h) * bell * wave * energy;

        let x = rect.left() + i as f32 * (bar_w + gap);
        let bar_rect = Rect::from_min_max(
            Pos2::new(x, center_y - h * 0.5),
            Pos2::new(x + bar_w, center_y + h * 0.5),
        );
        let color = if i % 2 == 0 {
            Color32::from_rgba_unmultiplied(76, 154, 255, (140.0 + 100.0 * energy) as u8)
        } else {
            Color32::from_rgba_unmultiplied(125, 190, 255, (110.0 + 100.0 * energy) as u8)
        };
        painter.rect_filled(bar_rect, CornerRadius::same(4), color);
    }
}

fn draw_dot(ui: &mut egui::Ui, color: Color32, radius: f32) {
    let size = Vec2::splat(radius * 2.0 + 2.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), radius, color);
}

fn small_pill(ui: &mut egui::Ui, text: &str, active: bool) -> egui::Response {
    let (fill, stroke, color) = if active {
        (ACCENT, Stroke::NONE, Color32::WHITE)
    } else {
        (BG_SURFACE, Stroke::new(1.0, BORDER_SUBTLE), TEXT_PRIMARY)
    };
    ui.add(
        egui::Button::new(RichText::new(text).size(11.5).color(color))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(12))
            .min_size(Vec2::new(0.0, 26.0)),
    )
}

fn deck_btn(text: &str, min_w: f32) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).size(11.5).color(TEXT_PRIMARY))
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(14))
        .min_size(Vec2::new(min_w, 30.0))
}

fn apply_wmp_fluent_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_STAGE;
    visuals.window_fill = BG_DECK;
    visuals.extreme_bg_color = BG_SURFACE;
    visuals.widgets.inactive.bg_fill = BG_SURFACE;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
    visuals.widgets.active.bg_fill = ACCENT;
    visuals.widgets.active.corner_radius = CornerRadius::same(8);
    visuals.selection.bg_fill = ACCENT_ACTIVE;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.window_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    ctx.set_visuals(visuals);
}

fn launch_updater() {
    #[cfg(target_os = "windows")]
    {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let script = dir.join("update.ps1");
                if script.is_file() {
                    let _ = std::process::Command::new("powershell")
                        .args([
                            "-NoProfile",
                            "-ExecutionPolicy",
                            "Bypass",
                            "-File",
                            &script.to_string_lossy(),
                        ])
                        .spawn();
                    return;
                }
            }
        }
        let _ = std::process::Command::new("cmd")
            .args([
                "/C",
                "start",
                "",
                "https://github.com/NaelWasTaken/serin-player/releases/latest",
            ])
            .spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = std::process::Command::new("xdg-open")
            .arg("https://github.com/NaelWasTaken/serin-player/releases/latest")
            .spawn();
    }
}
