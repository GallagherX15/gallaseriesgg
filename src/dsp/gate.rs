#[derive(Debug, Clone)]
pub struct NoiseGate {
    sample_rate: f32,
    enabled: bool,
    threshold_db: f32,
    attack_ms: f32,
    release_ms: f32,
    envelope: f32,
    gain: f32,
    is_open: bool,
}

impl NoiseGate {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000.0),
            enabled: true,
            threshold_db: -42.0,
            attack_ms: 5.0,
            release_ms: 120.0,
            envelope: 0.0,
            gain: 0.0,
            is_open: false,
        }
    }

    #[allow(dead_code)]
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
    }

    pub fn configure(&mut self, enabled: bool, threshold_db: f32, attack_ms: f32, release_ms: f32) {
        self.enabled = enabled;
        self.threshold_db = threshold_db.clamp(-80.0, 0.0);
        self.attack_ms = attack_ms.clamp(0.5, 200.0);
        self.release_ms = release_ms.clamp(5.0, 1000.0);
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
        if !self.enabled {
            self.gain = 1.0;
            self.is_open = true;
            return input;
        }

        // Detector rápido (~3 ms subida, ~40 ms bajada) para envolvente estable
        let abs_in = input.abs();
        let det_coeff = if abs_in > self.envelope {
            (-1.0 / (0.003 * self.sample_rate)).exp()
        } else {
            (-1.0 / (0.040 * self.sample_rate)).exp()
        };
        self.envelope = det_coeff * self.envelope + (1.0 - det_coeff) * abs_in;

        let env_db = 20.0 * self.envelope.max(1e-7).log10();

        // Histéresis de 2 dB para evitar chasquidos alrededor del umbral
        if self.is_open {
            if env_db < (self.threshold_db - 2.0) {
                self.is_open = false;
            }
        } else if env_db >= self.threshold_db {
            self.is_open = true;
        }

        let target_gain = if self.is_open { 1.0 } else { 0.0 };
        let coeff = if target_gain > self.gain {
            (-1.0 / ((self.attack_ms * 0.001) * self.sample_rate)).exp()
        } else {
            (-1.0 / ((self.release_ms * 0.001) * self.sample_rate)).exp()
        };
        self.gain = coeff * self.gain + (1.0 - coeff) * target_gain;

        input * self.gain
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
    10.0_f32.powf(db / 20.0)
}

#[inline]
pub fn linear_to_db(lin: f32) -> f32 {
    20.0 * lin.max(1e-6).log10()
}
