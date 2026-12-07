use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
#[cfg(not(target_os = "linux"))]
use tray_icon::TrayIcon;
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

use crate::config::presets::{sanitize_preset_name, EqPreset};
use crate::config::HotkeyConfig;

#[derive(Debug, Clone)]
pub enum TrayAction {
    ShowWindow,
    ToggleMicMute,
    ChatMixStep(f32),
    CycleEqPreset,
    ToggleAutoStart,
    SelectPreset(String),
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HotkeyAction {
    ToggleMicMute,
    ChatMixGame,
    ChatMixChat,
    CycleEqPreset,
}

pub struct SystemTrayController {
    #[cfg(not(target_os = "linux"))]
    _tray_icon: TrayIcon,
    hotkey_manager: Option<GlobalHotKeyManager>,
    registered_hotkeys: Vec<HotKey>,
    hotkey_map: Arc<Mutex<HashMap<u32, HotkeyAction>>>,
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

/// Parsea una combinación legible como `"Ctrl+Shift+M"` o `"Ctrl+Alt+Left"` a `HotKey`.
pub fn parse_hotkey_str(spec: &str) -> Result<HotKey, String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("Atajo vacío".to_string());
    }
    let mut mods = Modifiers::empty();
    let mut key_code: Option<Code> = None;

    for raw_tok in trimmed.split('+') {
        let tok = raw_tok.trim().to_ascii_lowercase();
        match tok.as_str() {
            "ctrl" | "control" => mods |= Modifiers::CONTROL,
            "shift" => mods |= Modifiers::SHIFT,
            "alt" => mods |= Modifiers::ALT,
            "super" | "win" | "meta" => mods |= Modifiers::SUPER,
            other => {
                let parsed = match other {
                    "a" => Code::KeyA,
                    "b" => Code::KeyB,
                    "c" => Code::KeyC,
                    "d" => Code::KeyD,
                    "e" => Code::KeyE,
                    "f" => Code::KeyF,
                    "g" => Code::KeyG,
                    "h" => Code::KeyH,
                    "i" => Code::KeyI,
                    "j" => Code::KeyJ,
                    "k" => Code::KeyK,
                    "l" => Code::KeyL,
                    "m" => Code::KeyM,
                    "n" => Code::KeyN,
                    "o" => Code::KeyO,
                    "p" => Code::KeyP,
                    "q" => Code::KeyQ,
                    "r" => Code::KeyR,
                    "s" => Code::KeyS,
                    "t" => Code::KeyT,
                    "u" => Code::KeyU,
                    "v" => Code::KeyV,
                    "w" => Code::KeyW,
                    "x" => Code::KeyX,
                    "y" => Code::KeyY,
                    "z" => Code::KeyZ,
                    "0" => Code::Digit0,
                    "1" => Code::Digit1,
                    "2" => Code::Digit2,
                    "3" => Code::Digit3,
                    "4" => Code::Digit4,
                    "5" => Code::Digit5,
                    "6" => Code::Digit6,
                    "7" => Code::Digit7,
                    "8" => Code::Digit8,
                    "9" => Code::Digit9,
                    "f1" => Code::F1,
                    "f2" => Code::F2,
                    "f3" => Code::F3,
                    "f4" => Code::F4,
                    "f5" => Code::F5,
                    "f6" => Code::F6,
                    "f7" => Code::F7,
                    "f8" => Code::F8,
                    "f9" => Code::F9,
                    "f10" => Code::F10,
                    "f11" => Code::F11,
                    "f12" => Code::F12,
                    "left" | "arrowleft" => Code::ArrowLeft,
                    "right" | "arrowright" => Code::ArrowRight,
                    "up" | "arrowup" => Code::ArrowUp,
                    "down" | "arrowdown" => Code::ArrowDown,
                    "space" => Code::Space,
                    "pause" => Code::Pause,
                    "home" => Code::Home,
                    "end" => Code::End,
                    "pageup" => Code::PageUp,
                    "pagedown" => Code::PageDown,
                    _ => return Err(format!("Tecla desconocida: '{raw_tok}'")),
                };
                key_code = Some(parsed);
            }
        }
    }

    let code = key_code.ok_or_else(|| format!("Falta tecla principal en '{spec}'"))?;
    let mods_opt = if mods.is_empty() { None } else { Some(mods) };
    Ok(HotKey::new(mods_opt, code))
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
                let (mut r, mut g, mut b) = if dist > 13.6 {
                    (255_u8, 107_u8, 61_u8) // anillo naranja Studio
                } else {
                    (13_u8, 17_u8, 25_u8)
                };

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
                        b = 248;
                    } else {
                        r = 255;
                        g = 107;
                        b = 61;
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

/// Escribe `icon.ico` en el directorio de configuración si no existe.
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
    let mut ico = Vec::with_capacity(6 + 16 + 40 + (w * h * 4) as usize + (w * h / 8) as usize);
    ico.extend_from_slice(&0_u16.to_le_bytes());
    ico.extend_from_slice(&1_u16.to_le_bytes());
    ico.extend_from_slice(&1_u16.to_le_bytes());
    ico.push(w as u8);
    ico.push(h as u8);
    ico.push(0);
    ico.push(0);
    ico.extend_from_slice(&1_u16.to_le_bytes());
    ico.extend_from_slice(&32_u16.to_le_bytes());
    let bmp_size = 40 + w * h * 4 + (w * h / 8);
    ico.extend_from_slice(&bmp_size.to_le_bytes());
    ico.extend_from_slice(&22_u32.to_le_bytes());
    ico.extend_from_slice(&40_u32.to_le_bytes());
    ico.extend_from_slice(&(w as i32).to_le_bytes());
    ico.extend_from_slice(&((h * 2) as i32).to_le_bytes());
    ico.extend_from_slice(&1_u16.to_le_bytes());
    ico.extend_from_slice(&32_u16.to_le_bytes());
    ico.extend_from_slice(&0_u32.to_le_bytes());
    ico.extend_from_slice(&(w * h * 4).to_le_bytes());
    ico.extend_from_slice(&0_i32.to_le_bytes());
    ico.extend_from_slice(&0_i32.to_le_bytes());
    ico.extend_from_slice(&0_u32.to_le_bytes());
    ico.extend_from_slice(&0_u32.to_le_bytes());
    for y in (0..h).rev() {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            ico.push(rgba[idx + 2]);
            ico.push(rgba[idx + 1]);
            ico.push(rgba[idx]);
            ico.push(rgba[idx + 3]);
        }
    }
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
        hotkeys: &HotkeyConfig,
    ) -> Result<Self, String> {
        let actions: Arc<Mutex<VecDeque<TrayAction>>> = Arc::new(Mutex::new(VecDeque::new()));
        let hotkey_map: Arc<Mutex<HashMap<u32, HotkeyAction>>> =
            Arc::new(Mutex::new(HashMap::new()));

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
                } else {
                    id.strip_prefix("preset:")
                        .map(|name| TrayAction::SelectPreset(name.to_string()))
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

        // Handler unificado de atajos globales dinámicos
        if hotkey_manager.is_some() {
            let q = Arc::clone(&actions);
            let hmap = Arc::clone(&hotkey_map);
            let ctx = egui_ctx;
            GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
                if ev.state != HotKeyState::Pressed {
                    return;
                }
                let action_opt = hmap.lock().ok().and_then(|m| m.get(&ev.id).copied());
                if let Some(hact) = action_opt {
                    let tray_act = match hact {
                        HotkeyAction::ToggleMicMute => TrayAction::ToggleMicMute,
                        HotkeyAction::ChatMixGame => TrayAction::ChatMixStep(-0.10),
                        HotkeyAction::ChatMixChat => TrayAction::ChatMixStep(0.10),
                        HotkeyAction::CycleEqPreset => TrayAction::CycleEqPreset,
                    };
                    if let Ok(mut buf) = q.lock() {
                        buf.push_back(tray_act);
                    }
                    ctx.request_repaint();
                }
            }));
        }

        #[cfg(not(target_os = "linux"))]
        let mut controller = {
            let (menu, mic_mute_item, autostart_item) =
                build_tray_menu(mic_muted, autostart_enabled, presets, &hotkeys.mic_mute);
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

            Self {
                _tray_icon: tray_icon,
                hotkey_manager,
                registered_hotkeys: Vec::new(),
                hotkey_map,
                mic_mute_item,
                autostart_item,
                actions,
            }
        };

        #[cfg(target_os = "linux")]
        let mut controller = {
            let (ui_tx, ui_rx) = std::sync::mpsc::channel::<TrayUiMsg>();
            let presets_owned = presets.to_vec();
            let mic_hk_label = hotkeys.mic_mute.clone();
            std::thread::Builder::new()
                .name("galla-gtk-tray".to_string())
                .spawn(move || {
                    if gtk::init().is_err() {
                        return;
                    }
                    let (menu, mic_mute_item, autostart_item) =
                        build_tray_menu(mic_muted, autostart_enabled, &presets_owned, &mic_hk_label);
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

            Self {
                hotkey_manager,
                registered_hotkeys: Vec::new(),
                hotkey_map,
                ui_tx,
                actions,
            }
        };

        let _ = controller.reload_hotkeys(hotkeys);
        Ok(controller)
    }

    pub fn hotkeys_available(&self) -> bool {
        self.hotkey_manager.is_some()
    }

    /// Re-registra todos los atajos globales configurados por el usuario en tiempo real.
    pub fn reload_hotkeys(&mut self, cfg: &HotkeyConfig) -> Result<usize, String> {
        let Some(ref mgr) = self.hotkey_manager else {
            return Err(
                "Atajos globales X11/Win32 no disponibles en sesión Wayland pura".to_string(),
            );
        };

        for old in self.registered_hotkeys.drain(..) {
            let _ = mgr.unregister(old);
        }

        let mut new_map = HashMap::new();
        let mut errors = Vec::new();
        let pairs = [
            (&cfg.mic_mute, HotkeyAction::ToggleMicMute, "Mute Mic"),
            (&cfg.chatmix_game, HotkeyAction::ChatMixGame, "ChatMix Game"),
            (&cfg.chatmix_chat, HotkeyAction::ChatMixChat, "ChatMix Chat"),
            (
                &cfg.cycle_eq_preset,
                HotkeyAction::CycleEqPreset,
                "Cambiar EQ",
            ),
        ];

        for (spec, action, label) in pairs {
            if spec.trim().is_empty() {
                continue;
            }
            match parse_hotkey_str(spec) {
                Ok(hk) => match mgr.register(hk) {
                    Ok(()) => {
                        new_map.insert(hk.id(), action);
                        self.registered_hotkeys.push(hk);
                    }
                    Err(e) => errors.push(format!("{label} ({spec}): {e}")),
                },
                Err(e) => errors.push(format!("{label}: {e}")),
            }
        }

        let count = new_map.len();
        if let Ok(mut guard) = self.hotkey_map.lock() {
            *guard = new_map;
        }

        if errors.is_empty() {
            Ok(count)
        } else {
            Err(errors.join(" | "))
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
    mic_hotkey_label: &str,
) -> (Menu, CheckMenuItem, CheckMenuItem) {
    let menu = Menu::new();
    let show_item = MenuItem::with_id("show_window", "Abrir GallaSeries GG", true, None);
    let hk_suffix = if mic_hotkey_label.trim().is_empty() {
        String::new()
    } else {
        format!(" ({})", mic_hotkey_label.trim())
    };
    let mic_mute_item = CheckMenuItem::with_id(
        "toggle_mic_mute",
        format!("Silenciar micrófono{hk_suffix}"),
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
        let safe_name = sanitize_preset_name(&p.name);
        let id = format!("preset:{safe_name}");
        let item = MenuItem::with_id(id, &safe_name, true, None);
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
    crate::ui::app::restore_hyprland_window_if_needed();
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_parser_accepts_valid_combos_and_rejects_invalid() {
        assert!(parse_hotkey_str("Ctrl+Shift+M").is_ok());
        assert!(parse_hotkey_str("Ctrl+Alt+Left").is_ok());
        assert!(parse_hotkey_str("F9").is_ok());
        assert!(parse_hotkey_str("").is_err());
        assert!(parse_hotkey_str("Ctrl+UnknownKey").is_err());
    }
}
