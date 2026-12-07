use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::time::{Duration, Instant};

use egui::{Color32, RichText, Stroke};

use crate::audio::devices::{enumerate_devices, DeviceList};
use crate::audio::engine::AudioEngine;
use crate::audio::sessions::{SessionUpdateFlags, WasapiSessionManager};
use crate::autostart;
use crate::config::presets::EqPreset;
use crate::config::{AppConfig, ChannelId};
use crate::tray::{SystemTrayController, TrayAction};
use crate::ui::{
    eq_view::render_eq_tab, mic_view::render_mic_tab, mixer_view::render_mixer_tab, ACCENT_GREEN,
    ACCENT_ORANGE, ACCENT_RED, BG_DARK, BG_PANEL, BORDER_SUBTLE, TEXT_MUTED, TEXT_PRIMARY,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Mixer,
    Equalizer,
    Mic,
}

pub struct GallaSeriesApp {
    tab: ActiveTab,
    cfg: AppConfig,
    all_presets: Vec<EqPreset>,
    devices: DeviceList,
    session_mgr: WasapiSessionManager,
    audio_engine: AudioEngine,
    tray: Option<SystemTrayController>,
    app_filter: String,
    new_preset_name: String,
    apo_export_status: Option<String>,
    config_dirty_since: Option<Instant>,
    presets_dirty: bool,
    window_hidden: bool,
    allow_exit: bool,
    start_with_windows: bool,
    autostart_error: Option<String>,
    last_known_hw_master: (f32, bool),
    master_sync_hold_until: Option<Instant>,
    device_tx: mpsc::Sender<DeviceList>,
    device_rx: mpsc::Receiver<DeviceList>,
    device_refreshing: Arc<AtomicBool>,
    last_device_refresh: Instant,
    external_show_flag: Arc<AtomicBool>,
    wake_running: Arc<AtomicBool>,
}

#[cfg(target_os = "windows")]
fn spawn_external_wake_listener(
    ctx: egui::Context,
    show_flag: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
) {
    std::thread::Builder::new()
        .name("galla-wake-listener".to_string())
        .spawn(move || {
            use windows::core::PCWSTR;
            use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
            use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

            let ev_name: Vec<u16> = "Local\\GallaSeriesGG_ShowWindow\0".encode_utf16().collect();
            let Ok(ev) = (unsafe { CreateEventW(None, false, false, PCWSTR(ev_name.as_ptr())) })
            else {
                return;
            };
            while running.load(Ordering::Acquire) {
                let res = unsafe { WaitForSingleObject(ev, 250) };
                if res == WAIT_OBJECT_0 {
                    show_flag.store(true, Ordering::Release);
                    ctx.request_repaint();
                }
            }
            unsafe {
                let _ = CloseHandle(ev);
            }
        })
        .ok();
}

#[cfg(target_os = "linux")]
fn spawn_external_wake_listener(
    ctx: egui::Context,
    show_flag: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
) {
    use std::os::unix::net::UnixListener;

    let sock_path = crate::linux_ipc_socket_path();
    let _ = std::fs::remove_file(&sock_path);
    let Ok(listener) = UnixListener::bind(&sock_path) else {
        return;
    };
    let _ = listener.set_nonblocking(true);

    std::thread::Builder::new()
        .name("galla-wake-listener".to_string())
        .spawn(move || {
            while running.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((_stream, _)) => {
                        show_flag.store(true, Ordering::Release);
                        ctx.request_repaint();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(120));
                    }
                    Err(_) => break,
                }
            }
            let _ = std::fs::remove_file(&sock_path);
        })
        .ok();
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn spawn_external_wake_listener(
    _ctx: egui::Context,
    _show_flag: Arc<AtomicBool>,
    _running: Arc<AtomicBool>,
) {
}

impl GallaSeriesApp {
    pub fn new(cc: &eframe::CreationContext<'_>, start_minimized: bool) -> Self {
        apply_dark_theme(&cc.egui_ctx);

        let mut cfg = AppConfig::load();
        cfg.channel_mut(ChannelId::Master).output_device = None;
        let mut all_presets = EqPreset::builtin_presets();
        all_presets.extend(AppConfig::load_custom_presets());

        let devices = DeviceList::default();
        let (device_tx, device_rx) = mpsc::channel();
        let device_refreshing = Arc::new(AtomicBool::new(false));
        let session_mgr = WasapiSessionManager::start(&cfg);
        let audio_engine = AudioEngine::start(&cfg);
        let start_with_windows = autostart::is_autostart_enabled();

        let tray = SystemTrayController::init(
            cc.egui_ctx.clone(),
            cfg.channel(ChannelId::Mic).muted,
            start_with_windows,
            &all_presets,
        )
        .ok();

        let master = cfg.channel(ChannelId::Master);
        let last_known_hw_master = (master.volume, master.muted);
        let external_show_flag = Arc::new(AtomicBool::new(false));
        let wake_running = Arc::new(AtomicBool::new(true));
        spawn_external_wake_listener(
            cc.egui_ctx.clone(),
            Arc::clone(&external_show_flag),
            Arc::clone(&wake_running),
        );

        let mut app = Self {
            tab: ActiveTab::Mixer,
            cfg,
            all_presets,
            devices,
            session_mgr,
            audio_engine,
            tray,
            app_filter: String::new(),
            new_preset_name: String::new(),
            apo_export_status: None,
            config_dirty_since: None,
            presets_dirty: false,
            window_hidden: start_minimized,
            allow_exit: false,
            start_with_windows,
            autostart_error: None,
            last_known_hw_master,
            master_sync_hold_until: None,
            device_tx,
            device_rx,
            device_refreshing,
            last_device_refresh: Instant::now() - Duration::from_secs(10),
            external_show_flag,
            wake_running,
        };
        app.request_device_refresh(Some(cc.egui_ctx.clone()));
        app
    }

    fn request_device_refresh(&mut self, ctx: Option<egui::Context>) {
        if self.device_refreshing.swap(true, Ordering::AcqRel) {
            return;
        }
        self.last_device_refresh = Instant::now();
        let tx = self.device_tx.clone();
        let flag = Arc::clone(&self.device_refreshing);
        std::thread::Builder::new()
            .name("galla-enum-devices".to_string())
            .spawn(move || {
                let list = enumerate_devices();
                let _ = tx.send(list);
                flag.store(false, Ordering::Release);
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            })
            .ok();
    }

    fn mark_dirty(&mut self) {
        if self.config_dirty_since.is_none() {
            self.config_dirty_since = Some(Instant::now());
        }
    }

    fn flush_persistence_if_due(&mut self, force: bool) {
        if let Some(t) = self.config_dirty_since {
            if force || t.elapsed() >= Duration::from_millis(300) {
                let _ = self.cfg.save();
                self.config_dirty_since = None;
            }
        }
        if self.presets_dirty {
            let _ = AppConfig::save_custom_presets(&self.all_presets);
            self.presets_dirty = false;
        }
    }

    fn handle_tray_actions(&mut self, ctx: &egui::Context) {
        let Some(ref tray) = self.tray else {
            return;
        };
        let actions = tray.drain_actions();
        for act in actions {
            match act {
                TrayAction::ShowWindow => {
                    self.window_hidden = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                TrayAction::ToggleMicMute => {
                    let muted = {
                        let m = self.cfg.channel_mut(ChannelId::Mic);
                        m.muted = !m.muted;
                        m.muted
                    };
                    if let Some(ref t) = self.tray {
                        t.set_mic_muted(muted);
                    }
                    self.session_mgr.update_from_config(
                        &self.cfg,
                        SessionUpdateFlags {
                            mic_vol_changed: true,
                            ..Default::default()
                        },
                    );
                    self.audio_engine.update_params(&self.cfg, true, false);
                    self.mark_dirty();
                }
                TrayAction::ToggleAutoStart => {
                    let next = !self.start_with_windows;
                    match autostart::set_autostart_enabled(next) {
                        Ok(()) => {
                            self.start_with_windows = next;
                            self.autostart_error = None;
                        }
                        Err(e) => {
                            self.autostart_error = Some(e);
                        }
                    }
                    if let Some(ref t) = self.tray {
                        t.set_autostart_enabled(self.start_with_windows);
                    }
                }
                TrayAction::SelectPreset(name) => {
                    if let Some(p) = self.all_presets.iter().find(|p| p.name == name).cloned() {
                        let target_ch = self.cfg.active_eq_channel();
                        let ch_eq = self.cfg.channel_eq_mut(target_ch);
                        ch_eq.active_preset_name = p.name.clone();
                        ch_eq.current = p;
                        self.audio_engine.update_params(&self.cfg, false, false);
                        self.mark_dirty();
                    }
                }
                TrayAction::Quit => {
                    self.allow_exit = true;
                    self.window_hidden = false;
                    self.flush_persistence_if_due(true);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }
}

impl eframe::App for GallaSeriesApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.external_show_flag.swap(false, Ordering::AcqRel) {
            self.window_hidden = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        self.handle_tray_actions(ctx);

        // Interceptar el cierre de ventana para minimizar a la bandeja sin cortar el audio
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_exit {
            if self.cfg.minimize_to_tray_on_close && self.tray.is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                self.window_hidden = true;
                self.flush_persistence_if_due(true);
                return;
            } else {
                self.flush_persistence_if_due(true);
            }
        }

        self.flush_persistence_if_due(false);

        if self.window_hidden {
            ctx.request_repaint_after(Duration::from_millis(500));
            return;
        }

        while let Ok(new_devs) = self.device_rx.try_recv() {
            self.devices = new_devs;
        }

        let snap = self.session_mgr.snapshot();
        let telemetry = self.audio_engine.telemetry();

        let is_real_device_name = |name: &str| -> bool {
            !name.is_empty()
                && !name.starts_with("@DEFAULT_")
                && !name.starts_with("gallaseries_")
                && !name.ends_with(".monitor")
        };
        let missing_default_out = is_real_device_name(&snap.default_output_name)
            && !self
                .devices
                .outputs
                .iter()
                .any(|d| d.name == snap.default_output_name);
        let missing_default_in = is_real_device_name(&snap.default_input_name)
            && !self
                .devices
                .inputs
                .iter()
                .any(|d| d.name == snap.default_input_name);
        if (missing_default_out || missing_default_in)
            && self.last_device_refresh.elapsed() >= Duration::from_secs(3)
        {
            self.request_device_refresh(Some(ctx.clone()));
        }

        // Sincronización bidireccional solo si la lectura de Master del SO fue válida y sin cambios recientes en UI
        let hold_active = self
            .master_sync_hold_until
            .is_some_and(|until| Instant::now() < until);
        if !hold_active
            && self.config_dirty_since.is_none()
            && snap.master_read_ok
            && snap.last_error.is_none()
            && ((snap.master_volume - self.last_known_hw_master.0).abs() > 0.015
                || snap.master_muted != self.last_known_hw_master.1)
        {
            let m = self.cfg.channel_mut(ChannelId::Master);
            m.volume = snap.master_volume;
            m.muted = snap.master_muted;
            self.last_known_hw_master = (snap.master_volume, snap.master_muted);
        }

        // Barra superior de navegación
        egui::TopBottomPanel::top("top_nav")
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("GallaSeries")
                            .strong()
                            .size(18.0)
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new("GG")
                            .strong()
                            .size(18.0)
                            .color(ACCENT_ORANGE),
                    );

                    ui.add_space(18.0);

                    for (tab, label) in [
                        (ActiveTab::Mixer, "Mezclador"),
                        (ActiveTab::Equalizer, "Ecualizador"),
                        (ActiveTab::Mic, "Micrófono y RNNoise"),
                    ] {
                        let selected = self.tab == tab;
                        let btn = egui::Button::new(
                            RichText::new(label)
                                .strong()
                                .size(13.5)
                                .color(if selected { Color32::WHITE } else { TEXT_MUTED }),
                        )
                        .fill(if selected {
                            ACCENT_ORANGE
                        } else {
                            Color32::from_rgb(28, 33, 46)
                        })
                        .rounding(6.0);
                        if ui.add(btn).clicked() {
                            self.tab = tab;
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.tray.is_some() && ui.button("Ocultar a bandeja").clicked() {
                            self.window_hidden = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                        }

                        if ui.button("↻ Dispositivos").clicked() {
                            self.request_device_refresh(Some(ctx.clone()));
                        }

                        let mic_muted = self.cfg.channel(ChannelId::Mic).muted;
                        let mic_badge = egui::Button::new(
                            RichText::new(if mic_muted { "Mic: MUTE" } else { "Mic: ON" })
                                .size(11.5)
                                .color(Color32::WHITE),
                        )
                        .fill(if mic_muted {
                            Color32::from_rgb(185, 28, 28)
                        } else {
                            Color32::from_rgb(22, 101, 52)
                        });
                        if ui.add(mic_badge).clicked() {
                            let m = self.cfg.channel_mut(ChannelId::Mic);
                            m.muted = !m.muted;
                            if let Some(ref t) = self.tray {
                                t.set_mic_muted(m.muted);
                            }
                            self.session_mgr.update_from_config(
                                &self.cfg,
                                SessionUpdateFlags {
                                    mic_vol_changed: true,
                                    ..Default::default()
                                },
                            );
                            self.audio_engine.update_params(&self.cfg, true, false);
                            self.mark_dirty();
                        }
                    });
                });
            });

        // Barra inferior de estado
        egui::TopBottomPanel::bottom("bottom_bar")
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .inner_margin(egui::Margin::symmetric(14.0, 6.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let mic_ok = telemetry.mic_stream_active;
                    ui.label(
                        RichText::new(if mic_ok {
                            format!("● Motor audio activo @ {} Hz", telemetry.mic_sample_rate)
                        } else {
                            "● Motor audio en espera".to_string()
                        })
                        .size(11.5)
                        .color(if mic_ok { ACCENT_GREEN } else { ACCENT_RED }),
                    );
                    ui.separator();
                    let active_ch = self.cfg.active_eq_channel();
                    let active_eq_name = &self.cfg.channel_eq(active_ch).active_preset_name;
                    ui.label(
                        RichText::new(format!("EQ ({}): {}", active_ch.label(), active_eq_name))
                            .size(11.5)
                            .color(TEXT_MUTED),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(format!(
                            "Config: {}",
                            AppConfig::config_path().display()
                        ))
                        .size(11.0)
                        .color(TEXT_MUTED),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .checkbox(
                                &mut self.cfg.minimize_to_tray_on_close,
                                "Minimizar a bandeja al cerrar",
                            )
                            .changed()
                        {
                            self.mark_dirty();
                        }

                        ui.separator();

                        let autostart_label = if cfg!(target_os = "windows") {
                            "Iniciar con Windows"
                        } else {
                            "Iniciar con el sistema"
                        };
                        if ui
                            .checkbox(&mut self.start_with_windows, autostart_label)
                            .changed()
                        {
                            match autostart::set_autostart_enabled(self.start_with_windows) {
                                Ok(()) => {
                                    self.autostart_error = None;
                                }
                                Err(e) => {
                                    self.start_with_windows = !self.start_with_windows;
                                    self.autostart_error = Some(e);
                                }
                            }
                            if let Some(ref t) = self.tray {
                                t.set_autostart_enabled(self.start_with_windows);
                            }
                        }

                        if let Some(ref err) = self.autostart_error {
                            ui.label(RichText::new(err).size(11.0).color(ACCENT_RED));
                        }
                    });
                });
            });

        // Contenido principal
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG_DARK)
                    .inner_margin(egui::Margin::same(14.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.tab {
                        ActiveTab::Mixer => {
                            let prev_mic_muted = self.cfg.channel(ChannelId::Mic).muted;
                            let res = render_mixer_tab(
                                ui,
                                &mut self.cfg,
                                &snap,
                                &self.devices,
                                telemetry.mic_proc_db,
                                &mut self.app_filter,
                            );
                            if res.config_changed {
                                if res.master_changed {
                                    let m = self.cfg.channel(ChannelId::Master);
                                    self.last_known_hw_master = (m.volume, m.muted);
                                    self.master_sync_hold_until =
                                        Some(Instant::now() + Duration::from_millis(800));
                                }
                                let mic_mute_toggled =
                                    self.cfg.channel(ChannelId::Mic).muted != prev_mic_muted;
                                if res.mic_changed {
                                    if let Some(ref t) = self.tray {
                                        t.set_mic_muted(self.cfg.channel(ChannelId::Mic).muted);
                                    }
                                }
                                self.session_mgr.update_from_config(
                                    &self.cfg,
                                    SessionUpdateFlags {
                                        master_vol_changed: res.master_changed,
                                        mic_vol_changed: res.mic_changed,
                                        mic_device_changed: res.mic_device_changed,
                                        routing_changed: res.routing_changed,
                                        clear_default_overrides: res.clear_default_overrides,
                                    },
                                );
                                self.audio_engine.update_params(
                                    &self.cfg,
                                    res.rebuild_mic_audio || mic_mute_toggled,
                                    false,
                                );
                                self.mark_dirty();
                            }
                            if let Some(ch) = res.open_eq_for_channel {
                                self.cfg.eq.selected_channel = ch;
                                self.tab = ActiveTab::Equalizer;
                                self.audio_engine.update_params(&self.cfg, false, false);
                                self.mark_dirty();
                            }
                        }
                        ActiveTab::Equalizer => {
                            let res = render_eq_tab(
                                ui,
                                &mut self.cfg,
                                &mut self.all_presets,
                                &mut self.new_preset_name,
                                &mut self.apo_export_status,
                                &self.devices,
                                &telemetry,
                            );
                            if res.presets_changed {
                                self.presets_dirty = true;
                            }
                            if res.config_changed || res.rebuild_eq_audio || res.rebuild_mic_audio {
                                self.audio_engine.update_params(
                                    &self.cfg,
                                    res.rebuild_mic_audio,
                                    res.rebuild_eq_audio,
                                );
                                self.mark_dirty();
                            }
                        }
                        ActiveTab::Mic => {
                            let prev_mic_muted = self.cfg.channel(ChannelId::Mic).muted;
                            let res = render_mic_tab(
                                ui,
                                &mut self.cfg,
                                &self.devices,
                                &telemetry,
                            );
                            let mic_mute_toggled =
                                self.cfg.channel(ChannelId::Mic).muted != prev_mic_muted;
                            if res.mic_channel_changed || res.rebuild_mic_audio {
                                if res.mic_channel_changed {
                                    if let Some(ref t) = self.tray {
                                        t.set_mic_muted(self.cfg.channel(ChannelId::Mic).muted);
                                    }
                                }
                                self.session_mgr.update_from_config(
                                    &self.cfg,
                                    SessionUpdateFlags {
                                        mic_vol_changed: res.mic_channel_changed,
                                        mic_device_changed: res.rebuild_mic_audio,
                                        ..Default::default()
                                    },
                                );
                            }
                            if res.config_changed || res.rebuild_mic_audio {
                                self.audio_engine.update_params(
                                    &self.cfg,
                                    res.rebuild_mic_audio || mic_mute_toggled,
                                    false,
                                );
                                self.mark_dirty();
                            }
                        }
                    });
            });

        // Refresco suave a ~20 fps para medidores VU y sesiones WASAPI en vivo
        ctx.request_repaint_after(Duration::from_millis(50));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.wake_running.store(false, Ordering::Release);
        self.flush_persistence_if_due(true);
    }
}

fn apply_dark_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_DARK;
    visuals.panel_fill = BG_DARK;
    visuals.faint_bg_color = BG_PANEL;
    visuals.extreme_bg_color = Color32::from_rgb(10, 12, 18);
    visuals.widgets.noninteractive.bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(32, 38, 52);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(44, 52, 70);
    visuals.widgets.active.bg_fill = ACCENT_ORANGE;
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(255, 110, 64, 180);
    visuals.window_rounding = egui::Rounding::same(8.0);
    ctx.set_visuals(visuals);
}
