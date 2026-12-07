pub mod presets;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use directories::BaseDirs;
use serde::{Deserialize, Serialize};

use presets::EqPreset;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ChannelId {
    Master,
    Game,
    Chat,
    Media,
    Aux,
    Mic,
}

impl ChannelId {
    pub const ALL: [ChannelId; 6] = [
        ChannelId::Master,
        ChannelId::Game,
        ChannelId::Chat,
        ChannelId::Media,
        ChannelId::Aux,
        ChannelId::Mic,
    ];

    pub const APP_ROUTABLE: [ChannelId; 4] = [
        ChannelId::Game,
        ChannelId::Chat,
        ChannelId::Media,
        ChannelId::Aux,
    ];

    /// Pistas con ecualizador paramétrico independiente (Master controla solo el volumen global).
    pub const EQ_CHANNELS: [ChannelId; 5] = [
        ChannelId::Game,
        ChannelId::Chat,
        ChannelId::Media,
        ChannelId::Aux,
        ChannelId::Mic,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ChannelId::Master => "Master",
            ChannelId::Game => "Game",
            ChannelId::Chat => "Chat",
            ChannelId::Media => "Media",
            ChannelId::Aux => "Aux",
            ChannelId::Mic => "Micrófono",
        }
    }

    pub fn accent_rgb(self) -> [u8; 3] {
        match self {
            ChannelId::Master => [255, 110, 64],
            ChannelId::Game => [56, 189, 248],
            ChannelId::Chat => [52, 211, 153],
            ChannelId::Media => [168, 85, 247],
            ChannelId::Aux => [250, 204, 21],
            ChannelId::Mic => [244, 114, 182],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ChannelEqConfig {
    pub active_preset_name: String,
    pub current: EqPreset,
    pub bypass: bool,
}

impl Default for ChannelEqConfig {
    fn default() -> Self {
        Self {
            active_preset_name: "Plano".to_string(),
            current: EqPreset::flat(),
            bypass: false,
        }
    }
}

impl ChannelEqConfig {
    pub fn is_active(&self) -> bool {
        !self.bypass && self.active_preset_name != "Plano"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ChannelState {
    pub volume: f32,
    pub muted: bool,
    /// Dispositivo de salida elegido para este canal (None = Predeterminado del sistema).
    pub output_device: Option<String>,
    /// Ecualizador paramétrico independiente para esta pista (no usado en Master).
    pub eq: ChannelEqConfig,
}

impl Default for ChannelState {
    fn default() -> Self {
        Self {
            volume: 1.0,
            muted: false,
            output_device: None,
            eq: ChannelEqConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MicConfig {
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub rnnoise_enabled: bool,
    pub gate_enabled: bool,
    pub gate_threshold_db: f32,
    pub gate_attack_ms: f32,
    pub gate_release_ms: f32,
    pub input_gain_db: f32,
    pub limiter_enabled: bool,
    pub sidetone_enabled: bool,
    pub apply_eq_to_mic: bool,
}

impl Default for MicConfig {
    fn default() -> Self {
        Self {
            input_device: None,
            output_device: None,
            rnnoise_enabled: true,
            gate_enabled: true,
            gate_threshold_db: -42.0,
            gate_attack_ms: 5.0,
            gate_release_ms: 120.0,
            input_gain_db: 0.0,
            limiter_enabled: true,
            sidetone_enabled: false,
            apply_eq_to_mic: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EqConfig {
    pub selected_channel: ChannelId,
    pub active_preset_name: String,
    pub current: EqPreset,
    pub bypass: bool,
    pub test_tone_enabled: bool,
    pub test_output_device: Option<String>,
    pub loopback_input_device: Option<String>,
    pub loopback_routing_enabled: bool,
}

impl Default for EqConfig {
    fn default() -> Self {
        Self {
            selected_channel: ChannelId::Game,
            active_preset_name: "Plano".to_string(),
            current: EqPreset::flat(),
            bypass: false,
            test_tone_enabled: false,
            test_output_device: None,
            loopback_input_device: None,
            loopback_routing_enabled: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub channels: BTreeMap<ChannelId, ChannelState>,
    /// -1.0 = 100% Game / 0% Chat, 0.0 = balanceado, +1.0 = 0% Game / 100% Chat
    pub chat_mix: f32,
    /// Mapa de ejecutable en minúsculas (ej. "discord.exe") -> canal asignado
    pub app_assignments: BTreeMap<String, ChannelId>,
    pub eq: EqConfig,
    pub mic: MicConfig,
    pub minimize_to_tray_on_close: bool,
    pub global_mic_mute_hotkey: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut channels = BTreeMap::new();
        for ch in ChannelId::ALL {
            channels.insert(ch, ChannelState::default());
        }

        let mut app_assignments = BTreeMap::new();
        app_assignments.insert("discord.exe".to_string(), ChannelId::Chat);
        app_assignments.insert("teamspeak3.exe".to_string(), ChannelId::Chat);
        app_assignments.insert("ts3client_win64.exe".to_string(), ChannelId::Chat);
        app_assignments.insert("spotify.exe".to_string(), ChannelId::Media);
        app_assignments.insert("brave.exe".to_string(), ChannelId::Media);
        app_assignments.insert("chrome.exe".to_string(), ChannelId::Media);
        app_assignments.insert("firefox.exe".to_string(), ChannelId::Media);
        app_assignments.insert("vlc.exe".to_string(), ChannelId::Media);

        Self {
            channels,
            chat_mix: 0.0,
            app_assignments,
            eq: EqConfig::default(),
            mic: MicConfig::default(),
            minimize_to_tray_on_close: true,
            global_mic_mute_hotkey: "Ctrl+Shift+M".to_string(),
        }
    }
}

impl AppConfig {
    pub fn config_dir() -> PathBuf {
        if let Some(base) = BaseDirs::new() {
            base.config_dir().join("gallaseriesgg")
        } else {
            PathBuf::from("config")
        }
    }

    pub fn config_path() -> PathBuf {
        Self::config_dir().join("config.json")
    }

    pub fn presets_path() -> PathBuf {
        Self::config_dir().join("presets.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(mut cfg) = serde_json::from_str::<Self>(&raw) {
                for ch in ChannelId::ALL {
                    cfg.channels.entry(ch).or_default();
                }
                return cfg;
            }
        }
        let cfg = Self::default();
        let _ = cfg.save();
        cfg
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = Self::config_dir();
        fs::create_dir_all(&dir).map_err(|e| format!("No se pudo crear directorio config: {e}"))?;
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Error serializando config.json: {e}"))?;
        fs::write(Self::config_path(), json)
            .map_err(|e| format!("Error escribiendo config.json: {e}"))
    }

    pub fn load_custom_presets() -> Vec<EqPreset> {
        let path = Self::presets_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(mut list) = serde_json::from_str::<Vec<EqPreset>>(&raw) {
                for p in &mut list {
                    p.builtin = false;
                }
                return list;
            }
        }
        Vec::new()
    }

    pub fn save_custom_presets(presets: &[EqPreset]) -> Result<(), String> {
        let dir = Self::config_dir();
        fs::create_dir_all(&dir).map_err(|e| format!("No se pudo crear directorio presets: {e}"))?;
        let custom_only: Vec<&EqPreset> = presets.iter().filter(|p| !p.builtin).collect();
        let json = serde_json::to_string_pretty(&custom_only)
            .map_err(|e| format!("Error serializando presets.json: {e}"))?;
        fs::write(Self::presets_path(), json)
            .map_err(|e| format!("Error escribiendo presets.json: {e}"))
    }

    pub fn channel(&self, ch: ChannelId) -> &ChannelState {
        &self.channels[&ch]
    }

    pub fn channel_mut(&mut self, ch: ChannelId) -> &mut ChannelState {
        self.channels.entry(ch).or_default()
    }

    /// Devuelve la pista actualmente seleccionada en la pestaña de EQ (nunca Master).
    pub fn active_eq_channel(&self) -> ChannelId {
        if self.eq.selected_channel == ChannelId::Master {
            ChannelId::Game
        } else {
            self.eq.selected_channel
        }
    }

    /// Devuelve la configuración EQ de la pista indicada (si se pasa Master, usa Game).
    pub fn channel_eq(&self, ch: ChannelId) -> &ChannelEqConfig {
        let target = if ch == ChannelId::Master {
            ChannelId::Game
        } else {
            ch
        };
        &self.channels[&target].eq
    }

    /// Busca la pista asignada para `exe_name`, tolerando variantes con y sin `.exe`.
    pub fn resolve_app_assignment_in_map(
        map: &BTreeMap<String, ChannelId>,
        exe_name: &str,
    ) -> Option<ChannelId> {
        let lower = exe_name.to_lowercase();
        if let Some(&ch) = map.get(&lower) {
            return Some(ch);
        }
        if let Some(stem) = lower.strip_suffix(".exe") {
            if let Some(&ch) = map.get(stem) {
                return Some(ch);
            }
        } else if let Some(&ch) = map.get(&format!("{lower}.exe")) {
            return Some(ch);
        }
        None
    }

    pub fn resolve_app_assignment(&self, exe_name: &str) -> Option<ChannelId> {
        Self::resolve_app_assignment_in_map(&self.app_assignments, exe_name)
    }

    pub fn set_app_assignment(&mut self, exe_name: &str, ch: Option<ChannelId>) {
        let lower = exe_name.to_lowercase();
        let stem = lower.strip_suffix(".exe").unwrap_or(&lower).to_string();
        let with_exe = format!("{stem}.exe");
        self.app_assignments.remove(&lower);
        self.app_assignments.remove(&stem);
        self.app_assignments.remove(&with_exe);
        if let Some(target) = ch {
            self.app_assignments.insert(lower, target);
        }
    }

    /// Devuelve la configuración EQ mutable de la pista indicada (si se pasa Master, usa Game).
    pub fn channel_eq_mut(&mut self, ch: ChannelId) -> &mut ChannelEqConfig {
        let target = if ch == ChannelId::Master {
            ChannelId::Game
        } else {
            ch
        };
        &mut self.channels.entry(target).or_default().eq
    }

    /// Devuelve ganancia efectiva [0.0..1.0] y estado mute para un canal asignado a una app,
    /// incluyendo la curva de balance ChatMix entre Game y Chat.
    #[allow(dead_code)]
    pub fn effective_app_gain_and_mute(&self, ch: ChannelId) -> (f32, bool) {
        let master = self.channel(ChannelId::Master);
        let state = self.channel(ch);
        let chatmix_factor = match ch {
            ChannelId::Game => {
                if self.chat_mix > 0.0 {
                    (1.0 - self.chat_mix).clamp(0.0, 1.0)
                } else {
                    1.0
                }
            }
            ChannelId::Chat => {
                if self.chat_mix < 0.0 {
                    (1.0 + self.chat_mix).clamp(0.0, 1.0)
                } else {
                    1.0
                }
            }
            _ => 1.0,
        };
        let gain = (state.volume * chatmix_factor).clamp(0.0, 1.0);
        let muted = state.muted || master.muted;
        (gain, muted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chatmix_balances_game_and_chat() {
        let mut cfg = AppConfig::default();
        cfg.chat_mix = -0.6;
        let (game_vol, _) = cfg.effective_app_gain_and_mute(ChannelId::Game);
        let (chat_vol, _) = cfg.effective_app_gain_and_mute(ChannelId::Chat);
        assert!((game_vol - 1.0).abs() < 1e-5);
        assert!((chat_vol - 0.4).abs() < 1e-5);

        cfg.chat_mix = 0.75;
        let (game_vol2, _) = cfg.effective_app_gain_and_mute(ChannelId::Game);
        let (chat_vol2, _) = cfg.effective_app_gain_and_mute(ChannelId::Chat);
        assert!((game_vol2 - 0.25).abs() < 1e-5);
        assert!((chat_vol2 - 1.0).abs() < 1e-5);
    }

    #[test]
    fn config_roundtrip_json() {
        let mut cfg = AppConfig::default();
        cfg.channel_mut(ChannelId::Media).output_device =
            Some("Altavoces (Realtek(R) Audio)".to_string());
        let json = serde_json::to_string(&cfg).unwrap();
        let parsed: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.app_assignments.get("discord.exe"), Some(&ChannelId::Chat));
        assert_eq!(parsed.eq.current.bands.len(), 10);
        assert_eq!(
            parsed.channel(ChannelId::Media).output_device.as_deref(),
            Some("Altavoces (Realtek(R) Audio)")
        );
    }

    #[test]
    fn legacy_channel_state_without_output_device_loads() {
        let legacy = r#"{"volume": 0.65, "muted": true}"#;
        let parsed: ChannelState = serde_json::from_str(legacy).unwrap();
        assert!((parsed.volume - 0.65).abs() < 1e-5);
        assert!(parsed.muted);
        assert!(parsed.output_device.is_none());
        assert_eq!(parsed.eq.active_preset_name, "Plano");
    }

    #[test]
    fn per_channel_eq_is_independent() {
        let mut cfg = AppConfig::default();
        cfg.channel_eq_mut(ChannelId::Game).active_preset_name = "FPS / Pasos".to_string();
        cfg.channel_eq_mut(ChannelId::Game).current.preamp_db = 3.5;
        cfg.channel_eq_mut(ChannelId::Chat).active_preset_name = "Voz clara".to_string();
        cfg.channel_eq_mut(ChannelId::Chat).bypass = true;

        assert_eq!(cfg.channel_eq(ChannelId::Game).active_preset_name, "FPS / Pasos");
        assert!((cfg.channel_eq(ChannelId::Game).current.preamp_db - 3.5).abs() < 1e-5);
        assert_eq!(cfg.channel_eq(ChannelId::Chat).active_preset_name, "Voz clara");
        assert!(cfg.channel_eq(ChannelId::Chat).bypass);
        assert_eq!(cfg.channel_eq(ChannelId::Media).active_preset_name, "Plano");
        assert_eq!(cfg.channel_eq(ChannelId::Mic).active_preset_name, "Plano");
    }

    #[test]
    fn app_assignment_handles_exe_suffix_consistently() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.resolve_app_assignment("discord"), Some(ChannelId::Chat));
        assert_eq!(cfg.resolve_app_assignment("discord.exe"), Some(ChannelId::Chat));

        cfg.set_app_assignment("discord", Some(ChannelId::Aux));
        assert_eq!(cfg.resolve_app_assignment("discord"), Some(ChannelId::Aux));
        assert_eq!(cfg.resolve_app_assignment("discord.exe"), Some(ChannelId::Aux));

        cfg.set_app_assignment("discord", None);
        assert_eq!(cfg.resolve_app_assignment("discord"), None);
        assert_eq!(cfg.resolve_app_assignment("discord.exe"), None);
    }
}
