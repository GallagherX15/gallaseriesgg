use std::f32::consts::PI;

use biquad::{Biquad, Coefficients, DirectForm1, ToHertz, Type};

use crate::config::presets::{EqPreset, FilterKind};
use crate::dsp::gate::{db_to_linear, sanitize_f32};

const UNITY_COEFFS: Coefficients<f32> = Coefficients {
    a1: 0.0,
    a2: 0.0,
    b0: 1.0,
    b1: 0.0,
    b2: 0.0,
};

#[derive(Clone)]
pub struct EqChain {
    sample_rate: f32,
    bypass: bool,
    preamp_linear: f32,
    preamp_db: f32,
    coeffs: [Coefficients<f32>; 10],
    left: [DirectForm1<f32>; 10],
    right: [DirectForm1<f32>; 10],
}

impl EqChain {
    pub fn new(sample_rate: f32, preset: &EqPreset, bypass: bool) -> Self {
        let sr = sanitize_f32(sample_rate, 8000.0, 384_000.0, 48_000.0);
        let preamp_db = sanitize_f32(preset.preamp_db, -18.0, 18.0, 0.0);
        let coeffs = Self::build_coeffs(sr, preset);
        let left = coeffs.map(DirectForm1::<f32>::new);
        let right = coeffs.map(DirectForm1::<f32>::new);
        Self {
            sample_rate: sr,
            bypass,
            preamp_linear: db_to_linear(preamp_db),
            preamp_db,
            coeffs,
            left,
            right,
        }
    }

    #[allow(dead_code)]
    pub fn set_sample_rate(&mut self, sample_rate: f32, preset: &EqPreset) {
        let sr = sanitize_f32(sample_rate, 8000.0, 384_000.0, 48_000.0);
        if (sr - self.sample_rate).abs() > 1.0 {
            self.sample_rate = sr;
            self.update(preset, self.bypass);
            self.reset();
        }
    }

    pub fn update(&mut self, preset: &EqPreset, bypass: bool) {
        self.bypass = bypass;
        self.preamp_db = sanitize_f32(preset.preamp_db, -18.0, 18.0, 0.0);
        self.preamp_linear = db_to_linear(self.preamp_db);
        self.coeffs = Self::build_coeffs(self.sample_rate, preset);
        for (i, c) in self.coeffs.iter().copied().enumerate() {
            self.left[i].update_coefficients(c);
            self.right[i].update_coefficients(c);
        }
    }

    #[allow(dead_code)]
    pub fn reset(&mut self) {
        for f in &mut self.left {
            f.reset_state();
        }
        for f in &mut self.right {
            f.reset_state();
        }
    }

    #[inline]
    pub fn process_mono(&mut self, sample: f32) -> f32 {
        if !sample.is_finite() {
            return 0.0;
        }
        if self.bypass {
            return sample;
        }
        let mut x = sample * self.preamp_linear;
        for f in &mut self.left {
            x = f.run(x);
        }
        if x.is_finite() {
            x
        } else {
            0.0
        }
    }

    #[inline]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let l = if l.is_finite() { l } else { 0.0 };
        let r = if r.is_finite() { r } else { 0.0 };
        if self.bypass {
            return (l, r);
        }
        let mut xl = l * self.preamp_linear;
        let mut xr = r * self.preamp_linear;
        for i in 0..10 {
            xl = self.left[i].run(xl);
            xr = self.right[i].run(xr);
        }
        (
            if xl.is_finite() { xl } else { 0.0 },
            if xr.is_finite() { xr } else { 0.0 },
        )
    }

    fn build_coeffs(sample_rate: f32, preset: &EqPreset) -> [Coefficients<f32>; 10] {
        std::array::from_fn(|i| {
            let band = &preset.bands[i];
            // Limita f0 por debajo de Nyquist (0.48 * fs) y sanitiza NaN/Inf sin panics
            let f0 = sanitize_f32(band.freq_hz, 10.0, sample_rate * 0.48, 1000.0);
            let q = sanitize_f32(band.q, 0.1, 12.0, 1.0);
            let gain = sanitize_f32(band.gain_db, -18.0, 18.0, 0.0);
            let ftype = match band.kind {
                FilterKind::LowShelf => Type::LowShelf(gain),
                FilterKind::Peaking => Type::PeakingEQ(gain),
                FilterKind::HighShelf => Type::HighShelf(gain),
            };
            Coefficients::<f32>::from_params(ftype, sample_rate.hz(), f0.hz(), q)
                .unwrap_or(UNITY_COEFFS)
        })
    }

    #[inline]
    fn eval_coeffs_db(
        coeffs: &[Coefficients<f32>; 10],
        sample_rate: f32,
        freq_hz: f32,
        preamp_db: f32,
    ) -> f32 {
        let omega = 2.0 * PI * freq_hz.clamp(1.0, sample_rate * 0.499) / sample_rate;
        let cos_w = omega.cos() as f64;
        let sin_w = omega.sin() as f64;
        let cos_2w = (2.0 * omega).cos() as f64;
        let sin_2w = (2.0 * omega).sin() as f64;

        let mut total_mag_sq = 1.0_f64;
        for c in coeffs {
            // H(e^jw) = (b0 + b1*e^-jw + b2*e^-j2w) / (1 + a1*e^-jw + a2*e^-j2w)
            let num_re = c.b0 as f64 + (c.b1 as f64) * cos_w + (c.b2 as f64) * cos_2w;
            let num_im = -((c.b1 as f64) * sin_w + (c.b2 as f64) * sin_2w);
            let den_re = 1.0_f64 + (c.a1 as f64) * cos_w + (c.a2 as f64) * cos_2w;
            let den_im = -((c.a1 as f64) * sin_w + (c.a2 as f64) * sin_2w);

            let num_sq = num_re * num_re + num_im * num_im;
            let den_sq = (den_re * den_re + den_im * den_im).max(1e-18);
            total_mag_sq *= num_sq / den_sq;
        }

        let filter_db = 10.0 * total_mag_sq.max(1e-12).log10() as f32;
        filter_db + preamp_db
    }

    /// Evalúa la curva completa de respuesta en frecuencia construyendo los coeficientes
    /// una sola vez (hasta ~140x más rápido que recalcular por muestra).
    pub fn compute_response_curve(
        preset: &EqPreset,
        sample_rate: f32,
        bypass: bool,
        freqs: &[f32],
    ) -> Vec<f32> {
        if bypass {
            return vec![0.0; freqs.len()];
        }
        let sr = sanitize_f32(sample_rate, 8000.0, 384_000.0, 48_000.0);
        let preamp_db = sanitize_f32(preset.preamp_db, -18.0, 18.0, 0.0);
        let coeffs = Self::build_coeffs(sr, preset);
        freqs
            .iter()
            .map(|&f| Self::eval_coeffs_db(&coeffs, sr, f, preamp_db))
            .collect()
    }

    /// Calcula la magnitud exacta (en dB) de la cascada completa en una frecuencia dada.
    #[allow(dead_code)]
    pub fn response_db_for_preset(
        preset: &EqPreset,
        sample_rate: f32,
        freq_hz: f32,
        bypass: bool,
    ) -> f32 {
        if bypass {
            return 0.0;
        }
        let sr = sanitize_f32(sample_rate, 8000.0, 384_000.0, 48_000.0);
        let preamp_db = sanitize_f32(preset.preamp_db, -18.0, 18.0, 0.0);
        let coeffs = Self::build_coeffs(sr, preset);
        Self::eval_coeffs_db(&coeffs, sr, freq_hz, preamp_db)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_preset_has_zero_db_response() {
        let flat = EqPreset::flat();
        let freqs = [50.0, 250.0, 1000.0, 8000.0];
        let curve = EqChain::compute_response_curve(&flat, 48_000.0, false, &freqs);
        for (f, db) in freqs.iter().zip(curve.iter()) {
            assert!(db.abs() < 0.05, "Expected ~0 dB at {f} Hz, got {db}");
        }
    }

    #[test]
    fn bypass_passes_signal_unchanged() {
        let fps = EqPreset::fps_footsteps();
        let mut eq = EqChain::new(48_000.0, &fps, true);
        let (l, r) = eq.process_stereo(0.42, -0.33);
        assert!((l - 0.42).abs() < 1e-6);
        assert!((r - (-0.33)).abs() < 1e-6);
    }

    #[test]
    fn nan_band_values_never_panic() {
        let mut bad = EqPreset::flat();
        bad.preamp_db = f32::NAN;
        bad.bands[0].freq_hz = f32::NAN;
        bad.bands[0].q = f32::INFINITY;
        bad.bands[0].gain_db = f32::NEG_INFINITY;
        let curve = EqChain::compute_response_curve(&bad, 48_000.0, false, &[100.0, 1000.0]);
        assert!(curve.iter().all(|v| v.is_finite()));
    }
}
