use crate::history::AppConfig;
use crate::mpv_ipc::{find_mpv_executable, MpvCommand, MpvController, MpvEvent, MpvState};
use crate::playlist::{format_time, is_video_file, scan_folder, Episode, VIDEO_EXTENSIONS};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, Margin, RichText, Stroke, Vec2,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// Minimalist pure-dark cinema palette
const BG_ROOT: Color32 = Color32::from_rgb(14, 15, 18);
const BG_SURFACE: Color32 = Color32::from_rgb(24, 26, 31);
const BG_ELEVATED: Color32 = Color32::from_rgb(33, 36, 43);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(46, 50, 60);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(242, 244, 248);
const TEXT_MUTED: Color32 = Color32::from_rgb(150, 156, 168);
const ACCENT: Color32 = Color32::from_rgb(59, 130, 246);
const ACCENT_SOFT: Color32 = Color32::from_rgb(32, 48, 78);
const WATCHED_GREEN: Color32 = Color32::from_rgb(74, 200, 130);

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
    last_history_save: Instant,
    seeking_drag: Option<f64>,
}

impl SerinApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_cinema_theme(&cc.egui_ctx);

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
            mpv_state: MpvState::default(),
            status_message: String::new(),
            show_settings: false,
            last_history_save: Instant::now(),
            seeking_drag: None,
        };

        // Restore last opened series folder automatically if it still exists
        if let Some(folder_str) = app.config.last_folder.clone() {
            let folder = PathBuf::from(&folder_str);
            if folder.is_dir() {
                app.load_folder(&folder, false);
            }
        }

        if app.mpv_path.is_none() {
            app.status_message =
                "mpv.exe belum ditemukan. Install via WinGet atau atur lokasi di Pengaturan."
                    .to_string();
        }

        app
    }

    fn load_folder(&mut self, folder: &Path, auto_select_resume: bool) {
        let eps = scan_folder(folder);
        if eps.is_empty() {
            self.status_message = format!(
                "Tidak ada file video ditemukan di {}",
                folder.to_string_lossy()
            );
            return;
        }
        self.current_folder = Some(folder.to_path_buf());
        self.episodes = eps;

        // Highlight last watched episode in this folder if available
        if let Some(last_ep) = self.config.last_episode_for(folder) {
            self.current_index = self.episodes.iter().position(|e| e.path == last_ep);
        } else {
            self.current_index = Some(0);
        }

        self.config.last_folder = Some(folder.to_string_lossy().to_string());
        self.config.save();
        self.status_message = format!("{} episode siap diputar.", self.episodes.len());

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
            self.status_message =
                "mpv.exe belum ditemukan. Tambahkan mpv.exe atau atur path di Pengaturan."
                    .to_string();
            return;
        };
        self.mpv_path = Some(mpv_exe.clone());

        // Determine resume position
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
                }
                Err(err) => {
                    self.status_message = err;
                    return;
                }
            }
        }

        if start_sec > 5.0 {
            self.status_message = format!(
                "Melanjutkan {} dari {}",
                ep.display_name,
                format_time(start_sec)
            );
        } else {
            self.status_message = format!("Memutar {}", ep.display_name);
        }
    }

    fn play_next(&mut self) {
        if let Some(idx) = self.current_index {
            if idx + 1 < self.episodes.len() {
                self.play_episode(idx + 1);
            } else {
                self.status_message = "Sudah berada di episode terakhir.".to_string();
            }
        }
    }

    fn play_prev(&mut self) {
        if let Some(idx) = self.current_index {
            if idx > 0 {
                self.play_episode(idx - 1);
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
                    // Save watch progress periodically
                    if self.last_history_save.elapsed() >= Duration::from_secs(3) {
                        self.save_current_progress();
                        self.last_history_save = Instant::now();
                    }
                }
                MpvEvent::EndedEof => {
                    ended_eof = true;
                }
                MpvEvent::Error(msg) => {
                    self.status_message = msg;
                }
                MpvEvent::Disconnected => {
                    disconnected = true;
                }
            }
        }

        if ended_eof {
            self.save_current_progress();
            if self.config.auto_next {
                if let Some(idx) = self.current_index {
                    if idx + 1 < self.episodes.len() {
                        self.play_episode(idx + 1);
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

        ctx.input(|i| {
            if let Some(ctrl) = &self.mpv {
                if i.key_pressed(egui::Key::Space) {
                    ctrl.send(MpvCommand::TogglePause);
                }
                if i.key_pressed(egui::Key::ArrowRight) {
                    ctrl.send(MpvCommand::SeekRelative(10.0));
                }
                if i.key_pressed(egui::Key::ArrowLeft) {
                    ctrl.send(MpvCommand::SeekRelative(-10.0));
                }
                if i.key_pressed(egui::Key::ArrowUp) {
                    ctrl.send(MpvCommand::SeekRelative(60.0));
                }
                if i.key_pressed(egui::Key::ArrowDown) {
                    ctrl.send(MpvCommand::SeekRelative(-60.0));
                }
                if i.key_pressed(egui::Key::S) {
                    ctrl.send(MpvCommand::SeekRelative(self.config.skip_intro_sec));
                }
                if i.key_pressed(egui::Key::M) {
                    ctrl.send(MpvCommand::ToggleMute);
                }
                if i.key_pressed(egui::Key::F) {
                    ctrl.send(MpvCommand::ToggleFullscreen);
                }
            }
        });

        let (next_pressed, prev_pressed) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::N),
                i.key_pressed(egui::Key::P),
            )
        });
        if next_pressed {
            self.play_next();
        }
        if prev_pressed {
            self.play_prev();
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
            .frame(
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .inner_margin(Margin::symmetric(16, 10))
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Serin")
                            .font(FontId::proportional(17.0))
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new("Batch Series Player")
                            .font(FontId::proportional(12.0))
                            .color(TEXT_MUTED),
                    );

                    ui.add_space(16.0);

                    if ui.button("Buka Folder Batch").clicked() {
                        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                            self.load_folder(&folder, false);
                        }
                    }

                    if ui.button("Buka File").clicked() {
                        if let Some(file) = rfd::FileDialog::new()
                            .add_filter("Video Files", VIDEO_EXTENSIONS)
                            .pick_file()
                        {
                            self.open_single_file(file);
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Pengaturan").clicked() {
                            self.show_settings = !self.show_settings;
                        }
                        let mut auto_next = self.config.auto_next;
                        if ui.checkbox(&mut auto_next, "Auto-Next").changed() {
                            self.config.auto_next = auto_next;
                            self.config.save();
                        }
                    });
                });
            });
    }

    fn render_playlist_panel(&mut self, ctx: &egui::Context) {
        let mut play_clicked: Option<usize> = None;
        let mut toggle_watched_path: Option<PathBuf> = None;

        egui::SidePanel::right("playlist_panel")
            .default_width(340.0)
            .min_width(250.0)
            .max_width(480.0)
            .frame(
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .inner_margin(Margin::symmetric(14, 12))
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

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Daftar Episode")
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{watched_count}/{}", self.episodes.len()))
                                .small()
                                .color(TEXT_MUTED),
                        );
                    });
                });

                if let Some(folder) = &self.current_folder {
                    let name = folder
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| folder.to_string_lossy().to_string());
                    ui.label(RichText::new(name).small().color(TEXT_MUTED));
                }

                ui.add_space(8.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.search_query)
                        .hint_text("Cari episode...")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(8.0);

                if self.episodes.is_empty() {
                    ui.add_space(20.0);
                    ui.label(
                        RichText::new("Belum ada episode dimuat.\nKlik \"Buka Folder Batch\" atau tarik folder ke sini.")
                            .color(TEXT_MUTED),
                    );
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
                            ACCENT_SOFT
                        } else {
                            BG_ELEVATED
                        };
                        let border = if is_current { ACCENT } else { BORDER_SUBTLE };

                        egui::Frame::new()
                            .fill(fill)
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(10, 8))
                            .stroke(Stroke::new(1.0, border))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        let label = RichText::new(&ep.display_name)
                                            .size(13.0)
                                            .color(if is_current {
                                                Color32::WHITE
                                            } else {
                                                TEXT_PRIMARY
                                            });
                                        if ui
                                            .add(
                                                egui::Label::new(label)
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
                                                    .small()
                                                    .color(TEXT_MUTED),
                                            );
                                            if watched {
                                                ui.label(
                                                    RichText::new("• Selesai")
                                                        .small()
                                                        .color(WATCHED_GREEN),
                                                );
                                            } else if let Some(p) = progress {
                                                if p.position_sec > 5.0 {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "• {}",
                                                            format_time(p.position_sec)
                                                        ))
                                                        .small()
                                                        .color(ACCENT),
                                                    );
                                                }
                                            }
                                        });
                                    });

                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let mark_text = if watched { "Batal" } else { "Tandai" };
                                        if ui.small_button(mark_text).clicked() {
                                            toggle_watched_path = Some(ep.path.clone());
                                        }
                                        if ui.small_button("Play").clicked() {
                                            play_clicked = Some(idx);
                                        }
                                    });
                                });

                                if ratio > 0.01 && !watched {
                                    ui.add_space(4.0);
                                    ui.add(
                                        egui::ProgressBar::new(ratio)
                                            .desired_height(3.0)
                                            .fill(ACCENT),
                                    );
                                }
                            });
                        ui.add_space(6.0);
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

    fn render_center_panel(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_ROOT).inner_margin(Margin::same(22)))
            .show(ctx, |ui| {
                // Status banner if mpv missing
                if self.mpv_path.is_none() {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(56, 36, 20))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(14))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(180, 120, 48)))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("Engine mpv.exe belum ditemukan")
                                    .strong()
                                    .color(Color32::from_rgb(255, 214, 153)),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(
                                    "Install dengan: winget install shinchiro.mpv\natau taruh mpv.exe di folder yang sama dengan serin-player.exe.",
                                )
                                .small()
                                .color(TEXT_PRIMARY),
                            );
                        });
                    ui.add_space(16.0);
                }

                // Now Playing Card
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(22))
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                    .show(ui, |ui| {
                        let current_ep = self.current_index.and_then(|i| self.episodes.get(i));

                        let (title, subtitle) = if let Some(ep) = current_ep {
                            let idx = self.current_index.unwrap_or(0) + 1;
                            let folder = if ep.folder_name.is_empty() {
                                "Batch Series".to_string()
                            } else {
                                ep.folder_name.clone()
                            };
                            (
                                ep.display_name.clone(),
                                format!("{folder}  •  Episode {idx} dari {}", self.episodes.len()),
                            )
                        } else {
                            (
                                "Siap Menonton Series".to_string(),
                                "Pilih folder batch atau tarik file video ke jendela ini"
                                    .to_string(),
                            )
                        };

                        ui.label(
                            RichText::new(if self.mpv_state.running {
                                if self.mpv_state.paused {
                                    "TERJEDA"
                                } else {
                                    "SEDANG DIPUTAR"
                                }
                            } else {
                                "STANDBY"
                            })
                            .small()
                            .strong()
                            .color(ACCENT),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(title)
                                .font(FontId::proportional(20.0))
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(2.0);
                        ui.label(RichText::new(subtitle).color(TEXT_MUTED));

                        ui.add_space(20.0);

                        // Progress Slider
                        let duration = self.mpv_state.duration.max(0.0);
                        let mut display_pos = self.seeking_drag.unwrap_or(self.mpv_state.time_pos);
                        let slider_resp = ui.add_enabled(
                            self.mpv.is_some() && duration > 0.0,
                            egui::Slider::new(&mut display_pos, 0.0..=duration.max(1.0))
                                .show_value(false),
                        );
                        if slider_resp.dragged() {
                            self.seeking_drag = Some(display_pos);
                        }
                        if slider_resp.drag_stopped() {
                            if let Some(ctrl) = &self.mpv {
                                ctrl.send(MpvCommand::SeekAbsolute(display_pos));
                            }
                            self.seeking_drag = None;
                        }

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format_time(display_pos))
                                    .small()
                                    .color(TEXT_MUTED),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format_time(duration))
                                        .small()
                                        .color(TEXT_MUTED),
                                );
                            });
                        });

                        ui.add_space(16.0);

                        // Transport Buttons
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(
                                    self.current_index.map(|i| i > 0).unwrap_or(false),
                                    egui::Button::new("Prev").min_size(Vec2::new(62.0, 34.0)),
                                )
                                .clicked()
                            {
                                self.play_prev();
                            }

                            if ui
                                .add_enabled(
                                    self.mpv.is_some(),
                                    egui::Button::new("-10s").min_size(Vec2::new(56.0, 34.0)),
                                )
                                .clicked()
                            {
                                if let Some(ctrl) = &self.mpv {
                                    ctrl.send(MpvCommand::SeekRelative(-10.0));
                                }
                            }

                            let play_label = if self.mpv.is_some() {
                                if self.mpv_state.paused {
                                    "Lanjut"
                                } else {
                                    "Jeda"
                                }
                            } else {
                                "Mulai"
                            };
                            if ui
                                .add(
                                    egui::Button::new(RichText::new(play_label).strong())
                                        .fill(ACCENT)
                                        .min_size(Vec2::new(92.0, 34.0)),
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
                                .add_enabled(
                                    self.mpv.is_some(),
                                    egui::Button::new("+10s").min_size(Vec2::new(56.0, 34.0)),
                                )
                                .clicked()
                            {
                                if let Some(ctrl) = &self.mpv {
                                    ctrl.send(MpvCommand::SeekRelative(10.0));
                                }
                            }

                            let skip_label = format!("Skip OP (+{:.0}s)", self.config.skip_intro_sec);
                            if ui
                                .add_enabled(
                                    self.mpv.is_some(),
                                    egui::Button::new(skip_label).min_size(Vec2::new(112.0, 34.0)),
                                )
                                .clicked()
                            {
                                if let Some(ctrl) = &self.mpv {
                                    ctrl.send(MpvCommand::SeekRelative(self.config.skip_intro_sec));
                                }
                            }

                            if ui
                                .add_enabled(
                                    self.current_index
                                        .map(|i| i + 1 < self.episodes.len())
                                        .unwrap_or(false),
                                    egui::Button::new("Next").min_size(Vec2::new(62.0, 34.0)),
                                )
                                .clicked()
                            {
                                self.play_next();
                            }
                        });

                        ui.add_space(16.0);

                        // Volume / Speed / Fullscreen row
                        ui.horizontal(|ui| {
                            let mut vol = if self.mpv.is_some() {
                                self.mpv_state.volume
                            } else {
                                self.config.default_volume
                            };
                            ui.label(RichText::new("Vol").small().color(TEXT_MUTED));
                            if ui
                                .add(egui::Slider::new(&mut vol, 0.0..=150.0).fixed_decimals(0))
                                .changed()
                            {
                                self.config.default_volume = vol;
                                if let Some(ctrl) = &self.mpv {
                                    ctrl.send(MpvCommand::SetVolume(vol));
                                }
                            }

                            ui.add_space(12.0);
                            if ui.button(if self.mpv_state.muted { "Unmute" } else { "Mute" }).clicked() {
                                if let Some(ctrl) = &self.mpv {
                                    ctrl.send(MpvCommand::ToggleMute);
                                }
                            }

                            ui.add_space(12.0);
                            let current_speed = if self.mpv_state.speed > 0.0 {
                                self.mpv_state.speed
                            } else {
                                1.0
                            };
                            egui::ComboBox::from_id_salt("speed_combo")
                                .selected_text(format!("{current_speed:.2}x"))
                                .width(78.0)
                                .show_ui(ui, |ui| {
                                    for spd in [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0] {
                                        if ui
                                            .selectable_label(
                                                (current_speed - spd).abs() < 0.01,
                                                format!("{spd:.2}x"),
                                            )
                                            .clicked()
                                        {
                                            if let Some(ctrl) = &self.mpv {
                                                ctrl.send(MpvCommand::SetSpeed(spd));
                                            }
                                        }
                                    }
                                });

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add_enabled(self.mpv.is_some(), egui::Button::new("Fullscreen"))
                                    .clicked()
                                {
                                    if let Some(ctrl) = &self.mpv {
                                        ctrl.send(MpvCommand::ToggleFullscreen);
                                    }
                                }
                            });
                        });
                    });

                ui.add_space(16.0);

                // Audio & Subtitle Track Card
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(16))
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("Track Audio & Subtitle")
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(10.0);

                        let sub_tracks: Vec<_> = self
                            .mpv_state
                            .tracks
                            .iter()
                            .filter(|t| t.track_type == "sub")
                            .cloned()
                            .collect();
                        let audio_tracks: Vec<_> = self
                            .mpv_state
                            .tracks
                            .iter()
                            .filter(|t| t.track_type == "audio")
                            .cloned()
                            .collect();

                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Subtitle:").color(TEXT_MUTED));
                            let selected_sub_label = self
                                .mpv_state
                                .current_sub
                                .and_then(|sid| sub_tracks.iter().find(|t| t.id == sid))
                                .map(|t| t.label())
                                .unwrap_or_else(|| "Nonaktif".to_string());

                            egui::ComboBox::from_id_salt("sub_combo")
                                .selected_text(selected_sub_label)
                                .width(200.0)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(self.mpv_state.current_sub.is_none(), "Nonaktif")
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

                            ui.add_space(16.0);
                            ui.label(RichText::new("Audio:").color(TEXT_MUTED));
                            let selected_audio_label = self
                                .mpv_state
                                .current_audio
                                .and_then(|aid| audio_tracks.iter().find(|t| t.id == aid))
                                .map(|t| t.label())
                                .unwrap_or_else(|| "Default".to_string());

                            egui::ComboBox::from_id_salt("audio_combo")
                                .selected_text(selected_audio_label)
                                .width(180.0)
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
                        });
                    });

                ui.add_space(16.0);

                // Quick Shortcut Legend + Status Bar
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::symmetric(16, 12))
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(
                                "Shortcut: Space (Play/Jeda)  •  ←/→ (±10s)  •  ↓/↑ (±60s)  •  S (Skip OP)  •  N/P (Next/Prev)  •  M (Mute)  •  F (Fullscreen)",
                            )
                            .small()
                            .color(TEXT_MUTED),
                        );
                        if !self.status_message.is_empty() {
                            ui.add_space(6.0);
                            ui.label(RichText::new(&self.status_message).small().color(ACCENT));
                        }
                    });
            });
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
            .show(ctx, |ui| {
                ui.checkbox(&mut self.config.auto_next, "Otomatis putar episode berikutnya");
                ui.checkbox(
                    &mut self.config.auto_resume,
                    "Lanjutkan dari timestamp terakhir",
                );
                ui.checkbox(&mut self.config.hwdec, "Hardware decoding (--hwdec=auto-safe)");

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label("Durasi Skip Intro (detik):");
                    ui.add(
                        egui::DragValue::new(&mut self.config.skip_intro_sec)
                            .range(10.0..=300.0)
                            .speed(1.0),
                    );
                });

                ui.add_space(8.0);
                ui.label("Lokasi kustom mpv.exe (opsional):");
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut self.config.custom_mpv_path);
                    if ui.button("Cari...").clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .add_filter("Executable", &["exe"])
                            .pick_file()
                        {
                            self.config.custom_mpv_path = p.to_string_lossy().to_string();
                            self.mpv_path = find_mpv_executable(&self.config.custom_mpv_path);
                        }
                    }
                });

                ui.add_space(10.0);
                if ui.button("Simpan Pengaturan").clicked() {
                    self.mpv_path = find_mpv_executable(&self.config.custom_mpv_path);
                    self.config.save();
                    self.status_message = "Pengaturan disimpan.".to_string();
                    self.show_settings = false;
                }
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
        self.render_playlist_panel(ctx);
        self.render_center_panel(ctx);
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

fn apply_cinema_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_ROOT;
    visuals.window_fill = BG_SURFACE;
    visuals.extreme_bg_color = BG_ELEVATED;
    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(45, 50, 62);
    visuals.widgets.active.bg_fill = ACCENT;
    visuals.selection.bg_fill = ACCENT_SOFT;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    ctx.set_visuals(visuals);
}
