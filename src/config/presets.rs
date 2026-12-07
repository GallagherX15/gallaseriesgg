use serde::{Deserialize, Serialize};

use crate::dsp::gate::sanitize_f32;

use super::ChannelId;

pub const EQ_BAND_FREQUENCIES: [f32; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

const MAX_SHARE_JSON_BYTES: usize = 64 * 1024;
const MAX_PRESET_NAME_CHARS: usize = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FilterKind {
    LowShelf,
    Peaking,
    HighShelf,
}

impl FilterKind {
    pub fn label(self) -> &'static str {
        match self {
            FilterKind::LowShelf => "Low Shelf",
            FilterKind::Peaking => "Peak",
            FilterKind::HighShelf => "High Shelf",
        }
    }

    pub fn short_code(self) -> &'static str {
        match self {
            FilterKind::LowShelf => "LS",
            FilterKind::Peaking => "PK",
            FilterKind::HighShelf => "HS",
        }
    }

    pub fn apo_code(self) -> &'static str {
        match self {
            FilterKind::LowShelf => "LSC",
            FilterKind::Peaking => "PK",
            FilterKind::HighShelf => "HSC",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EqBand {
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q: f32,
    pub kind: FilterKind,
}

impl EqBand {
    pub fn sanitize(&mut self, fallback_freq: f32) {
        self.freq_hz = sanitize_f32(self.freq_hz, 20.0, 20_000.0, fallback_freq);
        self.gain_db = sanitize_f32(self.gain_db, -15.0, 15.0, 0.0);
        self.q = sanitize_f32(self.q, 0.3, 8.0, 1.41);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EqPreset {
    pub name: String,
    pub preamp_db: f32,
    pub bands: [EqBand; 10],
    #[serde(default)]
    pub builtin: bool,
}

pub fn sanitize_preset_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_PRESET_NAME_CHARS)
        .collect();
    if cleaned.is_empty() {
        "Personalizado".to_string()
    } else {
        cleaned
    }
}

impl EqPreset {
    pub fn sanitize(&mut self) {
        self.name = sanitize_preset_name(&self.name);
        self.preamp_db = sanitize_f32(self.preamp_db, -15.0, 15.0, 0.0);
        for (i, band) in self.bands.iter_mut().enumerate() {
            band.sanitize(EQ_BAND_FREQUENCIES[i]);
        }
    }

    pub fn flat() -> Self {
        Self::from_gains("Plano", 0.0, [0.0; 10], true)
    }

    pub fn fps_footsteps() -> Self {
        // Atenúa graves profundos y realza medios-altos (2 kHz - 8 kHz) para pasos y detalles tácticos
        Self::from_gains(
            "FPS / Pasos",
            -1.0,
            [-3.5, -2.5, -1.0, 0.0, 1.0, 2.0, 4.5, 5.5, 4.0, 1.5],
            true,
        )
    }

    pub fn game_valorant_cs2() -> Self {
        // Táctico competitivo (Valorant / CS2): corta retumbe de granadas, enfoca pasos y recargas (1k-6kHz)
        Self::from_gains(
            "Valorant / CS2",
            -1.0,
            [-5.0, -3.5, -1.5, 0.5, 2.0, 3.5, 5.0, 4.5, 2.5, 0.5],
            true,
        )
    }

    pub fn game_warzone_apex() -> Self {
        // Battle Royale (Warzone / Apex): reduce motores/explosiones y resalta pasos sobre césped/metal
        Self::from_gains(
            "Warzone / Apex",
            -1.5,
            [-4.5, -3.0, -0.5, 1.5, 1.0, 2.5, 4.0, 5.0, 3.5, 1.0],
            true,
        )
    }

    pub fn game_tarkov() -> Self {
        // Extraction shooter (Tarkov): máxima sensibilidad a crujidos, arbustos y pasos suaves
        Self::from_gains(
            "Escape from Tarkov",
            -1.0,
            [-6.0, -4.0, -2.0, 0.5, 2.0, 3.0, 4.5, 5.5, 4.5, 2.0],
            true,
        )
    }

    pub fn game_shooter() -> Self {
        Self::from_gains(
            "Shooter Competitivo",
            -1.0,
            [-4.5, -3.0, -1.5, 0.0, 1.5, 3.0, 4.5, 4.0, 2.5, 0.5],
            true,
        )
    }

    pub fn game_moba() -> Self {
        Self::from_gains(
            "MOBA / Estrategia",
            -0.5,
            [-2.0, -1.0, 0.0, 1.0, 2.0, 2.5, 3.0, 2.0, 1.0, 0.5],
            true,
        )
    }

    pub fn game_rpg() -> Self {
        Self::from_gains(
            "Mundo Abierto / RPG",
            -1.5,
            [3.0, 3.5, 1.5, 0.0, -0.5, 0.5, 2.0, 2.5, 3.0, 2.5],
            true,
        )
    }

    pub fn game_racing() -> Self {
        Self::from_gains(
            "Carreras / Simulación",
            -1.5,
            [3.5, 4.0, 2.5, 1.0, -0.5, 0.5, 2.0, 3.0, 1.5, 1.0],
            true,
        )
    }

    pub fn music_bass() -> Self {
        Self::from_gains(
            "Música / Bass",
            -2.0,
            [5.0, 4.5, 2.5, 0.5, -0.5, 0.0, 1.0, 2.0, 3.0, 2.5],
            true,
        )
    }

    pub fn media_pop_edm() -> Self {
        Self::from_gains(
            "Pop / Electrónica",
            -2.0,
            [4.0, 3.5, 1.5, -0.5, -1.0, 0.5, 2.0, 3.0, 3.5, 3.0],
            true,
        )
    }

    pub fn media_rock() -> Self {
        Self::from_gains(
            "Rock / Metal",
            -1.5,
            [2.5, 3.0, 1.0, -1.0, 0.5, 2.5, 3.5, 3.0, 2.0, 1.5],
            true,
        )
    }

    pub fn media_acoustic() -> Self {
        Self::from_gains(
            "Acústico / Vocal",
            -0.5,
            [-1.0, 0.0, 1.0, 1.5, 2.0, 2.5, 3.0, 2.0, 1.5, 1.0],
            true,
        )
    }

    pub fn clear_voice() -> Self {
        Self::from_gains(
            "Voz clara",
            0.0,
            [-6.0, -4.5, -2.0, 0.5, 1.5, 3.0, 4.0, 3.5, 1.5, 0.0],
            true,
        )
    }

    pub fn chat_discord() -> Self {
        Self::from_gains(
            "Discord / Llamada",
            0.0,
            [-7.0, -5.0, -2.5, 0.0, 2.0, 3.5, 3.5, 2.0, -1.0, -2.0],
            true,
        )
    }

    pub fn chat_podcast() -> Self {
        Self::from_gains(
            "Podcast / Entrevista",
            -0.5,
            [-4.0, -1.5, 1.5, 2.0, 1.0, 1.5, 3.0, 2.5, 1.0, 0.0],
            true,
        )
    }

    pub fn chat_deess() -> Self {
        Self::from_gains(
            "Anti-Sibilancia",
            0.0,
            [-4.0, -2.5, 0.0, 1.0, 2.0, 2.5, 1.0, -3.5, -4.0, -2.0],
            true,
        )
    }

    pub fn movies() -> Self {
        Self::from_gains(
            "Películas",
            -1.5,
            [4.0, 3.5, 1.5, 0.0, -0.5, 1.5, 3.0, 2.5, 2.5, 2.0],
            true,
        )
    }

    pub fn aux_lofi() -> Self {
        Self::from_gains(
            "Lo-Fi / Fondo",
            -1.0,
            [2.0, 2.5, 1.5, 0.5, 0.0, -0.5, -1.5, -2.5, -3.5, -4.5],
            true,
        )
    }

    pub fn aux_stream_alerts() -> Self {
        Self::from_gains(
            "Stream / Alertas",
            -0.5,
            [-5.0, -3.5, -1.5, 0.5, 2.0, 3.5, 3.0, 2.0, 0.5, 0.0],
            true,
        )
    }

    pub fn aux_warm() -> Self {
        Self::from_gains(
            "Calidez",
            -1.0,
            [1.5, 2.5, 2.5, 1.5, 0.5, 0.0, -0.5, -1.0, -1.5, -2.0],
            true,
        )
    }

    pub fn mic_broadcast() -> Self {
        Self::from_gains(
            "Voz Broadcast",
            0.0,
            [-8.0, -4.0, 1.5, 2.0, 0.0, 1.5, 3.0, 3.5, 2.0, 1.5],
            true,
        )
    }

    pub fn mic_studio_podcast() -> Self {
        Self::from_gains(
            "Estudio / Podcast",
            -0.5,
            [-7.0, -2.5, 2.0, 2.5, -0.5, 1.0, 2.5, 3.0, 2.0, 1.0],
            true,
        )
    }

    pub fn mic_radio() -> Self {
        Self::from_gains(
            "Voz Cálida / Radio",
            -0.5,
            [-6.0, -2.0, 2.5, 2.5, 1.0, 1.0, 2.5, 1.5, -1.0, -2.0],
            true,
        )
    }

    pub fn mic_antipop() -> Self {
        Self::from_gains(
            "Anti-Pop / Corte Graves",
            0.0,
            [-10.0, -8.0, -4.5, -1.5, 0.5, 1.5, 2.5, 2.0, 1.0, 0.5],
            true,
        )
    }

    pub fn builtin_presets_for_channel(ch: ChannelId) -> Vec<Self> {
        match ch {
            ChannelId::Game => vec![
                Self::flat(),
                Self::fps_footsteps(),
                Self::game_valorant_cs2(),
                Self::game_warzone_apex(),
                Self::game_tarkov(),
                Self::game_shooter(),
                Self::game_moba(),
                Self::game_rpg(),
                Self::game_racing(),
            ],
            ChannelId::Chat => vec![
                Self::flat(),
                Self::clear_voice(),
                Self::chat_discord(),
                Self::chat_podcast(),
                Self::chat_deess(),
            ],
            ChannelId::Media => vec![
                Self::flat(),
                Self::music_bass(),
                Self::movies(),
                Self::media_pop_edm(),
                Self::media_rock(),
                Self::media_acoustic(),
            ],
            ChannelId::Aux => vec![
                Self::flat(),
                Self::music_bass(),
                Self::aux_lofi(),
                Self::aux_stream_alerts(),
                Self::aux_warm(),
            ],
            ChannelId::Mic => vec![
                Self::flat(),
                Self::mic_broadcast(),
                Self::mic_studio_podcast(),
                Self::clear_voice(),
                Self::mic_radio(),
                Self::mic_antipop(),
            ],
            ChannelId::Master => vec![Self::flat()],
        }
    }

    pub fn builtin_presets() -> Vec<Self> {
        vec![
            Self::flat(),
            Self::fps_footsteps(),
            Self::game_valorant_cs2(),
            Self::game_warzone_apex(),
            Self::music_bass(),
            Self::clear_voice(),
            Self::movies(),
        ]
    }

    pub fn from_gains(name: &str, preamp_db: f32, gains: [f32; 10], builtin: bool) -> Self {
        let bands = std::array::from_fn(|i| {
            let kind = match i {
                0 => FilterKind::LowShelf,
                9 => FilterKind::HighShelf,
                _ => FilterKind::Peaking,
            };
            let q = if matches!(kind, FilterKind::Peaking) {
                1.41
            } else {
                0.707
            };
            EqBand {
                freq_hz: EQ_BAND_FREQUENCIES[i],
                gain_db: gains[i],
                q,
                kind,
            }
        });
        Self {
            name: name.to_string(),
            preamp_db,
            bands,
            builtin,
        }
    }

    pub fn to_equalizer_apo_text(&self) -> String {
        let safe_name = sanitize_preset_name(&self.name);
        let preamp = sanitize_f32(self.preamp_db, -15.0, 15.0, 0.0);
        let mut out = String::with_capacity(512);
        out.push_str(&format!("# Perfil exportado por gallaseriesgg: {safe_name}\n"));
        out.push_str(&format!("Preamp: {preamp:.1} dB\n"));
        for (idx, b) in self.bands.iter().enumerate() {
            let fc = sanitize_f32(b.freq_hz, 20.0, 20_000.0, EQ_BAND_FREQUENCIES[idx]);
            let gain = sanitize_f32(b.gain_db, -15.0, 15.0, 0.0);
            let q = sanitize_f32(b.q, 0.3, 8.0, 1.41);
            out.push_str(&format!(
                "Filter {}: ON {} Fc {:.0} Hz Gain {:.1} dB Q {:.2}\n",
                idx + 1,
                b.kind.apo_code(),
                fc,
                gain,
                q
            ));
        }
        out
    }

    pub fn to_share_json(&self) -> Result<String, String> {
        let mut copy = self.clone();
        copy.builtin = false;
        copy.sanitize();
        serde_json::to_string_pretty(&copy)
            .map_err(|e| format!("Error serializando perfil EQ: {e}"))
    }

    pub fn from_share_json(raw: &str) -> Result<Self, String> {
        if raw.len() > MAX_SHARE_JSON_BYTES {
            return Err("El JSON supera el tamaño máximo permitido (64 KB)".to_string());
        }
        let mut parsed: Self =
            serde_json::from_str(raw).map_err(|e| format!("JSON de perfil inválido: {e}"))?;
        parsed.builtin = false;
        parsed.sanitize();
        Ok(parsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_share_json_roundtrip_and_sanitization() {
        let mut p = EqPreset::game_valorant_cs2();
        p.name = "  Mi Perfil\nPro\r\n  ".to_string();
        let json = p.to_share_json().unwrap();
        let loaded = EqPreset::from_share_json(&json).unwrap();
        assert_eq!(loaded.name, "Mi PerfilPro");
        assert!(!loaded.builtin);
        assert_eq!(loaded.bands.len(), 10);
    }

    #[test]
    fn preset_share_json_rejects_oversized_payload() {
        let huge = " ".repeat(MAX_SHARE_JSON_BYTES + 10);
        assert!(EqPreset::from_share_json(&huge).is_err());
    }
}
