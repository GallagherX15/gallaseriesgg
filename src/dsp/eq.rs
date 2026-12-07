use std::f32::consts::PI;

use biquad::{Biquad, Coefficients, DirectForm1, ToHertz, Type};

use crate::config::presets::{EqPreset, FilterKind};
use crate::dsp::gate::db_to_linear;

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
        let sr = sample_rate.max(8000.0);
        let coeffs = Self::build_coeffs(sr, preset);
        let left = coeffs.map(DirectForm1::<f32>::new);
        let right = coeffs.map(DirectForm1::<f32>::new);
        Self {
            sample_rate: sr,
            bypass,
            preamp_linear: db_to_linear(preset.preamp_db),
            preamp_db: preset.preamp_db,
            coeffs,
            left,
            right,
        }
    }

    #[allow(dead_code)]
    pub fn set_sample_rate(&mut self, sample_rate: f32, preset: &EqPreset) {
        let sr = sample_rate.max(8000.0);
        if (sr - self.sample_rate).abs() > 1.0 {
            self.sample_rate = sr;
            self.update(preset, self.bypass);
            self.reset();
        }
    }

    pub fn update(&mut self, preset: &EqPreset, bypass: bool) {
        self.bypass = bypass;
        self.preamp_db = preset.preamp_db;
        self.preamp_linear = db_to_linear(preset.preamp_db);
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
        if self.bypass {
            return sample;
        }
        let mut x = sample * self.preamp_linear;
        for f in &mut self.left {
            x = f.run(x);
        }
        x
    }

    #[inline]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        if self.bypass {
            return (l, r);
        }
        let mut xl = l * self.preamp_linear;
        let mut xr = r * self.preamp_linear;
        for i in 0..10 {
            xl = self.left[i].run(xl);
            xr = self.right[i].run(xr);
        }
        (xl, xr)
    }

    fn build_coeffs(sample_rate: f32, preset: &EqPreset) -> [Coefficients<f32>; 10] {
        std::array::from_fn(|i| {
            let band = &preset.bands[i];
            // Limita f0 por debajo de Nyquist (0.48 * fs) para evitar errores en frecuencias altas (ej. 16 kHz @ 44.1 kHz)
            let f0 = band.freq_hz.clamp(10.0, sample_rate * 0.48);
            let q = band.q.clamp(0.1, 12.0);
            let ftype = match band.kind {
                FilterKind::LowShelf => Type::LowShelf(band.gain_db),
                FilterKind::Peaking => Type::PeakingEQ(band.gain_db),
                FilterKind::HighShelf => Type::HighShelf(band.gain_db),
            };
            Coefficients::<f32>::from_params(ftype, sample_rate.hz(), f0.hz(), q)
                .unwrap_or_else(|_| {
                    Coefficients::<f32>::from_params(
                        Type::PeakingEQ(0.0),
                        sample_rate.hz(),
                        1000.0_f32.hz(),
                        1.0,
                    )
                    .unwrap()
                })
        })
    }

    /// Calcula la magnitud exacta (en dB) de la cascada completa de 10 filtros biquad + preamp
    /// en una frecuencia dada para graficar la respuesta real del DSP.
    pub fn response_db_for_preset(preset: &EqPreset, sample_rate: f32, freq_hz: f32, bypass: bool) -> f32 {
        if bypass {
            return 0.0;
        }
        let sr = sample_rate.max(8000.0);
        let coeffs = Self::build_coeffs(sr, preset);
        let omega = 2.0 * PI * freq_hz.clamp(1.0, sr * 0.499) / sr;
        let cos_w = omega.cos();
        let sin_w = omega.sin();
        let cos_2w = (2.0 * omega).cos();
        let sin_2w = (2.0 * omega).sin();

        let mut total_mag_sq = 1.0_f64;
        for c in &coeffs {
            // H(e^jw) = (b0 + b1*e^-jw + b2*e^-j2w) / (1 + a1*e^-jw + a2*e^-j2w)
            let num_re = c.b0 as f64 + (c.b1 as f64) * cos_w as f64 + (c.b2 as f64) * cos_2w as f64;
            let num_im = -((c.b1 as f64) * sin_w as f64 + (c.b2 as f64) * sin_2w as f64);
            let den_re = 1.0_f64 + (c.a1 as f64) * cos_w as f64 + (c.a2 as f64) * cos_2w as f64;
            let den_im = -((c.a1 as f64) * sin_w as f64 + (c.a2 as f64) * sin_2w as f64);

            let num_sq = num_re * num_re + num_im * num_im;
            let den_sq = (den_re * den_re + den_im * den_im).max(1e-18);
            total_mag_sq *= num_sq / den_sq;
        }

        let filter_db = 10.0 * total_mag_sq.max(1e-12).log10() as f32;
        filter_db + preset.preamp_db
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_preset_has_zero_db_response() {
        let flat = EqPreset::flat();
        for f in [50.0, 250.0, 1000.0, 8000.0] {
            let db = EqChain::response_db_for_preset(&flat, 48_000.0, f, false);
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
}
