use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
#[cfg(not(target_os = "linux"))]
use tray_icon::TrayIcon;
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

use crate::config::presets::EqPreset;

#[derive(Debug, Clone)]
pub enum TrayAction {
    ShowWindow,
    ToggleMicMute,
    ToggleAutoStart,
    SelectPreset(String),
    Quit,
}

pub struct SystemTrayController {
    #[cfg(not(target_os = "linux"))]
    _tray_icon: TrayIcon,
    _hotkey_manager: Option<GlobalHotKeyManager>,
    #[cfg(not(target_os = "linux"))]
    pub mic_mute_item: CheckMenuItem,
    #[cfg(not(target_os = "linux"))]
    pub autostart_item: CheckMenuItem,
    #[cfg(target_os = "linux")]
    ui_tx: std::sync::mpsc::Sender<TrayUiMsg>,
    pub actions: Arc<Mutex<VecDeque<TrayAction>>>,
}

#[cfg(target_os = "linux")]
enum TrayUiMsg {
    SetMicMuted(bool),
    SetAutostart(bool),
    QuitGtk,
}

/// Genera un ícono RGBA nítido (32x32) con estética oscura + onda acústica naranja/azul.
pub fn generate_app_icon_rgba() -> (Vec<u8>, u32, u32) {
    let size = 32_u32;
    let mut rgba = vec![0_u8; (size * size * 4) as usize];

    for y in 0..size {
        for x in 0..size {
            let idx = ((y * size + x) * 4) as usize;
            let fx = x as f32 - 15.5;
            let fy = y as f32 - 15.5;
            let dist = (fx * fx + fy * fy).sqrt();

            if dist <= 15.0 {
                // Fondo circular oscuro con borde sutil
                let (mut r, mut g, mut b) = if dist > 13.6 {
                    (255_u8, 110_u8, 64_u8) // anillo naranja Sonar
                } else {
                    (18_u8, 22_u8, 30_u8)
                };

                // Barras de ecualizador estilizadas en el centro
                let bar_height = match x {
                    8..=10 => 5.0,
                    12..=14 => 9.5,
                    16..=18 => 7.0,
                    20..=22 => 10.5,
                    _ => 0.0,
                };
                if bar_height > 0.0 && fy.abs() <= bar_height {
                    if x < 15 {
                        r = 56;
                        g = 189;
                        b = 248; // azul cian
                    } else {
                        r = 255;
                        g = 110;
                        b = 64; // naranja
                    }
                }

                let alpha = if dist > 14.3 {
                    ((15.0 - dist).clamp(0.0, 1.0) * 255.0) as u8
                } else {
                    255
                };
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = alpha;
            }
        }
    }

    (rgba, size, size)
}

/// Escribe `icon.ico` en `%APPDATA%\gallaseriesgg\icon.ico` si no existe.
pub fn ensure_ico_asset() -> std::path::PathBuf {
    let dir = crate::config::AppConfig::config_dir();
    let path = dir.join("icon.ico");
    if path.exists() {
        return path;
    }
    if std::fs::create_dir_all(&dir).is_err() {
        return path;
    }
    let (rgba, w, h) = generate_app_icon_rgba();
    // ICO header (6 bytes) + ICONDIRENTRY (16 bytes) + BITMAPINFOHEADER (40 bytes) + XOR BGRA + AND mask
    let mut ico = Vec::with_capacity(6 + 16 + 40 + (w * h * 4) as usize + (w * h / 8) as usize);
    // ICONDIR
    ico.extend_from_slice(&0_u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1_u16.to_le_bytes()); // type = 1 (ICO)
    ico.extend_from_slice(&1_u16.to_le_bytes()); // count = 1
    // ICONDIRENTRY
    ico.push(w as u8);
    ico.push(h as u8);
    ico.push(0); // colors
    ico.push(0); // reserved
    ico.extend_from_slice(&1_u16.to_le_bytes()); // planes
    ico.extend_from_slice(&32_u16.to_le_bytes()); // bpp
    let bmp_size = 40 + w * h * 4 + (w * h / 8);
    ico.extend_from_slice(&bmp_size.to_le_bytes());
    ico.extend_from_slice(&22_u32.to_le_bytes()); // offset = 6 + 16
    // BITMAPINFOHEADER
    ico.extend_from_slice(&40_u32.to_le_bytes());
    ico.extend_from_slice(&(w as i32).to_le_bytes());
    ico.extend_from_slice(&((h * 2) as i32).to_le_bytes()); // height * 2 for XOR+AND
    ico.extend_from_slice(&1_u16.to_le_bytes()); // planes
    ico.extend_from_slice(&32_u16.to_le_bytes()); // bpp
    ico.extend_from_slice(&0_u32.to_le_bytes()); // BI_RGB
    ico.extend_from_slice(&(w * h * 4).to_le_bytes());
    ico.extend_from_slice(&0_i32.to_le_bytes());
    ico.extend_from_slice(&0_i32.to_le_bytes());
    ico.extend_from_slice(&0_u32.to_le_bytes());
    ico.extend_from_slice(&0_u32.to_le_bytes());
    // Pixel data bottom-up BGRA
    for y in (0..h).rev() {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            ico.push(rgba[idx + 2]);
            ico.push(rgba[idx + 1]);
            ico.push(rgba[idx]);
            ico.push(rgba[idx + 3]);
        }
    }
    // AND mask (all 0s since alpha channel handles transparency)
    ico.resize(ico.len() + ((w * h) / 8) as usize, 0);
    let _ = std::fs::write(&path, ico);
    path
}

impl SystemTrayController {
    pub fn init(
        egui_ctx: egui::Context,
        mic_muted: bool,
        autostart_enabled: bool,
        presets: &[EqPreset],
    ) -> Result<Self, String> {
        let actions: Arc<Mutex<VecDeque<TrayAction>>> = Arc::new(Mutex::new(VecDeque::new()));

        // Atajo global Ctrl+Shift+M para silenciar/activar micrófono al instante.
        // En Wayland puro, global-hotkey usa X11 sin XInitThreads y puede bloquear/fallar.
        let use_x11_hotkey = if cfg!(target_os = "linux") {
            std::env::var_os("WAYLAND_DISPLAY").is_none()
        } else {
            true
        };
        let hotkey_manager = if use_x11_hotkey {
            GlobalHotKeyManager::new().ok()
        } else {
            None
        };
        let mic_hotkey = HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyM);
        let mic_hotkey_id = mic_hotkey.id();
        if let Some(ref mgr) = hotkey_manager {
            let _ = mgr.register(mic_hotkey);
        }

        // Handler inmediato de menú contextual de bandeja
        {
            let q = Arc::clone(&actions);
            let ctx = egui_ctx.clone();
            MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
                let id = ev.id.0.as_str();
                let act = if id == "show_window" {
                    wake_window(&ctx);
                    Some(TrayAction::ShowWindow)
                } else if id == "toggle_mic_mute" {
                    Some(TrayAction::ToggleMicMute)
                } else if id == "toggle_autostart" {
                    Some(TrayAction::ToggleAutoStart)
                } else if id == "quit_app" {
                    wake_window(&ctx);
                    Some(TrayAction::Quit)
                } else if let Some(name) = id.strip_prefix("preset:") {
                    Some(TrayAction::SelectPreset(name.to_string()))
                } else {
                    None
                };
                if let Some(a) = act {
                    if let Ok(mut buf) = q.lock() {
                        buf.push_back(a);
                    }
                    ctx.request_repaint();
                }
            }));
        }

        // Handler de clic izquierdo en el ícono de la bandeja para restaurar ventana
        {
            let q = Arc::clone(&actions);
            let ctx = egui_ctx.clone();
            TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
                | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } = ev
                {
                    wake_window(&ctx);
                    if let Ok(mut buf) = q.lock() {
                        buf.push_back(TrayAction::ShowWindow);
                    }
                    ctx.request_repaint();
                }
            }));
        }

        // Handler de atajo global
        if hotkey_manager.is_some() {
            let q = Arc::clone(&actions);
            let ctx = egui_ctx;
            GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
                if ev.id == mic_hotkey_id && ev.state == HotKeyState::Pressed {
                    if let Ok(mut buf) = q.lock() {
                        buf.push_back(TrayAction::ToggleMicMute);
                    }
                    ctx.request_repaint();
                }
            }));
        }

        #[cfg(not(target_os = "linux"))]
        {
            let (menu, mic_mute_item, autostart_item) =
                build_tray_menu(mic_muted, autostart_enabled, presets);
            let (rgba, w, h) = generate_app_icon_rgba();
            let icon =
                Icon::from_rgba(rgba, w, h).map_err(|e| format!("Icono tray inválido: {e}"))?;

            let tray_icon = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .with_tooltip("GallaSeries GG — Mezclador, EQ y RNNoise")
                .with_icon(icon)
                .build()
                .map_err(|e| format!("Error creando tray icon: {e}"))?;

            Ok(Self {
                _tray_icon: tray_icon,
                _hotkey_manager: hotkey_manager,
                mic_mute_item,
                autostart_item,
                actions,
            })
        }

        #[cfg(target_os = "linux")]
        {
            let (ui_tx, ui_rx) = std::sync::mpsc::channel::<TrayUiMsg>();
            let presets_owned = presets.to_vec();
            std::thread::Builder::new()
                .name("galla-gtk-tray".to_string())
                .spawn(move || {
                    if gtk::init().is_err() {
                        return;
                    }
                    let (menu, mic_mute_item, autostart_item) =
                        build_tray_menu(mic_muted, autostart_enabled, &presets_owned);
                    let (rgba, w, h) = generate_app_icon_rgba();
                    let Ok(icon) = Icon::from_rgba(rgba, w, h) else {
                        return;
                    };
                    let Ok(_tray_icon) = TrayIconBuilder::new()
                        .with_menu(Box::new(menu))
                        .with_menu_on_left_click(false)
                        .with_tooltip("GallaSeries GG — Mezclador, EQ y RNNoise")
                        .with_icon(icon)
                        .build()
                    else {
                        return;
                    };

                    gtk::glib::timeout_add_local(
                        std::time::Duration::from_millis(80),
                        move || {
                            while let Ok(msg) = ui_rx.try_recv() {
                                match msg {
                                    TrayUiMsg::SetMicMuted(m) => mic_mute_item.set_checked(m),
                                    TrayUiMsg::SetAutostart(a) => autostart_item.set_checked(a),
                                    TrayUiMsg::QuitGtk => {
                                        gtk::main_quit();
                                        return gtk::glib::ControlFlow::Break;
                                    }
                                }
                            }
                            gtk::glib::ControlFlow::Continue
                        },
                    );
                    gtk::main();
                })
                .map_err(|e| format!("Error iniciando hilo GTK tray: {e}"))?;

            Ok(Self {
                _hotkey_manager: hotkey_manager,
                ui_tx,
                actions,
            })
        }
    }

    pub fn set_mic_muted(&self, muted: bool) {
        #[cfg(not(target_os = "linux"))]
        self.mic_mute_item.set_checked(muted);
        #[cfg(target_os = "linux")]
        let _ = self.ui_tx.send(TrayUiMsg::SetMicMuted(muted));
    }

    pub fn set_autostart_enabled(&self, enabled: bool) {
        #[cfg(not(target_os = "linux"))]
        self.autostart_item.set_checked(enabled);
        #[cfg(target_os = "linux")]
        let _ = self.ui_tx.send(TrayUiMsg::SetAutostart(enabled));
    }

    pub fn drain_actions(&self) -> Vec<TrayAction> {
        let mut out = Vec::new();
        if let Ok(mut q) = self.actions.lock() {
            while let Some(a) = q.pop_front() {
                out.push(a);
            }
        }
        out
    }
}

#[cfg(target_os = "linux")]
impl Drop for SystemTrayController {
    fn drop(&mut self) {
        let _ = self.ui_tx.send(TrayUiMsg::QuitGtk);
    }
}

fn build_tray_menu(
    mic_muted: bool,
    autostart_enabled: bool,
    presets: &[EqPreset],
) -> (Menu, CheckMenuItem, CheckMenuItem) {
    let menu = Menu::new();
    let show_item = MenuItem::with_id("show_window", "Abrir GallaSeries GG", true, None);
    let mic_mute_item = CheckMenuItem::with_id(
        "toggle_mic_mute",
        "Silenciar micrófono (Ctrl+Shift+M)",
        true,
        mic_muted,
        None,
    );
    let autostart_label = if cfg!(target_os = "windows") {
        "Iniciar con Windows"
    } else {
        "Iniciar con el sistema"
    };
    let autostart_item = CheckMenuItem::with_id(
        "toggle_autostart",
        autostart_label,
        true,
        autostart_enabled,
        None,
    );

    let presets_submenu = Submenu::new("Perfil de Ecualizador", true);
    for p in presets {
        let id = format!("preset:{}", p.name);
        let item = MenuItem::with_id(id, &p.name, true, None);
        let _ = presets_submenu.append(&item);
    }

    let quit_item = MenuItem::with_id("quit_app", "Salir", true, None);

    let _ = menu.append(&show_item);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&mic_mute_item);
    let _ = menu.append(&presets_submenu);
    let _ = menu.append(&autostart_item);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&quit_item);

    (menu, mic_mute_item, autostart_item)
}

fn wake_window(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    ctx.request_repaint();
}
