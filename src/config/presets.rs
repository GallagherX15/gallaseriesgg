use serde::{Deserialize, Serialize};

use super::ChannelId;

pub const EQ_BAND_FREQUENCIES: [f32; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

    pub fn apo_code(self) -> &'static str {
        match self {
            FilterKind::LowShelf => "LSC",
            FilterKind::Peaking => "PK",
            FilterKind::HighShelf => "HSC",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EqBand {
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q: f32,
    pub kind: FilterKind,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EqPreset {
    pub name: String,
    pub preamp_db: f32,
    pub bands: [EqBand; 10],
    #[serde(default)]
    pub builtin: bool,
}

impl EqPreset {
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

    pub fn game_shooter() -> Self {
        // Shooter competitivo: recorta subgraves de explosiones, realza claridad direccional (1k-4kHz)
        Self::from_gains(
            "Shooter Competitivo",
            -1.0,
            [-4.5, -3.0, -1.5, 0.0, 1.5, 3.0, 4.5, 4.0, 2.5, 0.5],
            true,
        )
    }

    pub fn game_moba() -> Self {
        // MOBA / Estrategia: claridad de habilidades, pings y voces en medios sin exceso de graves
        Self::from_gains(
            "MOBA / Estrategia",
            -0.5,
            [-2.0, -1.0, 0.0, 1.0, 2.0, 2.5, 3.0, 2.0, 1.0, 0.5],
            true,
        )
    }

    pub fn game_rpg() -> Self {
        // Mundo abierto / RPG: graves cinematográficos + detalle ambiental
        Self::from_gains(
            "Mundo Abierto / RPG",
            -1.5,
            [3.0, 3.5, 1.5, 0.0, -0.5, 0.5, 2.0, 2.5, 3.0, 2.5],
            true,
        )
    }

    pub fn game_racing() -> Self {
        // Carreras / Simulación: rugido de motor (62-250 Hz) + detalle de neumáticos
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
        let mut out = String::new();
        out.push_str(&format!("# Perfil exportado por gallaseriesgg: {}\n", self.name));
        out.push_str(&format!("Preamp: {:.1} dB\n", self.preamp_db));
        for (idx, b) in self.bands.iter().enumerate() {
            out.push_str(&format!(
                "Filter {}: ON {} Fc {:.0} Hz Gain {:.1} dB Q {:.2}\n",
                idx + 1,
                b.kind.apo_code(),
                b.freq_hz,
                b.gain_db,
                b.q
            ));
        }
        out
    }
}
