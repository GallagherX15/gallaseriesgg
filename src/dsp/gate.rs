use std::f32::consts::PI;

/// Devuelve `default` si `v` es NaN o infinito; en caso contrario aplica `clamp(min, max)`.
#[inline]
pub fn sanitize_f32(v: f32, min: f32, max: f32, default: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        default
    }
}

/// Puerta de ruido en tiempo real con coeficientes precalculados (0 llamadas a `exp`/`log10` por muestra).
#[derive(Debug, Clone)]
pub struct NoiseGate {
    sample_rate: f32,
    enabled: bool,
    threshold_db: f32,
    attack_ms: f32,
    release_ms: f32,
    // Coeficientes precalculados en `configure()` para rendimiento RT óptimo
    det_attack_coeff: f32,
    det_release_coeff: f32,
    gain_attack_coeff: f32,
    gain_release_coeff: f32,
    threshold_open_lin: f32,
    threshold_close_lin: f32,
    envelope: f32,
    gain: f32,
    is_open: bool,
}

impl NoiseGate {
    pub fn new(sample_rate: f32) -> Self {
        let mut gate = Self {
            sample_rate: sanitize_f32(sample_rate, 8000.0, 384_000.0, 48_000.0),
            enabled: true,
            threshold_db: -42.0,
            attack_ms: 5.0,
            release_ms: 120.0,
            det_attack_coeff: 0.0,
            det_release_coeff: 0.0,
            gain_attack_coeff: 0.0,
            gain_release_coeff: 0.0,
            threshold_open_lin: 0.0,
            threshold_close_lin: 0.0,
            envelope: 0.0,
            gain: 0.0,
            is_open: false,
        };
        gate.recompute_coeffs();
        gate
    }

    fn recompute_coeffs(&mut self) {
        let sr = self.sample_rate;
        self.det_attack_coeff = (-1.0 / (0.003 * sr)).exp();
        self.det_release_coeff = (-1.0 / (0.040 * sr)).exp();
        self.gain_attack_coeff = (-1.0 / ((self.attack_ms * 0.001) * sr)).exp();
        self.gain_release_coeff = (-1.0 / ((self.release_ms * 0.001) * sr)).exp();
        self.threshold_open_lin = db_to_linear(self.threshold_db);
        // Histéresis de 2.5 dB para evitar chasquidos alrededor del umbral
        self.threshold_close_lin = db_to_linear(self.threshold_db - 2.5);
    }

    #[allow(dead_code)]
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = sanitize_f32(sample_rate, 8000.0, 384_000.0, 48_000.0);
        if (sr - self.sample_rate).abs() > 1.0 {
            self.sample_rate = sr;
            self.recompute_coeffs();
        }
    }

    pub fn configure(&mut self, enabled: bool, threshold_db: f32, attack_ms: f32, release_ms: f32) {
        self.enabled = enabled;
        self.threshold_db = sanitize_f32(threshold_db, -80.0, 0.0, -42.0);
        self.attack_ms = sanitize_f32(attack_ms, 0.5, 200.0, 5.0);
        self.release_ms = sanitize_f32(release_ms, 5.0, 1000.0, 120.0);
        self.recompute_coeffs();
    }

    pub fn is_open(&self) -> bool {
        if !self.enabled {
            true
        } else {
            self.is_open
        }
    }

    #[inline]
    pub fn process_sample(&mut self, input: f32) -> f32 {
        if !input.is_finite() {
            return 0.0;
        }
        if !self.enabled {
            self.gain = 1.0;
            self.is_open = true;
            return input;
        }

        let abs_in = input.abs();
        let det_coeff = if abs_in > self.envelope {
            self.det_attack_coeff
        } else {
            self.det_release_coeff
        };
        self.envelope = det_coeff * self.envelope + (1.0 - det_coeff) * abs_in;

        // Comparación lineal directa sin `log10()` por muestra
        if self.is_open {
            if self.envelope < self.threshold_close_lin {
                self.is_open = false;
            }
        } else if self.envelope >= self.threshold_open_lin {
            self.is_open = true;
        }

        let target_gain = if self.is_open { 1.0 } else { 0.0 };
        let coeff = if target_gain > self.gain {
            self.gain_attack_coeff
        } else {
            self.gain_release_coeff
        };
        self.gain = coeff * self.gain + (1.0 - coeff) * target_gain;

        input * self.gain
    }
}

/// Filtro pasa-altos Butterworth de 2.º orden (80 Hz por defecto) para cortar golpes de mesa,
/// aire acondicionado y explosivos graves antes de RNNoise/Compresor.
#[derive(Debug, Clone)]
pub struct HighPassFilter {
    enabled: bool,
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl HighPassFilter {
    pub fn new(sample_rate: f32, cutoff_hz: f32, enabled: bool) -> Self {
        let mut hpf = Self {
            enabled,
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        };
        hpf.configure_coeffs(sample_rate, cutoff_hz);
        hpf
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if !enabled && self.enabled {
            self.x1 = 0.0;
            self.x2 = 0.0;
            self.y1 = 0.0;
            self.y2 = 0.0;
        }
        self.enabled = enabled;
    }

    pub fn configure_coeffs(&mut self, sample_rate: f32, cutoff_hz: f32) {
        let sr = sanitize_f32(sample_rate, 8000.0, 384_000.0, 48_000.0);
        let fc = sanitize_f32(cutoff_hz, 20.0, sr * 0.25, 80.0);
        let w0 = 2.0 * PI * fc / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let q = std::f32::consts::FRAC_1_SQRT_2; // Butterworth Q = 0.7071
        let alpha = sin_w0 / (2.0 * q);

        let a0 = 1.0 + alpha;
        self.b0 = ((1.0 + cos_w0) * 0.5) / a0;
        self.b1 = -(1.0 + cos_w0) / a0;
        self.b2 = ((1.0 + cos_w0) * 0.5) / a0;
        self.a1 = (-2.0 * cos_w0) / a0;
        self.a2 = (1.0 - alpha) / a0;
    }

    #[inline]
    pub fn process_sample(&mut self, x0: f32) -> f32 {
        if !x0.is_finite() {
            return 0.0;
        }
        if !self.enabled {
            return x0;
        }
        let y0 = self.b0 * x0 + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x0;
        self.y2 = self.y1;
        self.y1 = if y0.is_finite() { y0 } else { 0.0 };
        self.y1
    }
}

/// Compresor vocal de estudio en tiempo real (estilo ClearCast / Broadcast).
/// Nivela susurros y picos altos con ganancia de compensación automática y cero asignaciones.
#[derive(Debug, Clone)]
pub struct VoiceCompressor {
    sample_rate: f32,
    enabled: bool,
    amount: f32,
    threshold_lin: f32,
    slope: f32,
    makeup_lin: f32,
    attack_coeff: f32,
    release_coeff: f32,
    envelope: f32,
    last_gr_db: f32,
}

impl VoiceCompressor {
    pub fn new(sample_rate: f32, enabled: bool, amount: f32) -> Self {
        let sr = sanitize_f32(sample_rate, 8000.0, 384_000.0, 48_000.0);
        let mut c = Self {
            sample_rate: sr,
            enabled,
            amount: 0.45,
            threshold_lin: 0.1,
            slope: 0.5,
            makeup_lin: 1.0,
            attack_coeff: (-1.0 / (0.008 * sr)).exp(),
            release_coeff: (-1.0 / (0.095 * sr)).exp(),
            envelope: 0.0,
            last_gr_db: 0.0,
        };
        c.configure(enabled, amount);
        c
    }

    pub fn configure(&mut self, enabled: bool, amount: f32) {
        self.enabled = enabled;
        self.amount = sanitize_f32(amount, 0.0, 1.0, 0.45);
        // Mapeo intuitivo 0%..100%: umbral -12..-28 dB, ratio 1.5:1..4.5:1, makeup 0..+5.5 dB
        let threshold_db = -12.0 - 16.0 * self.amount;
        let ratio = 1.5 + 3.0 * self.amount;
        let makeup_db = 5.5 * self.amount;
        self.threshold_lin = db_to_linear(threshold_db);
        self.slope = 1.0 - (1.0 / ratio);
        self.makeup_lin = db_to_linear(makeup_db);
        self.attack_coeff = (-1.0 / (0.008 * self.sample_rate)).exp();
        self.release_coeff = (-1.0 / (0.095 * self.sample_rate)).exp();
    }

    pub fn last_gain_reduction_db(&self) -> f32 {
        if self.enabled {
            self.last_gr_db
        } else {
            0.0
        }
    }

    #[inline]
    pub fn process_sample(&mut self, input: f32) -> f32 {
        if !input.is_finite() {
            return 0.0;
        }
        if !self.enabled || self.amount <= 0.005 {
            self.last_gr_db = 0.0;
            return input;
        }

        let abs_in = input.abs();
        let coeff = if abs_in > self.envelope {
            self.attack_coeff
        } else {
            self.release_coeff
        };
        self.envelope = coeff * self.envelope + (1.0 - coeff) * abs_in;

        let gain = if self.envelope > self.threshold_lin && self.envelope > 1e-6 {
            let over = self.envelope / self.threshold_lin;
            // gain = over^(-slope)
            let g = over.powf(-self.slope);
            self.last_gr_db = (20.0 * g.max(1e-4).log10()).clamp(-24.0, 0.0);
            g
        } else {
            self.last_gr_db *= 0.995;
            1.0
        };

        input * gain * self.makeup_lin
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SoftLimiter {
    enabled: bool,
}

impl SoftLimiter {
    pub fn new(enabled: bool) -> Self {
        Self { enabled }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    #[inline]
    pub fn process_sample(&self, x: f32) -> f32 {
        if !x.is_finite() {
            return 0.0;
        }
        if !self.enabled {
            return x.clamp(-1.0, 1.0);
        }
        // Soft-knee por encima de 0.75 para limitar picos cerca de -0.5 dBFS (~0.94)
        let threshold = 0.75;
        let abs = x.abs();
        if abs <= threshold {
            x
        } else {
            let excess = abs - threshold;
            let headroom = 0.22; // 0.75 + 0.22 = 0.97 máx
            let compressed = threshold + headroom * (excess / headroom).tanh();
            x.signum() * compressed
        }
    }
}

#[inline]
pub fn db_to_linear(db: f32) -> f32 {
    if !db.is_finite() {
        return 1.0;
    }
    10.0_f32.powf(db.clamp(-120.0, 40.0) / 20.0)
}

#[inline]
pub fn linear_to_db(lin: f32) -> f32 {
    if !lin.is_finite() || lin <= 1e-6 {
        return -120.0;
    }
    20.0 * lin.log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_gate_closes_on_silence_and_opens_on_voice() {
        let mut gate = NoiseGate::new(48_000.0);
        gate.configure(true, -35.0, 2.0, 50.0);

        // Silencio -> puerta cerrada
        for _ in 0..480 {
            let out = gate.process_sample(0.0001);
            assert!(out.is_finite());
        }
        assert!(!gate.is_open());

        // Voz fuerte (~ -6 dBFS = 0.5) -> puerta abierta
        let mut last = 0.0;
        for _ in 0..2000 {
            last = gate.process_sample(0.5);
        }
        assert!(gate.is_open());
        assert!(last > 0.45);
    }

    #[test]
    fn hpf_attenuates_dc_and_sub_bass() {
        let mut hpf = HighPassFilter::new(48_000.0, 80.0, true);
        let mut out = 0.0;
        // Señal DC constante debe decaer a ~0
        for _ in 0..10_000 {
            out = hpf.process_sample(1.0);
        }
        assert!(out.abs() < 0.01, "Expected DC attenuation, got {out}");
    }

    #[test]
    fn compressor_tames_loud_peaks_and_handles_nan() {
        let mut comp = VoiceCompressor::new(48_000.0, true, 0.8);
        assert_eq!(comp.process_sample(f32::NAN), 0.0);
        for _ in 0..4800 {
            let y = comp.process_sample(0.8);
            assert!(y.is_finite());
        }
        assert!(comp.last_gain_reduction_db() < -1.0);
    }

    #[test]
    fn soft_limiter_never_exceeds_unity() {
        let lim = SoftLimiter::new(true);
        assert_eq!(lim.process_sample(f32::INFINITY), 0.0);
        assert!(lim.process_sample(10.0).abs() <= 0.98);
        assert!(lim.process_sample(-10.0).abs() <= 0.98);
    }
}
