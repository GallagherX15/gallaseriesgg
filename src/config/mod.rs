pub mod presets;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use directories::BaseDirs;
use serde::{Deserialize, Serialize};

use crate::dsp::gate::sanitize_f32;
use presets::EqPreset;

const MAX_CONFIG_FILE_BYTES: u64 = 2 * 1024 * 1024; // 2 MiB límite anti-OOM

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ThemeId {
    #[default]
    ObsidianStudio,
    SonarCyber,
    NordicConsole,
}

impl ThemeId {
    pub const ALL: [ThemeId; 3] = [
        ThemeId::ObsidianStudio,
        ThemeId::SonarCyber,
        ThemeId::NordicConsole,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ThemeId::ObsidianStudio => "Obsidian Studio",
            ThemeId::SonarCyber => "Sonar Cyber",
            ThemeId::NordicConsole => "Nordic Console",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            ThemeId::ObsidianStudio => "Obsidian",
            ThemeId::SonarCyber => "Cyber",
            ThemeId::NordicConsole => "Nordic",
        }
    }

    pub fn next(self) -> Self {
        match self {
            ThemeId::ObsidianStudio => ThemeId::SonarCyber,
            ThemeId::SonarCyber => ThemeId::NordicConsole,
            ThemeId::NordicConsole => ThemeId::ObsidianStudio,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    pub mic_mute: String,
    pub chatmix_game: String,
    pub chatmix_chat: String,
    pub cycle_eq_preset: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            mic_mute: "Ctrl+Shift+M".to_string(),
            chatmix_game: "Ctrl+Alt+Left".to_string(),
            chatmix_chat: "Ctrl+Alt+Right".to_string(),
            cycle_eq_preset: "Ctrl+Shift+E".to_string(),
        }
    }
}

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

    pub fn short_label(self) -> &'static str {
        match self {
            ChannelId::Master => "Master",
            ChannelId::Game => "Game",
            ChannelId::Chat => "Chat",
            ChannelId::Media => "Media",
            ChannelId::Aux => "Aux",
            ChannelId::Mic => "Mic",
        }
    }

    pub fn accent_rgb(self) -> [u8; 3] {
        match self {
            ChannelId::Master => [255, 107, 61],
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

    pub fn sanitize(&mut self) {
        self.active_preset_name = presets::sanitize_preset_name(&self.active_preset_name);
        self.current.sanitize();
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

impl ChannelState {
    pub fn sanitize(&mut self) {
        self.volume = sanitize_f32(self.volume, 0.0, 1.0, 1.0);
        self.eq.sanitize();
    }
}

/// Parámetros DSP escalares del micrófono (`Copy`, sin asignaciones en heap para uso en hilo RT).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MicDspParams {
    pub rnnoise_enabled: bool,
    pub hpf_enabled: bool,
    pub gate_enabled: bool,
    pub gate_threshold_db: f32,
    pub gate_attack_ms: f32,
    pub gate_release_ms: f32,
    pub compressor_enabled: bool,
    pub compressor_amount: f32,
    pub input_gain_db: f32,
    pub limiter_enabled: bool,
    pub apply_eq_to_mic: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MicConfig {
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub rnnoise_enabled: bool,
    pub hpf_enabled: bool,
    pub gate_enabled: bool,
    pub gate_threshold_db: f32,
    pub gate_attack_ms: f32,
    pub gate_release_ms: f32,
    pub compressor_enabled: bool,
    pub compressor_amount: f32,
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
            hpf_enabled: true,
            gate_enabled: true,
            gate_threshold_db: -42.0,
            gate_attack_ms: 5.0,
            gate_release_ms: 120.0,
            compressor_enabled: true,
            compressor_amount: 0.45,
            input_gain_db: 0.0,
            limiter_enabled: true,
            sidetone_enabled: false,
            apply_eq_to_mic: false,
        }
    }
}

impl MicConfig {
    pub fn to_dsp_params(&self) -> MicDspParams {
        MicDspParams {
            rnnoise_enabled: self.rnnoise_enabled,
            hpf_enabled: self.hpf_enabled,
            gate_enabled: self.gate_enabled,
            gate_threshold_db: sanitize_f32(self.gate_threshold_db, -80.0, -5.0, -42.0),
            gate_attack_ms: sanitize_f32(self.gate_attack_ms, 0.5, 200.0, 5.0),
            gate_release_ms: sanitize_f32(self.gate_release_ms, 5.0, 1000.0, 120.0),
            compressor_enabled: self.compressor_enabled,
            compressor_amount: sanitize_f32(self.compressor_amount, 0.0, 1.0, 0.45),
            input_gain_db: sanitize_f32(self.input_gain_db, -18.0, 24.0, 0.0),
            limiter_enabled: self.limiter_enabled,
            apply_eq_to_mic: self.apply_eq_to_mic,
        }
    }

    pub fn sanitize(&mut self) {
        self.gate_threshold_db = sanitize_f32(self.gate_threshold_db, -80.0, -5.0, -42.0);
        self.gate_attack_ms = sanitize_f32(self.gate_attack_ms, 0.5, 200.0, 5.0);
        self.gate_release_ms = sanitize_f32(self.gate_release_ms, 5.0, 1000.0, 120.0);
        self.compressor_amount = sanitize_f32(self.compressor_amount, 0.0, 1.0, 0.45);
        self.input_gain_db = sanitize_f32(self.input_gain_db, -18.0, 24.0, 0.0);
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
    pub theme: ThemeId,
    pub compact_mode: bool,
    pub channels: BTreeMap<ChannelId, ChannelState>,
    /// -1.0 = 100% Game / 0% Chat, 0.0 = balanceado, +1.0 = 0% Game / 100% Chat
    pub chat_mix: f32,
    /// Mapa de ejecutable en minúsculas (ej. "discord.exe") -> canal asignado
    pub app_assignments: BTreeMap<String, ChannelId>,
    pub eq: EqConfig,
    pub mic: MicConfig,
    pub minimize_to_tray_on_close: bool,
    pub global_mic_mute_hotkey: String,
    pub hotkeys: HotkeyConfig,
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
            theme: ThemeId::ObsidianStudio,
            compact_mode: false,
            channels,
            chat_mix: 0.0,
            app_assignments,
            eq: EqConfig::default(),
            mic: MicConfig::default(),
            minimize_to_tray_on_close: true,
            global_mic_mute_hotkey: "Ctrl+Shift+M".to_string(),
            hotkeys: HotkeyConfig::default(),
        }
    }
}

/// Lee un archivo de texto con límite máximo de bytes para evitar OOM por archivos corruptos.
fn read_bounded_to_string(path: &Path, max_bytes: u64) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() > max_bytes {
        return None;
    }
    fs::read_to_string(path).ok()
}

/// Escritura atómica (archivo temporal en el mismo directorio + rename + permisos 0600 en Unix).
pub fn write_atomic_secure(path: &Path, contents: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("No se pudo crear directorio {}: {e}", parent.display()))?;
    }
    let tmp_name = format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("galla"),
        std::process::id()
    );
    let tmp_path = path.with_file_name(tmp_name);

    fs::write(&tmp_path, contents)
        .map_err(|e| format!("Error escribiendo temporal {}: {e}", tmp_path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600));
    }

    if let Err(e) = fs::rename(&tmp_path, path) {
        // Fallback seguro en Windows si el archivo destino está bloqueado brevemente
        let write_res = fs::write(path, contents);
        let _ = fs::remove_file(&tmp_path);
        return write_res.map_err(|we| {
            format!(
                "Error guardando {} (rename: {e}, fallback: {we})",
                path.display()
            )
        });
    }
    Ok(())
}

fn default_channel_fallback() -> &'static ChannelState {
    static FALLBACK: OnceLock<ChannelState> = OnceLock::new();
    FALLBACK.get_or_init(ChannelState::default)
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

    pub fn sanitize(&mut self) {
        self.chat_mix = sanitize_f32(self.chat_mix, -1.0, 1.0, 0.0);
        for ch in ChannelId::ALL {
            self.channels.entry(ch).or_default().sanitize();
        }
        self.mic.sanitize();
        self.eq.current.sanitize();
        if self.hotkeys.mic_mute.trim().is_empty() && !self.global_mic_mute_hotkey.trim().is_empty()
        {
            self.hotkeys.mic_mute = self.global_mic_mute_hotkey.clone();
        }
        self.global_mic_mute_hotkey = self.hotkeys.mic_mute.clone();
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Some(raw) = read_bounded_to_string(&path, MAX_CONFIG_FILE_BYTES) {
            if let Ok(mut cfg) = serde_json::from_str::<Self>(&raw) {
                cfg.sanitize();
                return cfg;
            }
        }
        let mut cfg = Self::default();
        cfg.sanitize();
        let _ = cfg.save();
        cfg
    }

    pub fn save(&self) -> Result<(), String> {
        let mut clean = self.clone();
        clean.sanitize();
        let json = serde_json::to_string_pretty(&clean)
            .map_err(|e| format!("Error serializando config.json: {e}"))?;
        write_atomic_secure(&Self::config_path(), &json)
    }

    pub fn load_custom_presets() -> Vec<EqPreset> {
        let path = Self::presets_path();
        if let Some(raw) = read_bounded_to_string(&path, MAX_CONFIG_FILE_BYTES) {
            if let Ok(mut list) = serde_json::from_str::<Vec<EqPreset>>(&raw) {
                for p in &mut list {
                    p.builtin = false;
                    p.sanitize();
                }
                return list;
            }
        }
        Vec::new()
    }

    pub fn save_custom_presets(presets: &[EqPreset]) -> Result<(), String> {
        let custom_only: Vec<EqPreset> = presets
            .iter()
            .filter(|p| !p.builtin)
            .cloned()
            .map(|mut p| {
                p.sanitize();
                p
            })
            .collect();
        let json = serde_json::to_string_pretty(&custom_only)
            .map_err(|e| format!("Error serializando presets.json: {e}"))?;
        write_atomic_secure(&Self::presets_path(), &json)
    }

    pub fn channel(&self, ch: ChannelId) -> &ChannelState {
        self.channels
            .get(&ch)
            .unwrap_or_else(|| default_channel_fallback())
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
        &self.channel(target).eq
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
            ChannelId::Game if self.chat_mix > 0.0 => (1.0 - self.chat_mix).clamp(0.0, 1.0),
            ChannelId::Chat if self.chat_mix < 0.0 => (1.0 + self.chat_mix).clamp(0.0, 1.0),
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
        let mut cfg = AppConfig {
            chat_mix: -0.6,
            ..Default::default()
        };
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
        let mut cfg = AppConfig {
            theme: ThemeId::SonarCyber,
            compact_mode: true,
            ..Default::default()
        };
        cfg.channel_mut(ChannelId::Media).output_device =
            Some("Altavoces (Realtek(R) Audio)".to_string());
        let json = serde_json::to_string(&cfg).unwrap();
        let parsed: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.theme, ThemeId::SonarCyber);
        assert!(parsed.compact_mode);
        assert_eq!(
            parsed.app_assignments.get("discord.exe"),
            Some(&ChannelId::Chat)
        );
        assert_eq!(parsed.eq.current.bands.len(), 10);
        assert_eq!(
            parsed.channel(ChannelId::Media).output_device.as_deref(),
            Some("Altavoces (Realtek(R) Audio)")
        );
    }

    #[test]
    fn sanitize_repairs_nan_and_missing_channels() {
        let mut cfg = AppConfig {
            chat_mix: f32::NAN,
            ..Default::default()
        };
        cfg.channels.clear();
        cfg.mic.input_gain_db = f32::INFINITY;
        cfg.sanitize();
        assert_eq!(cfg.chat_mix, 0.0);
        assert_eq!(cfg.channels.len(), ChannelId::ALL.len());
        assert_eq!(cfg.mic.input_gain_db, 0.0);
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

        assert_eq!(
            cfg.channel_eq(ChannelId::Game).active_preset_name,
            "FPS / Pasos"
        );
        assert!((cfg.channel_eq(ChannelId::Game).current.preamp_db - 3.5).abs() < 1e-5);
        assert_eq!(
            cfg.channel_eq(ChannelId::Chat).active_preset_name,
            "Voz clara"
        );
        assert!(cfg.channel_eq(ChannelId::Chat).bypass);
        assert_eq!(cfg.channel_eq(ChannelId::Media).active_preset_name, "Plano");
        assert_eq!(cfg.channel_eq(ChannelId::Mic).active_preset_name, "Plano");
    }

    #[test]
    fn app_assignment_handles_exe_suffix_consistently() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.resolve_app_assignment("discord"), Some(ChannelId::Chat));
        assert_eq!(
            cfg.resolve_app_assignment("discord.exe"),
            Some(ChannelId::Chat)
        );

        cfg.set_app_assignment("discord", Some(ChannelId::Aux));
        assert_eq!(cfg.resolve_app_assignment("discord"), Some(ChannelId::Aux));
        assert_eq!(
            cfg.resolve_app_assignment("discord.exe"),
            Some(ChannelId::Aux)
        );

        cfg.set_app_assignment("discord", None);
        assert_eq!(cfg.resolve_app_assignment("discord"), None);
        assert_eq!(cfg.resolve_app_assignment("discord.exe"), None);
    }
}
