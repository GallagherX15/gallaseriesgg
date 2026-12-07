use std::collections::VecDeque;

use nnnoiseless::{DenoiseState, FRAME_SIZE};

const RNNOISE_RATE: f32 = 48_000.0;
const PCM_SCALE: f32 = 32_767.0;
/// Límite duro (~80 ms) para evitar crecimiento sin cota ni realocaciones en el hilo RT.
const MAX_FIFO_LEN: usize = FRAME_SIZE * 8;

/// Envoltorio en tiempo real sobre `nnnoiseless` (RNNoise puro en Rust).
/// Acumula muestras en frames de 480 @ 48 kHz (10 ms) independientemente del tamaño
/// de buffer del dispositivo, con remuestreo lineal ligero si la tasa no es 48 kHz.
pub struct MicDenoiser {
    state: Box<DenoiseState<'static>>,
    enabled: bool,
    input_sample_rate: f32,
    in_fifo: VecDeque<f32>,
    out_fifo: VecDeque<f32>,
    frame_in: [f32; FRAME_SIZE],
    frame_out: [f32; FRAME_SIZE],
    last_vad: f32,
    // Estado para remuestreo lineal simple cuando input_sample_rate != 48 kHz
    resample_phase: f64,
    prev_sample: f32,
    out_resample_phase: f64,
    out_prev_sample: f32,
}

impl MicDenoiser {
    pub fn new(input_sample_rate: f32, enabled: bool) -> Self {
        let mut out_fifo = VecDeque::with_capacity(MAX_FIFO_LEN);
        // Precargar 1 frame de ceros (10 ms) para evitar underrun en el primer callback
        out_fifo.extend(std::iter::repeat_n(0.0, FRAME_SIZE));
        Self {
            state: DenoiseState::new(),
            enabled,
            input_sample_rate: input_sample_rate.max(8000.0),
            in_fifo: VecDeque::with_capacity(MAX_FIFO_LEN),
            out_fifo,
            frame_in: [0.0; FRAME_SIZE],
            frame_out: [0.0; FRAME_SIZE],
            last_vad: 0.0,
            resample_phase: 0.0,
            prev_sample: 0.0,
            out_resample_phase: 0.0,
            out_prev_sample: 0.0,
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    #[allow(dead_code)]
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = sample_rate.max(8000.0);
        if (sr - self.input_sample_rate).abs() > 1.0 {
            self.input_sample_rate = sr;
            self.in_fifo.clear();
            self.out_fifo.clear();
            self.out_fifo.extend(std::iter::repeat_n(0.0, FRAME_SIZE));
            self.resample_phase = 0.0;
        }
    }

    pub fn last_vad(&self) -> f32 {
        if self.enabled {
            self.last_vad
        } else {
            0.0
        }
    }

    #[inline]
    fn push_bounded(fifo: &mut VecDeque<f32>, val: f32) {
        if fifo.len() >= MAX_FIFO_LEN {
            let _ = fifo.pop_front();
        }
        fifo.push_back(val);
    }

    /// Procesa un bloque mono en [-1.0, 1.0] in-place.
    pub fn process_block(&mut self, samples: &mut [f32]) {
        if !self.enabled {
            self.last_vad = 0.0;
            return;
        }

        if (self.input_sample_rate - RNNOISE_RATE).abs() < 1.0 {
            // Ruta nativa a 48 kHz sin remuestreo
            for &s in samples.iter() {
                let clean = if s.is_finite() { s } else { 0.0 };
                Self::push_bounded(&mut self.in_fifo, clean * PCM_SCALE);
                while self.in_fifo.len() >= FRAME_SIZE {
                    for dst in &mut self.frame_in {
                        *dst = self.in_fifo.pop_front().unwrap_or(0.0);
                    }
                    self.last_vad = self.state.process_frame(&mut self.frame_out, &self.frame_in);
                    for &out_s in &self.frame_out {
                        Self::push_bounded(&mut self.out_fifo, (out_s / PCM_SCALE).clamp(-1.5, 1.5));
                    }
                }
            }

            for s in samples.iter_mut() {
                *s = self.out_fifo.pop_front().unwrap_or(0.0);
            }
        } else {
            // Remuestreo continuo a 48 kHz y regreso a tasa original sin perder continuidad entre callbacks
            let step_in = self.input_sample_rate as f64 / RNNOISE_RATE as f64;

            for &s in samples.iter() {
                let clean = if s.is_finite() { s } else { 0.0 };
                while self.resample_phase < 1.0 {
                    let interp = self.prev_sample
                        + (clean - self.prev_sample) * (self.resample_phase as f32);
                    Self::push_bounded(&mut self.in_fifo, interp * PCM_SCALE);
                    self.resample_phase += step_in;
                }
                self.resample_phase -= 1.0;
                self.prev_sample = clean;

                while self.in_fifo.len() >= FRAME_SIZE {
                    for dst in &mut self.frame_in {
                        *dst = self.in_fifo.pop_front().unwrap_or(0.0);
                    }
                    self.last_vad = self.state.process_frame(&mut self.frame_out, &self.frame_in);
                    for &out_s in &self.frame_out {
                        Self::push_bounded(&mut self.out_fifo, (out_s / PCM_SCALE).clamp(-1.5, 1.5));
                    }
                }
            }

            let step_out = RNNOISE_RATE as f64 / self.input_sample_rate as f64;
            for s in samples.iter_mut() {
                while self.out_resample_phase >= 1.0 {
                    if let Some(next_s) = self.out_fifo.pop_front() {
                        self.out_prev_sample = next_s;
                    }
                    self.out_resample_phase -= 1.0;
                }
                let next_s = self
                    .out_fifo
                    .front()
                    .copied()
                    .unwrap_or(self.out_prev_sample);
                let frac = self.out_resample_phase as f32;
                *s = self.out_prev_sample + (next_s - self.out_prev_sample) * frac;
                self.out_resample_phase += step_out;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rnnoise_processes_48khz_blocks_cleanly() {
        let mut dn = MicDenoiser::new(48_000.0, true);
        let mut block = vec![0.0_f32; 960];
        for (i, s) in block.iter_mut().enumerate() {
            *s = 0.05 * ((i as f32) * 0.05).sin();
        }
        dn.process_block(&mut block);
        assert!(block.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn rnnoise_processes_non_48khz_continuously() {
        let mut dn = MicDenoiser::new(16_000.0, true);
        for _ in 0..10 {
            let mut block = vec![0.0_f32; 160];
            for (i, s) in block.iter_mut().enumerate() {
                *s = 0.2 * ((i as f32) * 0.1).sin();
            }
            dn.process_block(&mut block);
            assert!(block.iter().all(|v| v.is_finite()));
        }
    }
}
