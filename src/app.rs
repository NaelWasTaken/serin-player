use crate::history::AppConfig;
use crate::mpv_ipc::{find_mpv_executable, MpvCommand, MpvController, MpvEvent, MpvState};
use crate::playlist::{format_time, is_video_file, scan_folder, Episode, VIDEO_EXTENSIONS};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, Margin, RichText, Stroke, Vec2,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// Obsidian Glass palette — unanimous Panel 5 Desainer system
const BG_OBSIDIAN: Color32 = Color32::from_rgb(10, 11, 14);
const BG_GLASS: Color32 = Color32::from_rgb(19, 21, 26);
const BG_ELEVATED: Color32 = Color32::from_rgb(27, 30, 38);
const BORDER_HAIRLINE: Color32 = Color32::from_rgb(38, 42, 52);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(244, 245, 247);
const TEXT_SECONDARY: Color32 = Color32::from_rgb(142, 149, 165);
const TEXT_SUBTLE: Color32 = Color32::from_rgb(102, 108, 122);
const ACCENT: Color32 = Color32::from_rgb(59, 130, 246);
const ACCENT_SOFT: Color32 = Color32::from_rgb(26, 39, 64);
const EMERALD: Color32 = Color32::from_rgb(52, 211, 153);
const AMBER: Color32 = Color32::from_rgb(245, 158, 11);
const AMBER_BG: Color32 = Color32::from_rgb(38, 29, 18);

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
        apply_obsidian_theme(&cc.egui_ctx);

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

        if let Some(folder_str) = app.config.last_folder.clone() {
            let folder = PathBuf::from(&folder_str);
            if folder.is_dir() {
                app.load_folder(&folder, false);
            }
        }

        if let Some(p) = &app.mpv_path {
            app.status_message = format!("Engine siap: {}", p.display());
        } else {
            app.status_message = "mpv.exe belum terdeteksi. Klik Cari Ulang atau atur di Pengaturan.".to_string();
        }

        app
    }

    fn rescan_mpv(&mut self) {
        self.mpv_path = find_mpv_executable(&self.config.custom_mpv_path);
        if let Some(p) = &self.mpv_path {
            self.status_message = format!("Engine ditemukan: {}", p.display());
        } else {
            self.status_message =
                "mpv.exe masih belum ditemukan. Pilih lokasi manual di Pengaturan.".to_string();
        }
    }

    fn load_folder(&mut self, folder: &Path, auto_select_resume: bool) {
        let eps = scan_folder(folder);
        if eps.is_empty() {
            self.status_message = format!(
                "Tidak ada file video di {}",
                folder.to_string_lossy()
            );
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
                }
                Err(err) => {
                    self.status_message = err;
                    return;
                }
            }
        }

        if start_sec > 5.0 {
            self.status_message = format!(
                "Melanjutkan dari {}",
                format_time(start_sec)
            );
        } else {
            self.status_message = format!("Memutar episode {}", index + 1);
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
            (i.key_pressed(egui::Key::N), i.key_pressed(egui::Key::P))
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
            .exact_height(50.0)
            .frame(
                egui::Frame::new()
                    .fill(BG_GLASS)
                    .inner_margin(Margin::symmetric(20, 8))
                    .stroke(Stroke::new(1.0, BORDER_HAIRLINE)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new("Serin")
                            .font(FontId::proportional(17.0))
                            .strong()
                            .color(TEXT_PRIMARY),
                    );

                    ui.add_space(10.0);

                    // Minimal engine status indicator dot
                    let (dot_color, dot_text) = if self.mpv_path.is_some() {
                        (EMERALD, "mpv siap")
                    } else {
                        (AMBER, "mpv belum terdeteksi")
                    };
                    draw_dot(ui, dot_color, 3.5);
                    ui.label(RichText::new(dot_text).size(11.5).color(TEXT_SECONDARY));

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if pill_button(ui, "Pengaturan", false).clicked() {
                            self.show_settings = !self.show_settings;
                        }

                        ui.add_space(6.0);
                        let mut auto_next = self.config.auto_next;
                        if ui
                            .checkbox(&mut auto_next, RichText::new("Auto-Next").size(12.5).color(TEXT_SECONDARY))
                            .changed()
                        {
                            self.config.auto_next = auto_next;
                            self.config.save();
                        }

                        ui.add_space(10.0);
                        if pill_button(ui, "Buka File", false).clicked() {
                            if let Some(file) = rfd::FileDialog::new()
                                .add_filter("Video Files", VIDEO_EXTENSIONS)
                                .pick_file()
                            {
                                self.open_single_file(file);
                            }
                        }
                        ui.add_space(4.0);
                        if pill_button(ui, "Buka Folder Batch", true).clicked() {
                            if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                self.load_folder(&folder, false);
                            }
                        }
                    });
                });
            });
    }

    fn render_playlist_panel(&mut self, ctx: &egui::Context) {
        let mut play_clicked: Option<usize> = None;
        let mut toggle_watched_path: Option<PathBuf> = None;

        egui::SidePanel::right("playlist_panel")
            .default_width(320.0)
            .min_width(250.0)
            .max_width(440.0)
            .frame(
                egui::Frame::new()
                    .fill(BG_GLASS)
                    .inner_margin(Margin::symmetric(16, 16))
                    .stroke(Stroke::new(1.0, BORDER_HAIRLINE)),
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
                        RichText::new("Episode")
                            .font(FontId::proportional(15.0))
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{watched_count} / {total}"))
                                .size(12.0)
                                .color(TEXT_SECONDARY),
                        );
                    });
                });

                if let Some(folder) = &self.current_folder {
                    let name = folder
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| folder.to_string_lossy().to_string());
                    ui.add_space(2.0);
                    ui.add(
                        egui::Label::new(RichText::new(name).size(11.5).color(TEXT_SUBTLE))
                            .truncate(),
                    );
                }

                // Series overall completion bar
                if total > 0 {
                    ui.add_space(8.0);
                    let overall = watched_count as f32 / total as f32;
                    ui.add(
                        egui::ProgressBar::new(overall)
                            .desired_height(3.0)
                            .fill(EMERALD)
                            .corner_radius(CornerRadius::same(2)),
                    );
                }

                ui.add_space(12.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.search_query)
                        .hint_text("Cari episode...")
                        .margin(Margin::symmetric(10, 6))
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(10.0);

                if self.episodes.is_empty() {
                    ui.add_space(28.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("Belum ada series dimuat")
                                .size(13.0)
                                .color(TEXT_SECONDARY),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Tarik folder batch ke jendela ini\natau klik Buka Folder Batch.")
                                .size(11.5)
                                .color(TEXT_SUBTLE),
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
                            ACCENT_SOFT
                        } else {
                            Color32::TRANSPARENT
                        };
                        let border = if is_current {
                            Stroke::new(1.0, ACCENT.linear_multiply(0.55))
                        } else {
                            Stroke::new(1.0, Color32::TRANSPARENT)
                        };

                        egui::Frame::new()
                            .fill(fill)
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(10, 9))
                            .stroke(border)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    // Status indicator dot
                                    let dot = if watched {
                                        EMERALD
                                    } else if is_current || ratio > 0.01 {
                                        ACCENT
                                    } else {
                                        BORDER_HAIRLINE
                                    };
                                    draw_dot(ui, dot, 3.5);
                                    ui.add_space(4.0);

                                    ui.vertical(|ui| {
                                        let title_color = if is_current {
                                            TEXT_PRIMARY
                                        } else if watched {
                                            TEXT_SECONDARY
                                        } else {
                                            TEXT_PRIMARY
                                        };
                                        if ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new(&ep.display_name)
                                                        .size(12.8)
                                                        .color(title_color),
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
                                                    .size(11.0)
                                                    .color(TEXT_SUBTLE),
                                            );
                                            if watched {
                                                ui.label(
                                                    RichText::new("Selesai")
                                                        .size(11.0)
                                                        .color(EMERALD),
                                                );
                                            } else if let Some(p) = progress {
                                                if p.position_sec > 5.0 {
                                                    ui.label(
                                                        RichText::new(format_time(p.position_sec))
                                                            .size(11.0)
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
                                                    RichText::new(mark).size(11.0).color(TEXT_SECONDARY),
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
                                                    RichText::new("Play").size(11.0).color(ACCENT),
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
                                    ui.add_space(5.0);
                                    ui.add(
                                        egui::ProgressBar::new(ratio)
                                            .desired_height(2.5)
                                            .fill(ACCENT)
                                            .corner_radius(CornerRadius::same(2)),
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

    fn render_center_panel(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_OBSIDIAN).inner_margin(Margin::same(28)))
            .show(ctx, |ui| {
                // Compact mpv warning strip only when missing
                if self.mpv_path.is_none() {
                    egui::Frame::new()
                        .fill(AMBER_BG)
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(16, 12))
                        .stroke(Stroke::new(1.0, AMBER.linear_multiply(0.5)))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new("Engine mpv.exe belum terdeteksi")
                                            .size(13.0)
                                            .strong()
                                            .color(Color32::from_rgb(253, 224, 150)),
                                    );
                                    ui.label(
                                        RichText::new(
                                            "Klik Cari Ulang setelah install WinGet, atau pilih path manual di Pengaturan.",
                                        )
                                        .size(11.5)
                                        .color(TEXT_SECONDARY),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if pill_button(ui, "Cari Ulang", false).clicked() {
                                        self.rescan_mpv();
                                    }
                                });
                            });
                        });
                    ui.add_space(18.0);
                }

                // Single Unified Hero Player Card
                egui::Frame::new()
                    .fill(BG_GLASS)
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::same(26))
                    .stroke(Stroke::new(1.0, BORDER_HAIRLINE))
                    .show(ui, |ui| {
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
                                "STANDBY",
                                "Siap Menonton Series".to_string(),
                                "Pilih folder batch atau tarik file video ke jendela ini"
                                    .to_string(),
                            )
                        };

                        ui.label(
                            RichText::new(badge)
                                .size(11.0)
                                .strong()
                                .color(if self.mpv_state.running && !self.mpv_state.paused {
                                    EMERALD
                                } else {
                                    ACCENT
                                }),
                        );
                        ui.add_space(8.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(title)
                                    .font(FontId::proportional(23.0))
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            )
                            .wrap(),
                        );
                        ui.add_space(4.0);
                        ui.label(RichText::new(subtitle).size(13.0).color(TEXT_SECONDARY));

                        ui.add_space(26.0);

                        // Full-width timeline scrubber
                        let duration = self.mpv_state.duration.max(0.0);
                        let mut display_pos = self.seeking_drag.unwrap_or(self.mpv_state.time_pos);
                        let old_spacing = ui.spacing().slider_width;
                        ui.spacing_mut().slider_width = ui.available_width().max(120.0);
                        let slider_resp = ui.add_enabled(
                            self.mpv.is_some() && duration > 0.0,
                            egui::Slider::new(&mut display_pos, 0.0..=duration.max(1.0))
                                .show_value(false),
                        );
                        ui.spacing_mut().slider_width = old_spacing;

                        if slider_resp.dragged() {
                            self.seeking_drag = Some(display_pos);
                        }
                        if slider_resp.drag_stopped() {
                            if let Some(ctrl) = &self.mpv {
                                ctrl.send(MpvCommand::SeekAbsolute(display_pos));
                            }
                            self.seeking_drag = None;
                        }

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format_time(display_pos))
                                    .size(11.5)
                                    .color(TEXT_SECONDARY),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let remaining = if duration > display_pos {
                                    format!("-{}  /  {}", format_time(duration - display_pos), format_time(duration))
                                } else {
                                    format_time(duration)
                                };
                                ui.label(
                                    RichText::new(remaining)
                                        .size(11.5)
                                        .color(TEXT_SUBTLE),
                                );
                            });
                        });

                        ui.add_space(20.0);

                        // Balanced Transport Cluster
                        ui.horizontal(|ui| {
                            let has_prev = self.current_index.map(|i| i > 0).unwrap_or(false);
                            let has_next = self
                                .current_index
                                .map(|i| i + 1 < self.episodes.len())
                                .unwrap_or(false);
                            let active = self.mpv.is_some();

                            if ui
                                .add_enabled(has_prev, transport_btn("Prev", 62.0))
                                .clicked()
                            {
                                self.play_prev();
                            }
                            if ui
                                .add_enabled(active, transport_btn("-10s", 56.0))
                                .clicked()
                            {
                                if let Some(ctrl) = &self.mpv {
                                    ctrl.send(MpvCommand::SeekRelative(-10.0));
                                }
                            }

                            let play_label = if active {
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
                                    egui::Button::new(
                                        RichText::new(play_label)
                                            .size(13.5)
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(ACCENT)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(18))
                                    .min_size(Vec2::new(104.0, 38.0)),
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
                                .add_enabled(active, transport_btn("+10s", 56.0))
                                .clicked()
                            {
                                if let Some(ctrl) = &self.mpv {
                                    ctrl.send(MpvCommand::SeekRelative(10.0));
                                }
                            }
                            if ui
                                .add_enabled(
                                    active,
                                    transport_btn(
                                        &format!("Skip OP +{:.0}s", self.config.skip_intro_sec),
                                        108.0,
                                    ),
                                )
                                .clicked()
                            {
                                if let Some(ctrl) = &self.mpv {
                                    ctrl.send(MpvCommand::SeekRelative(self.config.skip_intro_sec));
                                }
                            }
                            if ui
                                .add_enabled(has_next, transport_btn("Next", 62.0))
                                .clicked()
                            {
                                self.play_next();
                            }
                        });

                        ui.add_space(20.0);

                        // Subtle hairline divider inside card
                        let (rect, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 1.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_filled(rect, 0.0, BORDER_HAIRLINE);

                        ui.add_space(16.0);

                        // Compact unified controls footer (Volume, Speed, Subtitle, Audio, Fullscreen)
                        ui.horizontal_wrapped(|ui| {
                            let mut vol = if self.mpv.is_some() {
                                self.mpv_state.volume
                            } else {
                                self.config.default_volume
                            };
                            ui.label(RichText::new("Vol").size(12.0).color(TEXT_SECONDARY));
                            if ui
                                .add(
                                    egui::Slider::new(&mut vol, 0.0..=150.0)
                                        .fixed_decimals(0),
                                )
                                .changed()
                            {
                                self.config.default_volume = vol;
                                if let Some(ctrl) = &self.mpv {
                                    ctrl.send(MpvCommand::SetVolume(vol));
                                }
                            }

                            if ui
                                .add_enabled(
                                    self.mpv.is_some(),
                                    egui::Button::new(
                                        RichText::new(if self.mpv_state.muted {
                                            "Unmute"
                                        } else {
                                            "Mute"
                                        })
                                        .size(12.0),
                                    )
                                    .corner_radius(CornerRadius::same(8)),
                                )
                                .clicked()
                            {
                                if let Some(ctrl) = &self.mpv {
                                    ctrl.send(MpvCommand::ToggleMute);
                                }
                            }

                            ui.add_space(8.0);
                            let current_speed = if self.mpv_state.speed > 0.0 {
                                self.mpv_state.speed
                            } else {
                                1.0
                            };
                            egui::ComboBox::from_id_salt("speed_combo")
                                .selected_text(format!("{current_speed:.2}x"))
                                .width(72.0)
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

                            ui.add_space(8.0);
                            ui.label(RichText::new("Sub").size(12.0).color(TEXT_SECONDARY));
                            let selected_sub_label = self
                                .mpv_state
                                .current_sub
                                .and_then(|sid| sub_tracks.iter().find(|t| t.id == sid))
                                .map(|t| t.label())
                                .unwrap_or_else(|| "Off".to_string());
                            egui::ComboBox::from_id_salt("sub_combo")
                                .selected_text(selected_sub_label)
                                .width(120.0)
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

                            ui.add_space(6.0);
                            ui.label(RichText::new("Audio").size(12.0).color(TEXT_SECONDARY));
                            let selected_audio_label = self
                                .mpv_state
                                .current_audio
                                .and_then(|aid| audio_tracks.iter().find(|t| t.id == aid))
                                .map(|t| t.label())
                                .unwrap_or_else(|| "Default".to_string());
                            egui::ComboBox::from_id_salt("audio_combo")
                                .selected_text(selected_audio_label)
                                .width(110.0)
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

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add_enabled(
                                        self.mpv.is_some(),
                                        egui::Button::new(RichText::new("Fullscreen").size(12.0))
                                            .corner_radius(CornerRadius::same(8)),
                                    )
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

                // Minimal ASCII-safe shortcut legend & status line (no missing glyph boxes)
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(
                            "Space Play/Jeda  ·  Left/Right +/-10s  ·  Down/Up +/-60s  ·  S Skip OP  ·  N/P Next/Prev  ·  M Mute  ·  F Fullscreen",
                        )
                        .size(11.0)
                        .color(TEXT_SUBTLE),
                    );
                });
                if !self.status_message.is_empty() {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(&self.status_message)
                            .size(11.5)
                            .color(if self.mpv_path.is_some() {
                                TEXT_SECONDARY
                            } else {
                                AMBER
                            }),
                    );
                }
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
                    if pill_button(ui, "Simpan", true).clicked() {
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

fn draw_dot(ui: &mut egui::Ui, color: Color32, radius: f32) {
    let size = Vec2::splat(radius * 2.0 + 2.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), radius, color);
}

fn pill_button(ui: &mut egui::Ui, text: &str, primary: bool) -> egui::Response {
    let (fill, stroke, color) = if primary {
        (ACCENT, Stroke::NONE, Color32::WHITE)
    } else {
        (BG_ELEVATED, Stroke::new(1.0, BORDER_HAIRLINE), TEXT_PRIMARY)
    };
    ui.add(
        egui::Button::new(RichText::new(text).size(12.0).color(color))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(14))
            .min_size(Vec2::new(0.0, 28.0)),
    )
}

fn transport_btn(text: &str, min_w: f32) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).size(12.5).color(TEXT_PRIMARY))
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0, BORDER_HAIRLINE))
        .corner_radius(CornerRadius::same(18))
        .min_size(Vec2::new(min_w, 36.0))
}

fn apply_obsidian_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_OBSIDIAN;
    visuals.window_fill = BG_GLASS;
    visuals.extreme_bg_color = BG_ELEVATED;
    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_HAIRLINE);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(36, 40, 50);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
    visuals.widgets.active.bg_fill = ACCENT;
    visuals.widgets.active.corner_radius = CornerRadius::same(8);
    visuals.selection.bg_fill = ACCENT_SOFT;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.window_corner_radius = CornerRadius::same(14);
    visuals.window_stroke = Stroke::new(1.0, BORDER_HAIRLINE);
    ctx.set_visuals(visuals);
}
