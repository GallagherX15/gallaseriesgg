use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::time::{Duration, Instant};

use egui::{Color32, RichText, Stroke, Vec2};

use crate::audio::devices::{enumerate_devices, DeviceList};
use crate::audio::engine::AudioEngine;
use crate::audio::sessions::{SessionUpdateFlags, WasapiSessionManager};
use crate::autostart;
use crate::config::presets::EqPreset;
use crate::config::{AppConfig, ChannelId, HotkeyConfig, ThemeId};
use crate::tray::{SystemTrayController, TrayAction};
use crate::ui::{
    eq_view::{render_eq_tab, EqViewState},
    mic_view::render_mic_tab,
    mixer_view::render_mixer_tab,
    theme::UiTheme,
    widgets::{
        draw_brand_badge, draw_status_dot, window_control_button, UiAnimState, WindowControlKind,
    },
};

#[cfg(target_os = "linux")]
fn is_hyprland_session() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
}

#[cfg(target_os = "linux")]
fn is_wayland_session() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
}

#[cfg(not(target_os = "linux"))]
fn is_hyprland_session() -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
fn is_wayland_session() -> bool {
    false
}

#[cfg(target_os = "linux")]
fn hyprctl_eval_or_legacy(lua_code: &str, legacy_dispatch: &[&str]) {
    let lua_ok = std::process::Command::new("hyprctl")
        .args(["eval", lua_code])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !lua_ok && !legacy_dispatch.is_empty() {
        let _ = std::process::Command::new("hyprctl")
            .arg("dispatch")
            .args(legacy_dispatch)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

#[cfg(target_os = "linux")]
fn hyprctl_float_and_resize(width: u32, height: u32, center: bool) {
    let pid = std::process::id();
    let center_lua = if center {
        format!("; hl.dispatch(hl.dsp.window.center({{window = 'pid:{pid}'}}))")
    } else {
        String::new()
    };
    let lua = format!(
        "hl.dispatch(hl.dsp.window.float({{window = 'pid:{pid}', state = true}})); \
         hl.dispatch(hl.dsp.window.resize({{window = 'pid:{pid}', x = {width}, y = {height}, exact = true}})){center_lua}"
    );
    let legacy_batch = if center {
        format!(
            "dispatch setfloating pid:{pid}; dispatch resizewindowpixel exact {width} {height},pid:{pid}; dispatch centerwindow"
        )
    } else {
        format!(
            "dispatch setfloating pid:{pid}; dispatch resizewindowpixel exact {width} {height},pid:{pid}"
        )
    };
    let lua_ok = std::process::Command::new("hyprctl")
        .args(["eval", &lua])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !lua_ok {
        let _ = std::process::Command::new("hyprctl")
            .args(["--batch", &legacy_batch])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

#[cfg(target_os = "linux")]
fn hyprctl_toggle_maximize(width: u32, height: u32) {
    let pid = std::process::id();
    let lua = format!(
        "local w = hl.get_window('pid:{pid}'); \
         if w then \
           hl.dispatch(hl.dsp.focus({{window = 'pid:{pid}'}})); \
           if w.fullscreen and w.fullscreen ~= 0 then \
             hl.dispatch(hl.dsp.window.fullscreen({{mode = 1}})); \
             hl.dispatch(hl.dsp.window.float({{window = 'pid:{pid}', state = true}})); \
             hl.dispatch(hl.dsp.window.resize({{window = 'pid:{pid}', x = {width}, y = {height}, exact = true}})); \
             hl.dispatch(hl.dsp.window.center({{window = 'pid:{pid}'}})); \
           else \
             hl.dispatch(hl.dsp.window.fullscreen({{mode = 1}})); \
           end \
         end"
    );
    let legacy_batch = format!(
        "dispatch fullscreen 1; dispatch setfloating pid:{pid}; dispatch resizewindowpixel exact {width} {height},pid:{pid}"
    );
    let lua_ok = std::process::Command::new("hyprctl")
        .args(["eval", &lua])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !lua_ok {
        let _ = std::process::Command::new("hyprctl")
            .args(["--batch", &legacy_batch])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

/// Restaura la ventana desde el workspace oculto de Hyprland (llamable desde el hilo de bandeja o IPC).
pub fn restore_hyprland_window_if_needed() {
    #[cfg(target_os = "linux")]
    if is_hyprland_session() {
        let pid = std::process::id();
        let lua = format!(
            "local w = hl.get_window('pid:{pid}'); \
             if w then \
               hl.dispatch(hl.dsp.window.move({{window = 'pid:{pid}', workspace = 'e+0'}})); \
               hl.dispatch(hl.dsp.focus({{window = 'pid:{pid}'}})); \
             end"
        );
        let legacy_arg = format!("e+0,pid:{pid}");
        hyprctl_eval_or_legacy(&lua, &["movetoworkspace", &legacy_arg]);
    }
}

fn hide_window_cleanly(ctx: &egui::Context) -> bool {
    #[cfg(target_os = "linux")]
    if is_hyprland_session() {
        let pid = std::process::id();
        // Mueve la ventana al workspace especial y cierra el overlay especial si Hyprland lo abrió
        let lua = format!(
            "local w = hl.get_window('pid:{pid}'); \
             if w then \
               local mon = w.monitor; \
               hl.dispatch(hl.dsp.window.move({{window = 'pid:{pid}', workspace = 'special:gallaseries', silent = true}})); \
               local sw = hl.get_active_special_workspace(mon); \
               if sw and sw.name == 'special:gallaseries' then \
                 hl.dispatch(hl.dsp.workspace.toggle_special('gallaseries')); \
               end \
             end"
        );
        let legacy_arg = format!("special:gallaseries,pid:{pid}");
        hyprctl_eval_or_legacy(&lua, &["movetoworkspacesilent", &legacy_arg]);
        return true;
    }
    if is_wayland_session() {
        // En Wayland genérico, Visible(false) suele dejar una superficie gris vacía en winit.
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        return false;
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    true
}

fn restore_window_cleanly(ctx: &egui::Context) {
    restore_hyprland_window_if_needed();
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Mixer,
    Equalizer,
    Mic,
}

pub struct GallaSeriesApp {
    tab: ActiveTab,
    cfg: AppConfig,
    applied_theme: ThemeId,
    all_presets: Vec<EqPreset>,
    devices: DeviceList,
    session_mgr: WasapiSessionManager,
    audio_engine: AudioEngine,
    tray: Option<SystemTrayController>,
    app_filter: String,
    new_preset_name: String,
    apo_export_status: Option<String>,
    persist_error: Option<String>,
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
    external_cmd_rx: mpsc::Receiver<String>,
    wake_running: Arc<AtomicBool>,
    // Nuevo estado v2.0: animaciones adaptativas 60 FPS, caché EQ y modal de atajos
    anim: UiAnimState,
    eq_view_state: EqViewState,
    last_frame_instant: Instant,
    show_hotkeys_modal: bool,
    hotkey_draft: HotkeyConfig,
    hotkey_status: Option<(bool, String)>,
    is_maximized: bool,
    #[cfg(target_os = "linux")]
    hypr_init_frames: u8,
}

#[cfg(target_os = "windows")]
fn spawn_external_wake_listener(
    ctx: egui::Context,
    show_flag: Arc<AtomicBool>,
    _cmd_tx: mpsc::Sender<String>,
    running: Arc<AtomicBool>,
) {
    std::thread::Builder::new()
        .name("galla-wake-listener".to_string())
        .spawn(move || {
            use windows::core::PCWSTR;
            use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
            use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

            let ev_name: Vec<u16> = "Local\\GallaSeriesGG_ShowWindow\0".encode_utf16().collect();
            // SAFETY: `ev_name` is NUL-terminated UTF-16 valid for the call duration.
            let Ok(ev) = (unsafe { CreateEventW(None, false, false, PCWSTR(ev_name.as_ptr())) })
            else {
                return;
            };
            while running.load(Ordering::Acquire) {
                // SAFETY: `ev` is a valid event handle owned by this thread.
                let res = unsafe { WaitForSingleObject(ev, 250) };
                if res == WAIT_OBJECT_0 {
                    show_flag.store(true, Ordering::Release);
                    ctx.request_repaint();
                }
            }
            // SAFETY: Close owned handle exactly once on exit.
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
    cmd_tx: mpsc::Sender<String>,
    running: Arc<AtomicBool>,
) {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    let sock_path = crate::linux_ipc_socket_path();
    let _ = std::fs::remove_file(&sock_path);
    let Ok(listener) = UnixListener::bind(&sock_path) else {
        return;
    };
    let _ = std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o600));
    let _ = listener.set_nonblocking(true);

    std::thread::Builder::new()
        .name("galla-wake-listener".to_string())
        .spawn(move || {
            while running.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(80)));
                        let mut buf = [0_u8; 128];
                        if let Ok(n) = stream.read(&mut buf) {
                            let cmd = String::from_utf8_lossy(&buf[..n]).trim().to_string();
                            if !cmd.is_empty() && cmd != "SHOW" {
                                let _ = cmd_tx.send(cmd);
                            }
                        }
                        restore_hyprland_window_if_needed();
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
    _cmd_tx: mpsc::Sender<String>,
    _running: Arc<AtomicBool>,
) {
}

impl GallaSeriesApp {
    pub fn new(cc: &eframe::CreationContext<'_>, start_minimized: bool) -> Self {
        let mut cfg = AppConfig::load();
        cfg.channel_mut(ChannelId::Master).output_device = None;
        let theme = UiTheme::from_id(cfg.theme);
        theme.apply_to_ctx(&cc.egui_ctx);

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
            &cfg.hotkeys,
        )
        .ok();

        let master = cfg.channel(ChannelId::Master);
        let last_known_hw_master = (master.volume, master.muted);
        let external_show_flag = Arc::new(AtomicBool::new(false));
        let (external_cmd_tx, external_cmd_rx) = mpsc::channel();
        let wake_running = Arc::new(AtomicBool::new(true));
        spawn_external_wake_listener(
            cc.egui_ctx.clone(),
            Arc::clone(&external_show_flag),
            external_cmd_tx,
            Arc::clone(&wake_running),
        );

        let applied_theme = cfg.theme;
        let hotkey_draft = cfg.hotkeys.clone();
        let mut anim = UiAnimState::default();
        let active_eq_ch = cfg.active_eq_channel();
        let init_eq = cfg.channel_eq(active_eq_ch);
        anim.eq_last_channel = active_eq_ch;
        anim.eq_display_preamp = if init_eq.bypass {
            0.0
        } else {
            init_eq.current.preamp_db
        };
        for i in 0..10 {
            anim.eq_display_gains[i] = if init_eq.bypass {
                0.0
            } else {
                init_eq.current.bands[i].gain_db
            };
        }

        let mut app = Self {
            tab: ActiveTab::Mixer,
            cfg,
            applied_theme,
            all_presets,
            devices,
            session_mgr,
            audio_engine,
            tray,
            app_filter: String::new(),
            new_preset_name: String::new(),
            apo_export_status: None,
            persist_error: None,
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
            external_cmd_rx,
            wake_running,
            anim,
            eq_view_state: EqViewState::default(),
            last_frame_instant: Instant::now(),
            show_hotkeys_modal: false,
            hotkey_draft,
            hotkey_status: None,
            is_maximized: false,
            #[cfg(target_os = "linux")]
            hypr_init_frames: 0,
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

    fn toggle_mic_mute(&mut self) {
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

    fn cycle_active_eq_preset(&mut self) {
        let ch = self.cfg.active_eq_channel();
        let mut pool = EqPreset::builtin_presets_for_channel(ch);
        pool.extend(self.all_presets.iter().filter(|p| !p.builtin).cloned());
        if pool.is_empty() {
            return;
        }
        let cur_name = self.cfg.channel_eq(ch).active_preset_name.clone();
        let next_idx = pool
            .iter()
            .position(|p| p.name == cur_name)
            .map(|i| (i + 1) % pool.len())
            .unwrap_or(0);
        let next = pool[next_idx].clone();
        let ch_eq = self.cfg.channel_eq_mut(ch);
        ch_eq.active_preset_name = next.name.clone();
        ch_eq.current = next;
        ch_eq.bypass = false;
        self.audio_engine.update_params(&self.cfg, false, false);
        self.mark_dirty();
    }

    fn apply_window_mode(&mut self, ctx: &egui::Context, compact: bool) {
        self.cfg.compact_mode = compact;
        let (w, h) = if compact { (800_u32, 480_u32) } else { (1060_u32, 725_u32) };
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(w as f32, h as f32)));
        #[cfg(target_os = "linux")]
        if is_hyprland_session() && !self.is_maximized {
            hyprctl_float_and_resize(w, h, false);
        }
        self.mark_dirty();
    }

    fn toggle_maximize(&mut self, ctx: &egui::Context) {
        self.is_maximized = !self.is_maximized;
        #[cfg(target_os = "linux")]
        if is_hyprland_session() {
            let (w, h) = if self.cfg.compact_mode {
                (800_u32, 480_u32)
            } else {
                (1060_u32, 725_u32)
            };
            hyprctl_toggle_maximize(w, h);
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(self.is_maximized));
    }

    fn mark_dirty(&mut self) {
        if self.config_dirty_since.is_none() {
            self.config_dirty_since = Some(Instant::now());
        }
    }

    fn flush_persistence_if_due(&mut self, force: bool) {
        if let Some(t) = self.config_dirty_since {
            if force || t.elapsed() >= Duration::from_millis(300) {
                match self.cfg.save() {
                    Ok(()) => self.persist_error = None,
                    Err(e) => self.persist_error = Some(e),
                }
                self.config_dirty_since = None;
            }
        }
        if self.presets_dirty {
            if let Err(e) = AppConfig::save_custom_presets(&self.all_presets) {
                self.persist_error = Some(e);
            }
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
                    restore_window_cleanly(ctx);
                }
                TrayAction::ToggleMicMute => {
                    self.toggle_mic_mute();
                }
                TrayAction::ChatMixStep(delta) => {
                    self.cfg.chat_mix = (self.cfg.chat_mix + delta).clamp(-1.0, 1.0);
                    self.session_mgr
                        .update_from_config(&self.cfg, SessionUpdateFlags::default());
                    self.mark_dirty();
                }
                TrayAction::CycleEqPreset => {
                    self.cycle_active_eq_preset();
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

    fn render_hotkeys_modal(&mut self, ctx: &egui::Context, theme: UiTheme) {
        if !self.show_hotkeys_modal {
            return;
        }
        let mut open = self.show_hotkeys_modal;
        egui::Window::new("Atajos Globales de Teclado")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(410.0, 235.0))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("Formato: Ctrl+Shift+M, Ctrl+Alt+Left, F9, etc.")
                        .size(11.5)
                        .color(theme.text_muted),
                );
                if let Some(ref t) = self.tray {
                    if !t.hotkeys_available() {
                        ui.label(
                            RichText::new("Nota: en Wayland puro los atajos globales X11 están limitados por el compositor.")
                                .size(11.0)
                                .color(theme.accent_amber),
                        );
                    }
                }
                ui.add_space(6.0);

                egui::Grid::new("hotkeys_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Silenciar Micrófono:");
                        ui.text_edit_singleline(&mut self.hotkey_draft.mic_mute);
                        ui.end_row();

                        ui.label("ChatMix → Más Game:");
                        ui.text_edit_singleline(&mut self.hotkey_draft.chatmix_game);
                        ui.end_row();

                        ui.label("ChatMix → Más Chat:");
                        ui.text_edit_singleline(&mut self.hotkey_draft.chatmix_chat);
                        ui.end_row();

                        ui.label("Cambiar Perfil EQ:");
                        ui.text_edit_singleline(&mut self.hotkey_draft.cycle_eq_preset);
                        ui.end_row();
                    });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Aplicar atajos")
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(theme.accent_primary)
                            .rounding(6.0),
                        )
                        .clicked()
                    {
                        self.cfg.hotkeys = self.hotkey_draft.clone();
                        self.cfg.global_mic_mute_hotkey = self.cfg.hotkeys.mic_mute.clone();
                        if let Some(ref mut t) = self.tray {
                            match t.reload_hotkeys(&self.cfg.hotkeys) {
                                Ok(n) => {
                                    self.hotkey_status = Some((
                                        true,
                                        format!("{n} atajos registrados correctamente"),
                                    ));
                                }
                                Err(e) => {
                                    self.hotkey_status = Some((false, e));
                                }
                            }
                        } else {
                            self.hotkey_status = Some((true, "Atajos guardados en config.json".to_string()));
                        }
                        self.mark_dirty();
                    }

                    if ui.button("Restablecer").clicked() {
                        self.hotkey_draft = HotkeyConfig::default();
                    }
                });

                if let Some((ok, ref msg)) = self.hotkey_status {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(msg).size(11.0).color(if ok {
                            theme.accent_green
                        } else {
                            theme.accent_red
                        }),
                    );
                }
            });
        self.show_hotkeys_modal = open;
    }

    /// Permite redimensionar la ventana sin bordes (`decorations = false`) desde sus 8 bordes/esquinas
    /// en Windows y escritorios flotantes de Linux.
    fn handle_borderless_window_resize(&self, ctx: &egui::Context) {
        if self.is_maximized || self.anim.dragging_app.is_some() {
            return;
        }
        let rect = ctx.screen_rect();
        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
            return;
        };
        let border = 6.0;
        let left = pos.x <= rect.min.x + border;
        let right = pos.x >= rect.max.x - border;
        let top = pos.y <= rect.min.y + border;
        let bottom = pos.y >= rect.max.y - border;

        let dir = match (left, right, top, bottom) {
            (true, _, true, _) => Some((egui::ResizeDirection::NorthWest, egui::CursorIcon::ResizeNwSe)),
            (_, true, true, _) => Some((egui::ResizeDirection::NorthEast, egui::CursorIcon::ResizeNeSw)),
            (true, _, _, true) => Some((egui::ResizeDirection::SouthWest, egui::CursorIcon::ResizeNeSw)),
            (_, true, _, true) => Some((egui::ResizeDirection::SouthEast, egui::CursorIcon::ResizeNwSe)),
            (true, _, _, _) => Some((egui::ResizeDirection::West, egui::CursorIcon::ResizeHorizontal)),
            (_, true, _, _) => Some((egui::ResizeDirection::East, egui::CursorIcon::ResizeHorizontal)),
            (_, _, true, _) => Some((egui::ResizeDirection::North, egui::CursorIcon::ResizeVertical)),
            (_, _, _, true) => Some((egui::ResizeDirection::South, egui::CursorIcon::ResizeVertical)),
            _ => None,
        };

        if let Some((resize_dir, cursor)) = dir {
            ctx.set_cursor_icon(cursor);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(resize_dir));
            }
        }
    }
}

impl eframe::App for GallaSeriesApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_frame_instant)
            .as_secs_f32()
            .clamp(0.001, 0.1);
        self.last_frame_instant = now;

        if self.external_show_flag.swap(false, Ordering::AcqRel) {
            self.window_hidden = false;
            restore_window_cleanly(ctx);
        }
        while let Ok(cmd) = self.external_cmd_rx.try_recv() {
            for part in cmd.split_whitespace() {
                match part {
                    "TAB:MIXER" => self.tab = ActiveTab::Mixer,
                    "TAB:EQ" => self.tab = ActiveTab::Equalizer,
                    "TAB:MIC" => self.tab = ActiveTab::Mic,
                    "THEME:OBSIDIAN" => self.cfg.theme = ThemeId::ObsidianStudio,
                    "THEME:CYBER" => self.cfg.theme = ThemeId::SonarCyber,
                    "THEME:NORDIC" => self.cfg.theme = ThemeId::NordicConsole,
                    "VIEW:FULL" => self.apply_window_mode(ctx, false),
                    "VIEW:COMPACT" => self.apply_window_mode(ctx, true),
                    "PRESET:VAL" => {
                        let p = EqPreset::game_valorant_cs2();
                        self.cfg.eq.selected_channel = ChannelId::Game;
                        let ch_eq = self.cfg.channel_eq_mut(ChannelId::Game);
                        ch_eq.active_preset_name = p.name.clone();
                        ch_eq.current = p;
                        ch_eq.bypass = false;
                    }
                    _ => {}
                }
            }
        }
        self.handle_tray_actions(ctx);

        // Aplicar tema si cambió en caliente
        if self.applied_theme != self.cfg.theme {
            UiTheme::from_id(self.cfg.theme).apply_to_ctx(ctx);
            self.applied_theme = self.cfg.theme;
        }
        let theme = UiTheme::from_id(self.cfg.theme);

        // Interceptar el cierre de ventana para minimizar a la bandeja sin cortar el audio
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_exit {
            if self.cfg.minimize_to_tray_on_close && self.tray.is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.window_hidden = hide_window_cleanly(ctx);
                self.flush_persistence_if_due(true);
                if self.window_hidden && !is_wayland_session() {
                    return;
                }
            } else {
                self.flush_persistence_if_due(true);
            }
        }

        self.flush_persistence_if_due(false);

        if self.window_hidden && !is_wayland_session() {
            ctx.request_repaint_after(Duration::from_millis(500));
            return;
        }

        if let Some(m) = ctx.input(|i| i.viewport().maximized) {
            if !is_hyprland_session() {
                self.is_maximized = m;
            }
        }

        // En Hyprland: abrir inicialmente como ventana flotante centrada con su tamaño exacto
        #[cfg(target_os = "linux")]
        if is_hyprland_session() && self.hypr_init_frames < 4 {
            self.hypr_init_frames += 1;
            if self.hypr_init_frames == 3 {
                let (w, h) = if self.cfg.compact_mode {
                    (800_u32, 480_u32)
                } else {
                    (1060_u32, 725_u32)
                };
                hyprctl_float_and_resize(w, h, true);
            }
        }

        while let Ok(new_devs) = self.device_rx.try_recv() {
            self.devices = new_devs;
        }

        let snap = self.session_mgr.snapshot();
        let telemetry = self.audio_engine.telemetry();

        // Actualizar física balística de vúmetros y morphing de curva EQ (60 FPS adaptativo)
        let mut needs_fast_repaint = self.anim.dragging_app.is_some();
        for ch in ChannelId::ALL {
            let target_peak = match ch {
                ChannelId::Master => snap.master_peak,
                ChannelId::Mic => {
                    let norm = ((telemetry.mic_proc_db + 60.0) / 60.0).clamp(0.0, 1.0);
                    norm.max(snap.mic_endpoint_peak)
                }
                _ => snap
                    .sessions
                    .iter()
                    .filter(|s| self.cfg.resolve_app_assignment(&s.exe_name) == Some(ch))
                    .map(|s| s.peak)
                    .fold(0.0_f32, f32::max),
            };
            let idx = UiAnimState::channel_index(ch);
            if self.anim.channel_meters[idx].update(target_peak, dt) {
                needs_fast_repaint = true;
            }
        }

        let raw_norm = ((telemetry.mic_raw_db + 60.0) / 60.0).clamp(0.0, 1.0);
        let proc_norm = ((telemetry.mic_proc_db + 60.0) / 60.0).clamp(0.0, 1.0);
        if self.anim.mic_raw_meter.update(raw_norm, dt) {
            needs_fast_repaint = true;
        }
        if self.anim.mic_proc_meter.update(proc_norm, dt) {
            needs_fast_repaint = true;
        }
        let smooth_k = 1.0 - (-dt * 14.0).exp();
        self.anim.mic_vad_smooth += (telemetry.mic_vad - self.anim.mic_vad_smooth) * smooth_k;
        self.anim.mic_gr_smooth += (telemetry.mic_comp_gr_db - self.anim.mic_gr_smooth) * smooth_k;

        let active_eq_ch = self.cfg.active_eq_channel();
        let active_eq_ref = self.cfg.channel_eq(active_eq_ch);
        if self
            .anim
            .update_eq_morph(active_eq_ch, &active_eq_ref.current, active_eq_ref.bypass, dt)
        {
            needs_fast_repaint = true;
        }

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

        // Sincronización bidireccional Master con el SO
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

        // Barra superior de navegación v2.0 (Logo + Tabs segmentados + zona de arrastre + Tema + Vista + Atajos + Controles de ventana)
        egui::TopBottomPanel::top("top_nav")
            .frame(
                egui::Frame::none()
                    .fill(theme.bg_panel)
                    .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                    .stroke(Stroke::new(1.0_f32, theme.border_subtle)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    draw_brand_badge(ui, theme);
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new("GallaSeries")
                            .strong()
                            .size(15.5)
                            .color(theme.text_primary),
                    );
                    ui.label(
                        RichText::new("GG")
                            .strong()
                            .size(15.5)
                            .color(theme.accent_primary),
                    );

                    ui.add_space(8.0);

                    // Navegación segmentada tipo píldora
                    theme.well_frame(3.0).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            for (tab, label) in [
                                (ActiveTab::Mixer, "Mezclador"),
                                (ActiveTab::Equalizer, "EQ 10B"),
                                (ActiveTab::Mic, "Estudio Mic"),
                            ] {
                                let selected = self.tab == tab;
                                let btn = egui::Button::new(
                                    RichText::new(label)
                                        .strong()
                                        .size(12.0)
                                        .color(if selected {
                                            Color32::WHITE
                                        } else {
                                            theme.text_muted
                                        }),
                                )
                                .fill(if selected {
                                    theme.accent_primary
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .stroke(Stroke::NONE)
                                .rounding(5.5);
                                if ui.add(btn).clicked() {
                                    self.tab = tab;
                                }
                            }
                        });
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;

                        // Controles nativos vectoriales de ventana: Cerrar (×), Expandir (□), Minimizar (—)
                        let close_tip = if self.cfg.minimize_to_tray_on_close && self.tray.is_some()
                        {
                            "Ocultar a bandeja (desmarca 'A bandeja' o usa Bandeja → Salir para cerrar)"
                        } else {
                            "Cerrar GallaSeries GG"
                        };
                        if window_control_button(ui, WindowControlKind::Close, theme, close_tip)
                            .clicked()
                        {
                            if self.cfg.minimize_to_tray_on_close && self.tray.is_some() {
                                self.flush_persistence_if_due(true);
                                self.window_hidden = hide_window_cleanly(ctx);
                            } else {
                                self.allow_exit = true;
                                self.flush_persistence_if_due(true);
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }

                        if window_control_button(
                            ui,
                            WindowControlKind::Maximize {
                                is_maximized: self.is_maximized,
                            },
                            theme,
                            if self.is_maximized {
                                "Restaurar ventana flotante"
                            } else {
                                "Expandir ventana"
                            },
                        )
                        .clicked()
                        {
                            self.toggle_maximize(ctx);
                        }

                        if window_control_button(
                            ui,
                            WindowControlKind::Minimize,
                            theme,
                            "Minimizar (clic en el ícono de bandeja para restaurar)",
                        )
                        .clicked()
                        {
                            self.flush_persistence_if_due(true);
                            #[cfg(target_os = "linux")]
                            if is_hyprland_session() {
                                self.window_hidden = hide_window_cleanly(ctx);
                            } else {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                            }
                            #[cfg(not(target_os = "linux"))]
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }

                        ui.separator();

                        if window_control_button(
                            ui,
                            WindowControlKind::Refresh,
                            theme,
                            "Refrescar dispositivos de audio",
                        )
                        .clicked()
                        {
                            self.request_device_refresh(Some(ctx.clone()));
                        }

                        // Botón Atajos Globales
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Atajos").size(11.5).color(theme.text_primary),
                                )
                                .fill(theme.bg_well)
                                .rounding(6.0),
                            )
                            .on_hover_text("Configurar atajos globales de teclado")
                            .clicked()
                        {
                            self.hotkey_draft = self.cfg.hotkeys.clone();
                            self.hotkey_status = None;
                            self.show_hotkeys_modal = !self.show_hotkeys_modal;
                        }

                        // Toggle Vista Compacta / Completa
                        let view_lbl = if self.cfg.compact_mode {
                            "Compacta"
                        } else {
                            "Completa"
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("Vista: {view_lbl}"))
                                        .size(11.5)
                                        .color(if self.cfg.compact_mode {
                                            theme.accent_primary
                                        } else {
                                            theme.text_primary
                                        }),
                                )
                                .fill(theme.bg_well)
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if self.cfg.compact_mode {
                                        theme.accent_primary
                                    } else {
                                        theme.border_subtle
                                    },
                                ))
                                .rounding(6.0),
                            )
                            .on_hover_text("Alternar entre Vista Completa (nombres + lista) y Vista Compacta (íconos con tooltip)")
                            .clicked()
                        {
                            let next = !self.cfg.compact_mode;
                            self.apply_window_mode(ctx, next);
                        }

                        // Selector de los 3 Temas en vivo
                        let theme_btn = egui::Button::new(
                            RichText::new(format!("Tema: {}", self.cfg.theme.short_label()))
                                .size(11.5)
                                .color(theme.text_primary),
                        )
                        .fill(theme.bg_well)
                        .rounding(6.0);
                        let theme_resp = ui
                            .add(theme_btn)
                            .on_hover_text("Clic para cambiar de tema en vivo (Obsidian / Cyber / Nordic). Clic derecho para elegir.");
                        if theme_resp.clicked() {
                            self.cfg.theme = self.cfg.theme.next();
                            self.mark_dirty();
                        }
                        theme_resp.context_menu(|ui| {
                            for tid in ThemeId::ALL {
                                if ui
                                    .selectable_label(self.cfg.theme == tid, tid.label())
                                    .clicked()
                                {
                                    self.cfg.theme = tid;
                                    self.mark_dirty();
                                    ui.close_menu();
                                }
                            }
                        });

                        // Badge estado Micrófono
                        let mic_muted = self.cfg.channel(ChannelId::Mic).muted;
                        let mic_badge = egui::Button::new(
                            RichText::new(if mic_muted { "MIC MUTE" } else { "MIC ON" })
                                .strong()
                                .size(11.0)
                                .color(Color32::WHITE),
                        )
                        .fill(if mic_muted {
                            Color32::from_rgb(185, 28, 28)
                        } else {
                            Color32::from_rgb(20, 110, 65)
                        })
                        .rounding(6.0);
                        if ui
                            .add(mic_badge)
                            .on_hover_text(format!(
                                "Silenciar/activar micrófono ({})",
                                self.cfg.hotkeys.mic_mute
                            ))
                            .clicked()
                        {
                            self.toggle_mic_mute();
                        }

                        // Espacio libre central dedicado a arrastrar la ventana (sin interferir con ningún botón)
                        let drag_w = ui.available_width();
                        if drag_w > 12.0 {
                            let (_drag_rect, drag_resp) = ui.allocate_exact_size(
                                Vec2::new(drag_w, 26.0),
                                egui::Sense::click_and_drag(),
                            );
                            if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                            }
                            if drag_resp.double_clicked() {
                                self.toggle_maximize(ctx);
                            }
                        }
                    });
                });
            });

        // Barra inferior de estado
        egui::TopBottomPanel::bottom("bottom_bar")
            .frame(
                egui::Frame::none()
                    .fill(theme.bg_panel)
                    .inner_margin(egui::Margin::symmetric(12.0, 5.0))
                    .stroke(Stroke::new(1.0_f32, theme.border_subtle)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let mic_ok = telemetry.mic_stream_active;
                    draw_status_dot(
                        ui,
                        if mic_ok {
                            theme.accent_green
                        } else {
                            theme.accent_red
                        },
                        3.5,
                    );
                    ui.label(
                        RichText::new(if mic_ok {
                            format!("DSP {} Hz", telemetry.mic_sample_rate)
                        } else {
                            "DSP en espera".to_string()
                        })
                        .size(11.0)
                        .color(if mic_ok {
                            theme.accent_green
                        } else {
                            theme.accent_red
                        }),
                    );
                    ui.separator();
                    let active_ch = self.cfg.active_eq_channel();
                    let active_eq_name = &self.cfg.channel_eq(active_ch).active_preset_name;
                    ui.label(
                        RichText::new(format!("EQ {}: {}", active_ch.short_label(), active_eq_name))
                            .size(11.0)
                            .color(theme.text_muted),
                    );
                    if let Some(ref perr) = self.persist_error {
                        ui.separator();
                        ui.label(RichText::new(perr).size(10.5).color(theme.accent_red));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .checkbox(&mut self.cfg.minimize_to_tray_on_close, "A bandeja")
                            .changed()
                        {
                            self.mark_dirty();
                        }
                        ui.separator();
                        let autostart_label = if cfg!(target_os = "windows") {
                            "Auto-inicio Win"
                        } else {
                            "Auto-inicio"
                        };
                        if ui
                            .checkbox(&mut self.start_with_windows, autostart_label)
                            .changed()
                        {
                            match autostart::set_autostart_enabled(self.start_with_windows) {
                                Ok(()) => self.autostart_error = None,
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
                            ui.label(RichText::new(err).size(10.5).color(theme.accent_red));
                        }
                    });
                });
            });

        // Contenido principal
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(theme.bg_app)
                    .inner_margin(egui::Margin::same(if self.cfg.compact_mode { 9.0 } else { 12.0 })),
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
                                &mut self.anim,
                                theme,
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
                                &mut self.anim,
                                &mut self.eq_view_state,
                                theme,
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
                                &self.anim,
                                theme,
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

        self.render_hotkeys_modal(ctx, theme);
        self.handle_borderless_window_resize(ctx);

        // Frame pacing adaptativo: 60 FPS fluidos con actividad/animaciones -> 10 FPS en reposo
        let repaint_ms = if needs_fast_repaint { 16 } else { 100 };
        ctx.request_repaint_after(Duration::from_millis(repaint_ms));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.wake_running.store(false, Ordering::Release);
        self.flush_persistence_if_due(true);
    }
}
