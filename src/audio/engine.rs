use std::collections::BTreeMap;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    mpsc::{self, Sender},
    Arc, Mutex,
};
use std::thread;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::HeapRb;

use crate::config::{AppConfig, ChannelEqConfig, ChannelId, EqConfig, MicConfig, MicDspParams};
use crate::dsp::denoise::MicDenoiser;
use crate::dsp::eq::EqChain;
use crate::dsp::gate::{
    db_to_linear, linear_to_db, HighPassFilter, NoiseGate, SoftLimiter, VoiceCompressor,
};

#[derive(Debug, Clone, Default)]
pub struct AudioTelemetry {
    pub mic_raw_db: f32,
    pub mic_proc_db: f32,
    pub mic_vad: f32,
    pub mic_gate_open: bool,
    pub mic_comp_gr_db: f32,
    pub mic_sample_rate: u32,
    pub mic_stream_active: bool,
    pub mic_output_active: bool,
    pub mic_status: String,
    pub eq_stream_active: bool,
    pub eq_sample_rate: u32,
    pub eq_status: String,
}

pub struct SharedAudioParams {
    pub mic_cfg: Mutex<MicConfig>,
    /// Parámetros DSP escalares `Copy` (cero asignaciones heap en el hilo RT de audio).
    pub mic_dsp: Mutex<MicDspParams>,
    pub eq_cfg: Mutex<EqConfig>,
    pub mic_eq: Mutex<ChannelEqConfig>,
    pub active_eq: Mutex<ChannelEqConfig>,
    pub track_eqs: Mutex<BTreeMap<ChannelId, ChannelEqConfig>>,
    pub mic_channel_vol: AtomicU32,
    pub mic_channel_mute: AtomicBool,
    pub master_vol: AtomicU32,
    pub master_mute: AtomicBool,
    // Telemetría lock-free hacia la UI
    pub raw_db_bits: AtomicU32,
    pub proc_db_bits: AtomicU32,
    pub vad_bits: AtomicU32,
    pub comp_gr_db_bits: AtomicU32,
    pub gate_open: AtomicBool,
    pub mic_sr: AtomicU32,
    pub mic_active: AtomicBool,
    pub mic_out_active: AtomicBool,
    pub mic_status: Mutex<String>,
    pub eq_active: AtomicBool,
    pub eq_sr: AtomicU32,
    pub eq_status: Mutex<String>,
    pub params_epoch: AtomicU32,
}

impl SharedAudioParams {
    pub fn from_config(cfg: &AppConfig) -> Self {
        let mic_ch = cfg.channel(ChannelId::Mic);
        let master_ch = cfg.channel(ChannelId::Master);
        let active_ch = cfg.active_eq_channel();
        let mut track_eqs = BTreeMap::new();
        for ch in ChannelId::APP_ROUTABLE {
            track_eqs.insert(ch, cfg.channel_eq(ch).clone());
        }
        Self {
            mic_dsp: Mutex::new(cfg.mic.to_dsp_params()),
            mic_cfg: Mutex::new(cfg.mic.clone()),
            eq_cfg: Mutex::new(cfg.eq.clone()),
            mic_eq: Mutex::new(cfg.channel_eq(ChannelId::Mic).clone()),
            active_eq: Mutex::new(cfg.channel_eq(active_ch).clone()),
            track_eqs: Mutex::new(track_eqs),
            mic_channel_vol: AtomicU32::new(mic_ch.volume.to_bits()),
            mic_channel_mute: AtomicBool::new(mic_ch.muted),
            master_vol: AtomicU32::new(master_ch.volume.to_bits()),
            master_mute: AtomicBool::new(master_ch.muted),
            raw_db_bits: AtomicU32::new((-60.0_f32).to_bits()),
            proc_db_bits: AtomicU32::new((-60.0_f32).to_bits()),
            vad_bits: AtomicU32::new(0.0_f32.to_bits()),
            comp_gr_db_bits: AtomicU32::new(0.0_f32.to_bits()),
            gate_open: AtomicBool::new(false),
            mic_sr: AtomicU32::new(48000),
            mic_active: AtomicBool::new(false),
            mic_out_active: AtomicBool::new(false),
            mic_status: Mutex::new("Iniciando motor de micrófono...".to_string()),
            eq_active: AtomicBool::new(false),
            eq_sr: AtomicU32::new(48000),
            eq_status: Mutex::new("EQ en espera (activa Prueba o Ruteo)".to_string()),
            params_epoch: AtomicU32::new(1),
        }
    }
}

enum EngineCmd {
    RebuildMic,
    RebuildEq,
    Shutdown,
}

pub struct AudioEngine {
    params: Arc<SharedAudioParams>,
    cmd_tx: Sender<EngineCmd>,
    #[cfg(target_os = "linux")]
    _linux_dsp: crate::audio::linux_dsp::LinuxTrackDspManager,
}

impl AudioEngine {
    pub fn start(cfg: &AppConfig) -> Self {
        let params = Arc::new(SharedAudioParams::from_config(cfg));
        let (cmd_tx, cmd_rx) = mpsc::channel::<EngineCmd>();

        #[cfg(target_os = "linux")]
        let _linux_dsp = crate::audio::linux_dsp::LinuxTrackDspManager::start(Arc::clone(&params));

        let params_bg = Arc::clone(&params);
        thread::Builder::new()
            .name("galla-audio-supervisor".to_string())
            .spawn(move || supervisor_loop(params_bg, cmd_rx))
            .ok();

        Self {
            params,
            cmd_tx,
            #[cfg(target_os = "linux")]
            _linux_dsp,
        }
    }

    pub fn update_params(&self, cfg: &AppConfig, rebuild_mic: bool, rebuild_eq: bool) {
        if let Ok(mut d) = self.params.mic_dsp.lock() {
            *d = cfg.mic.to_dsp_params();
        }
        if let Ok(mut m) = self.params.mic_cfg.lock() {
            *m = cfg.mic.clone();
        }
        if let Ok(mut e) = self.params.eq_cfg.lock() {
            *e = cfg.eq.clone();
        }
        if let Ok(mut me) = self.params.mic_eq.lock() {
            *me = cfg.channel_eq(ChannelId::Mic).clone();
        }
        if let Ok(mut ae) = self.params.active_eq.lock() {
            *ae = cfg.channel_eq(cfg.active_eq_channel()).clone();
        }
        if let Ok(mut teq) = self.params.track_eqs.lock() {
            for ch in ChannelId::APP_ROUTABLE {
                teq.insert(ch, cfg.channel_eq(ch).clone());
            }
        }
        let mic_ch = cfg.channel(ChannelId::Mic);
        let master_ch = cfg.channel(ChannelId::Master);
        self.params
            .mic_channel_vol
            .store(mic_ch.volume.to_bits(), Ordering::Relaxed);
        self.params
            .mic_channel_mute
            .store(mic_ch.muted, Ordering::Relaxed);
        self.params
            .master_vol
            .store(master_ch.volume.to_bits(), Ordering::Relaxed);
        self.params
            .master_mute
            .store(master_ch.muted, Ordering::Relaxed);
        self.params.params_epoch.fetch_add(1, Ordering::Release);

        if rebuild_mic {
            let _ = self.cmd_tx.send(EngineCmd::RebuildMic);
        }
        if rebuild_eq {
            let _ = self.cmd_tx.send(EngineCmd::RebuildEq);
        }
    }

    pub fn telemetry(&self) -> AudioTelemetry {
        AudioTelemetry {
            mic_raw_db: f32::from_bits(self.params.raw_db_bits.load(Ordering::Relaxed)),
            mic_proc_db: f32::from_bits(self.params.proc_db_bits.load(Ordering::Relaxed)),
            mic_vad: f32::from_bits(self.params.vad_bits.load(Ordering::Relaxed)),
            mic_gate_open: self.params.gate_open.load(Ordering::Relaxed),
            mic_comp_gr_db: f32::from_bits(self.params.comp_gr_db_bits.load(Ordering::Relaxed)),
            mic_sample_rate: self.params.mic_sr.load(Ordering::Relaxed),
            mic_stream_active: self.params.mic_active.load(Ordering::Relaxed),
            mic_output_active: self.params.mic_out_active.load(Ordering::Relaxed),
            mic_status: self
                .params
                .mic_status
                .lock()
                .map(|s| s.clone())
                .unwrap_or_default(),
            eq_stream_active: self.params.eq_active.load(Ordering::Relaxed),
            eq_sample_rate: self.params.eq_sr.load(Ordering::Relaxed),
            eq_status: self
                .params
                .eq_status
                .lock()
                .map(|s| s.clone())
                .unwrap_or_default(),
        }
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(EngineCmd::Shutdown);
    }
}

fn supervisor_loop(params: Arc<SharedAudioParams>, cmd_rx: mpsc::Receiver<EngineCmd>) {
    let mut mic_streams: Option<ActiveMicStreams> = start_mic_pipeline(&params);
    let mut eq_streams: Option<ActiveEqStreams> = start_eq_pipeline(&params);

    loop {
        match cmd_rx.recv_timeout(Duration::from_millis(250)) {
            Ok(EngineCmd::RebuildMic) => {
                drop(mic_streams.take());
                mic_streams = start_mic_pipeline(&params);
            }
            Ok(EngineCmd::RebuildEq) => {
                drop(eq_streams.take());
                eq_streams = start_eq_pipeline(&params);
            }
            Ok(EngineCmd::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                drop(mic_streams.take());
                drop(eq_streams.take());
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

struct ActiveMicStreams {
    _input: Stream,
    _output: Option<Stream>,
}

struct ActiveEqStreams {
    _input: Option<Stream>,
    _output: Stream,
}

fn find_input_device(name: &Option<String>) -> Option<Device> {
    let host = cpal::default_host();
    if let Some(target) = name {
        if let Ok(mut devs) = host.devices() {
            if let Some(found) = devs.find(|d| {
                d.name().ok().as_deref() == Some(target.as_str())
                    && d.supported_input_configs()
                        .map(|mut c| c.next().is_some())
                        .unwrap_or(false)
            }) {
                return Some(found);
            }
        }
    }
    host.default_input_device()
}

fn find_output_device(name: &Option<String>) -> Option<Device> {
    let host = cpal::default_host();
    if let Some(target) = name {
        if let Ok(mut devs) = host.devices() {
            if let Some(found) = devs.find(|d| {
                d.name().ok().as_deref() == Some(target.as_str())
                    && d.supported_output_configs()
                        .map(|mut c| c.next().is_some())
                        .unwrap_or(false)
            }) {
                return Some(found);
            }
        }
    }
    host.default_output_device()
}

fn pick_preferred_input_config(device: &Device) -> Result<(StreamConfig, SampleFormat), String> {
    if let Ok(configs) = device.supported_input_configs() {
        let mut best: Option<(cpal::SupportedStreamConfig, i32)> = None;
        for range in configs {
            let sr = if range.min_sample_rate().0 <= 48000 && range.max_sample_rate().0 >= 48000 {
                48000
            } else {
                range.max_sample_rate().0
            };
            let score = match range.sample_format() {
                SampleFormat::F32 => 100,
                SampleFormat::I16 => 50,
                _ => 10,
            } + if sr == 48000 { 40 } else { 0 }
                + if range.channels() == 1 { 10 } else { 0 };
            let cfg = range.with_sample_rate(cpal::SampleRate(sr));
            if best.as_ref().is_none_or(|(_, s)| score > *s) {
                best = Some((cfg, score));
            }
        }
        if let Some((cfg, _)) = best {
            let fmt = cfg.sample_format();
            return Ok((cfg.into(), fmt));
        }
    }

    let def = device
        .default_input_config()
        .map_err(|e| format!("Sin configuración de entrada: {e}"))?;
    let fmt = def.sample_format();
    Ok((def.into(), fmt))
}

fn pick_preferred_output_config(device: &Device) -> Result<(StreamConfig, SampleFormat), String> {
    if let Ok(configs) = device.supported_output_configs() {
        let mut best: Option<(cpal::SupportedStreamConfig, i32)> = None;
        for range in configs {
            let sr = if range.min_sample_rate().0 <= 48000 && range.max_sample_rate().0 >= 48000 {
                48000
            } else {
                range.max_sample_rate().0
            };
            let score = match range.sample_format() {
                SampleFormat::F32 => 100,
                SampleFormat::I16 => 50,
                _ => 10,
            } + if sr == 48000 { 40 } else { 0 }
                + if range.channels() == 2 { 15 } else { 0 };
            let cfg = range.with_sample_rate(cpal::SampleRate(sr));
            if best.as_ref().is_none_or(|(_, s)| score > *s) {
                best = Some((cfg, score));
            }
        }
        if let Some((cfg, _)) = best {
            let fmt = cfg.sample_format();
            return Ok((cfg.into(), fmt));
        }
    }

    let def = device
        .default_output_config()
        .map_err(|e| format!("Sin configuración de salida: {e}"))?;
    let fmt = def.sample_format();
    Ok((def.into(), fmt))
}

fn set_mic_status(params: &SharedAudioParams, active: bool, out_active: bool, msg: String) {
    params.mic_active.store(active, Ordering::Relaxed);
    params.mic_out_active.store(out_active, Ordering::Relaxed);
    if let Ok(mut s) = params.mic_status.lock() {
        *s = msg;
    }
}

fn set_eq_status(params: &SharedAudioParams, active: bool, msg: String) {
    params.eq_active.store(active, Ordering::Relaxed);
    if let Ok(mut s) = params.eq_status.lock() {
        *s = msg;
    }
}

fn start_mic_pipeline(params: &Arc<SharedAudioParams>) -> Option<ActiveMicStreams> {
    let mic_cfg = params.mic_cfg.lock().map(|m| m.clone()).unwrap_or_default();
    let mic_eq = params.mic_eq.lock().map(|e| e.clone()).unwrap_or_default();

    if params.mic_channel_mute.load(Ordering::Relaxed)
        && !mic_cfg.sidetone_enabled
        && mic_cfg.output_device.is_none()
    {
        params.raw_db_bits.store((-60.0_f32).to_bits(), Ordering::Relaxed);
        params.proc_db_bits.store((-60.0_f32).to_bits(), Ordering::Relaxed);
        params.vad_bits.store(0.0_f32.to_bits(), Ordering::Relaxed);
        params.gate_open.store(false, Ordering::Relaxed);
        set_mic_status(
            params,
            false,
            false,
            "Micrófono silenciado (captura en pausa)".to_string(),
        );
        return None;
    }

    let Some(in_dev) = find_input_device(&mic_cfg.input_device) else {
        set_mic_status(
            params,
            false,
            false,
            "No se detectó ningún micrófono disponible".to_string(),
        );
        return None;
    };

    let in_name = in_dev.name().unwrap_or_else(|_| "Micrófono".to_string());
    let (in_cfg, in_fmt) = match pick_preferred_input_config(&in_dev) {
        Ok(v) => v,
        Err(e) => {
            set_mic_status(params, false, false, e);
            return None;
        }
    };

    let in_channels = in_cfg.channels as usize;
    let in_sr = in_cfg.sample_rate.0 as f32;
    params.mic_sr.store(in_cfg.sample_rate.0, Ordering::Relaxed);

    // ¿Debemos abrir stream de salida? (Sidetone activado o cable virtual / dispositivo seleccionado)
    let want_output = mic_cfg.sidetone_enabled || mic_cfg.output_device.is_some();
    let rb = HeapRb::<f32>::new(16384);
    let (mut rb_prod, mut rb_cons) = rb.split();

    let mut out_stream_opt: Option<Stream> = None;
    let mut out_label = String::new();

    if want_output {
        // Si sidetone está activo pero no se eligió dispositivo de salida, usar salida predeterminada;
        // si hay dispositivo seleccionado, usarlo (ya sea cable virtual o auriculares).
        if let Some(out_dev) = find_output_device(&mic_cfg.output_device) {
            let dev_name = out_dev.name().unwrap_or_else(|_| "Salida".to_string());
            if let Ok((out_cfg, out_fmt)) = pick_preferred_output_config(&out_dev) {
                let out_ch = out_cfg.channels as usize;
                let out_sr = out_cfg.sample_rate.0 as f32;
                let ratio = in_sr / out_sr.max(8000.0);
                let mut frac_pos = 0.0_f32;
                let mut cur_s = 0.0_f32;
                let mut next_s = 0.0_f32;
                let p_err = Arc::clone(params);

                let stream_res = match out_fmt {
                    SampleFormat::F32 => out_dev.build_output_stream(
                        &out_cfg,
                        move |data: &mut [f32], _| {
                            // Evitar latencia acumulada si el buffer se llena de más (~33 ms máx)
                            let max_buf = (in_sr as usize / 30).max(512);
                            while rb_cons.occupied_len() > max_buf {
                                let _ = rb_cons.try_pop();
                            }
                            for frame in data.chunks_mut(out_ch) {
                                let sample = if (ratio - 1.0).abs() < 0.001 {
                                    rb_cons.try_pop().unwrap_or(0.0)
                                } else {
                                    while frac_pos >= 1.0 {
                                        cur_s = next_s;
                                        next_s = rb_cons.try_pop().unwrap_or(cur_s);
                                        frac_pos -= 1.0;
                                    }
                                    let val = cur_s + (next_s - cur_s) * frac_pos;
                                    frac_pos += ratio;
                                    val
                                };
                                for ch in frame.iter_mut() {
                                    *ch = sample;
                                }
                            }
                        },
                        move |err| {
                            p_err.mic_out_active.store(false, Ordering::Relaxed);
                            if let Ok(mut s) = p_err.mic_status.lock() {
                                *s = format!("Error salida mic: {err}");
                            }
                        },
                        None,
                    ),
                    SampleFormat::I16 => out_dev.build_output_stream(
                        &out_cfg,
                        move |data: &mut [i16], _| {
                            let max_buf = (in_sr as usize / 30).max(512);
                            while rb_cons.occupied_len() > max_buf {
                                let _ = rb_cons.try_pop();
                            }
                            for frame in data.chunks_mut(out_ch) {
                                let sample = if (ratio - 1.0).abs() < 0.001 {
                                    rb_cons.try_pop().unwrap_or(0.0)
                                } else {
                                    while frac_pos >= 1.0 {
                                        cur_s = next_s;
                                        next_s = rb_cons.try_pop().unwrap_or(cur_s);
                                        frac_pos -= 1.0;
                                    }
                                    let val = cur_s + (next_s - cur_s) * frac_pos;
                                    frac_pos += ratio;
                                    val
                                };
                                let q = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
                                for ch in frame.iter_mut() {
                                    *ch = q;
                                }
                            }
                        },
                        move |err| {
                            p_err.mic_out_active.store(false, Ordering::Relaxed);
                            if let Ok(mut s) = p_err.mic_status.lock() {
                                *s = format!("Error salida mic: {err}");
                            }
                        },
                        None,
                    ),
                    _ => Err(cpal::BuildStreamError::StreamConfigNotSupported),
                };

                if let Ok(s) = stream_res {
                    if s.play().is_ok() {
                        out_label = format!(" -> {dev_name}");
                        out_stream_opt = Some(s);
                    }
                }
            }
        }
    }

    let mut local_dsp = mic_cfg.to_dsp_params();
    let mut hpf = HighPassFilter::new(in_sr, 80.0, local_dsp.hpf_enabled);
    let mut denoiser = MicDenoiser::new(in_sr, local_dsp.rnnoise_enabled);
    let mut gate = NoiseGate::new(in_sr);
    gate.configure(
        local_dsp.gate_enabled,
        local_dsp.gate_threshold_db,
        local_dsp.gate_attack_ms,
        local_dsp.gate_release_ms,
    );
    let mut compressor =
        VoiceCompressor::new(in_sr, local_dsp.compressor_enabled, local_dsp.compressor_amount);
    let mut eq_chain = EqChain::new(in_sr, &mic_eq.current, mic_eq.bypass);
    let mut limiter = SoftLimiter::new(local_dsp.limiter_enabled);

    let mut last_epoch = params.params_epoch.load(Ordering::Acquire);
    let mut mono_buf: Vec<f32> = Vec::with_capacity(2048);

    let p_in = Arc::clone(params);
    let p_err = Arc::clone(params);
    let push_to_output = out_stream_opt.is_some();

    let mut process_mono_block = move |mono: &mut [f32]| {
        // Cero asignaciones heap en hilo RT: `MicDspParams` es Copy.
        let cur_epoch = p_in.params_epoch.load(Ordering::Acquire);
        if cur_epoch != last_epoch {
            if let Ok(d) = p_in.mic_dsp.try_lock() {
                local_dsp = *d;
                hpf.set_enabled(local_dsp.hpf_enabled);
                denoiser.set_enabled(local_dsp.rnnoise_enabled);
                gate.configure(
                    local_dsp.gate_enabled,
                    local_dsp.gate_threshold_db,
                    local_dsp.gate_attack_ms,
                    local_dsp.gate_release_ms,
                );
                compressor.configure(local_dsp.compressor_enabled, local_dsp.compressor_amount);
                limiter.set_enabled(local_dsp.limiter_enabled);
                if let Ok(e) = p_in.mic_eq.try_lock() {
                    eq_chain.update(&e.current, e.bypass);
                    last_epoch = cur_epoch;
                }
            }
        }

        let ch_vol = f32::from_bits(p_in.mic_channel_vol.load(Ordering::Relaxed)).clamp(0.0, 1.0);
        let ch_mute = p_in.mic_channel_mute.load(Ordering::Relaxed);
        let gain_lin = if ch_mute {
            0.0
        } else {
            ch_vol * db_to_linear(local_dsp.input_gain_db)
        };

        // 1. Nivel crudo de entrada + ganancia + filtro pasa-altos 80 Hz
        let mut raw_peak = 0.0_f32;
        for s in mono.iter_mut() {
            let raw = s.abs();
            if raw > raw_peak {
                raw_peak = raw;
            }
            *s = hpf.process_sample(*s * gain_lin);
        }

        // 2. RNNoise (480 muestras @ 48 kHz)
        denoiser.process_block(mono);

        // 3. Noise Gate + Compresor vocal + EQ opcional + Limitador suave
        let mut proc_peak = 0.0_f32;
        for s in mono.iter_mut() {
            let mut x = gate.process_sample(*s);
            x = compressor.process_sample(x);
            if local_dsp.apply_eq_to_mic {
                x = eq_chain.process_mono(x);
            }
            x = limiter.process_sample(x);
            *s = x;
            let a = x.abs();
            if a > proc_peak {
                proc_peak = a;
            }
        }

        if push_to_output {
            let _ = rb_prod.push_slice(mono);
        }

        p_in.raw_db_bits
            .store(linear_to_db(raw_peak).clamp(-60.0, 0.0).to_bits(), Ordering::Relaxed);
        p_in.proc_db_bits
            .store(linear_to_db(proc_peak).clamp(-60.0, 0.0).to_bits(), Ordering::Relaxed);
        p_in.vad_bits
            .store(denoiser.last_vad().to_bits(), Ordering::Relaxed);
        p_in.comp_gr_db_bits.store(
            compressor.last_gain_reduction_db().to_bits(),
            Ordering::Relaxed,
        );
        p_in.gate_open.store(gate.is_open(), Ordering::Relaxed);
    };

    let input_stream_res = match in_fmt {
        SampleFormat::F32 => in_dev.build_input_stream(
            &in_cfg,
            move |data: &[f32], _| {
                mono_buf.clear();
                for frame in data.chunks(in_channels) {
                    let sum: f32 = frame.iter().copied().sum();
                    mono_buf.push(sum / in_channels as f32);
                }
                process_mono_block(&mut mono_buf);
            },
            move |err| {
                p_err.mic_active.store(false, Ordering::Relaxed);
                if let Ok(mut s) = p_err.mic_status.lock() {
                    *s = format!("Error captura mic: {err}");
                }
            },
            None,
        ),
        SampleFormat::I16 => in_dev.build_input_stream(
            &in_cfg,
            move |data: &[i16], _| {
                mono_buf.clear();
                for frame in data.chunks(in_channels) {
                    let sum: f32 = frame.iter().map(|&v| v as f32 / 32768.0).sum();
                    mono_buf.push(sum / in_channels as f32);
                }
                process_mono_block(&mut mono_buf);
            },
            move |err| {
                p_err.mic_active.store(false, Ordering::Relaxed);
                if let Ok(mut s) = p_err.mic_status.lock() {
                    *s = format!("Error captura mic: {err}");
                }
            },
            None,
        ),
        _ => {
            set_mic_status(
                params,
                false,
                false,
                format!("Formato de muestra no soportado en {in_name}"),
            );
            return None;
        }
    };

    match input_stream_res {
        Ok(in_stream) => {
            if let Err(e) = in_stream.play() {
                set_mic_status(params, false, false, format!("No se pudo iniciar captura: {e}"));
                return None;
            }
            let out_active = out_stream_opt.is_some();
            set_mic_status(
                params,
                true,
                out_active,
                format!(
                    "Activo: {in_name} ({} Hz){out_label}",
                    in_cfg.sample_rate.0
                ),
            );
            Some(ActiveMicStreams {
                _input: in_stream,
                _output: out_stream_opt,
            })
        }
        Err(e) => {
            set_mic_status(params, false, false, format!("Error abriendo {in_name}: {e}"));
            None
        }
    }
}

fn start_eq_pipeline(params: &Arc<SharedAudioParams>) -> Option<ActiveEqStreams> {
    let eq_cfg = params.eq_cfg.lock().map(|e| e.clone()).unwrap_or_default();

    if !eq_cfg.test_tone_enabled && !eq_cfg.loopback_routing_enabled {
        set_eq_status(
            params,
            false,
            "DSP listo. Activa 'Tono de prueba EQ' o 'Ruteo Cable Virtual -> Salida' para audición en vivo.".to_string(),
        );
        return None;
    }

    let Some(out_dev) = find_output_device(&eq_cfg.test_output_device) else {
        set_eq_status(params, false, "No hay dispositivo de salida disponible".to_string());
        return None;
    };
    let out_name = out_dev.name().unwrap_or_else(|_| "Salida".to_string());
    let (out_cfg, out_fmt) = match pick_preferred_output_config(&out_dev) {
        Ok(v) => v,
        Err(e) => {
            set_eq_status(params, false, e);
            return None;
        }
    };

    let out_sr = out_cfg.sample_rate.0 as f32;
    let out_ch = out_cfg.channels as usize;
    params.eq_sr.store(out_cfg.sample_rate.0, Ordering::Relaxed);

    // Si el usuario activó ruteo por entrada/cable virtual, abrimos captura en ese dispositivo
    let rb = HeapRb::<f32>::new(32768);
    let (mut rb_prod, mut rb_cons) = rb.split();
    let mut in_stream_opt: Option<Stream> = None;
    let mut mode_label = "Tono de prueba (ruido rosa + acorde)".to_string();

    if eq_cfg.loopback_routing_enabled {
        if let Some(in_dev) = find_input_device(&eq_cfg.loopback_input_device) {
            let in_name = in_dev.name().unwrap_or_else(|_| "Entrada".to_string());
            if let Ok((in_cfg, in_fmt)) = pick_preferred_input_config(&in_dev) {
                let in_ch = in_cfg.channels as usize;
                let p_err = Arc::clone(params);
                let in_res = match in_fmt {
                    SampleFormat::F32 => in_dev.build_input_stream(
                        &in_cfg,
                        move |data: &[f32], _| {
                            for frame in data.chunks(in_ch) {
                                let l = frame[0];
                                let r = if in_ch > 1 { frame[1] } else { l };
                                let _ = rb_prod.try_push(l);
                                let _ = rb_prod.try_push(r);
                            }
                        },
                        move |err| {
                            if let Ok(mut s) = p_err.eq_status.lock() {
                                *s = format!("Error captura ruteo EQ: {err}");
                            }
                        },
                        None,
                    ),
                    SampleFormat::I16 => in_dev.build_input_stream(
                        &in_cfg,
                        move |data: &[i16], _| {
                            for frame in data.chunks(in_ch) {
                                let l = frame[0] as f32 / 32768.0;
                                let r = if in_ch > 1 {
                                    frame[1] as f32 / 32768.0
                                } else {
                                    l
                                };
                                let _ = rb_prod.try_push(l);
                                let _ = rb_prod.try_push(r);
                            }
                        },
                        move |err| {
                            if let Ok(mut s) = p_err.eq_status.lock() {
                                *s = format!("Error captura ruteo EQ: {err}");
                            }
                        },
                        None,
                    ),
                    _ => Err(cpal::BuildStreamError::StreamConfigNotSupported),
                };
                if let Ok(s) = in_res {
                    if s.play().is_ok() {
                        mode_label = format!("Ruteo en vivo: {in_name}");
                        in_stream_opt = Some(s);
                    }
                }
            }
        }
    }

    let active_eq = params.active_eq.lock().map(|e| e.clone()).unwrap_or_default();
    let mut eq_chain = EqChain::new(out_sr, &active_eq.current, active_eq.bypass);
    let mut last_epoch = params.params_epoch.load(Ordering::Acquire);
    let use_routing = in_stream_opt.is_some();
    let use_tone = eq_cfg.test_tone_enabled;

    // Estado del generador de tono de prueba (ruido rosa Paul Kellet + acorde suave)
    let mut b0 = 0.0_f32;
    let mut b1 = 0.0_f32;
    let mut b2 = 0.0_f32;
    let mut rng_state: u32 = 0x1234_5678;
    let mut phase1 = 0.0_f32;
    let mut phase2 = 0.0_f32;
    let mut phase3 = 0.0_f32;
    let two_pi = std::f32::consts::TAU;

    let p_out = Arc::clone(params);
    let p_err = Arc::clone(params);

    let mut next_stereo_sample = move || -> (f32, f32) {
        let cur_epoch = p_out.params_epoch.load(Ordering::Acquire);
        if cur_epoch != last_epoch {
            if let Ok(e) = p_out.active_eq.try_lock() {
                eq_chain.update(&e.current, e.bypass);
                last_epoch = cur_epoch;
            }
        }

        let (mut l, mut r) = if use_routing {
            let max_stereo = (out_sr as usize / 15).max(1024);
            while rb_cons.occupied_len() > max_stereo {
                let _ = rb_cons.try_pop();
                let _ = rb_cons.try_pop();
            }
            let sl = rb_cons.try_pop().unwrap_or(0.0);
            let sr = rb_cons.try_pop().unwrap_or(sl);
            (sl, sr)
        } else {
            (0.0, 0.0)
        };

        if use_tone {
            // PRNG xorshift32 sin asignaciones
            rng_state ^= rng_state << 13;
            rng_state ^= rng_state >> 17;
            rng_state ^= rng_state << 5;
            let white = ((rng_state as f32 / u32::MAX as f32) * 2.0 - 1.0) * 0.12;
            b0 = 0.99765 * b0 + white * 0.0990460;
            b1 = 0.96300 * b1 + white * 0.2965164;
            b2 = 0.57000 * b2 + white * 1.0526913;
            let pink = (b0 + b1 + b2 + white * 0.1848) * 0.11;

            // Acorde musical suave (110 Hz, 220 Hz, 329.6 Hz) para apreciar bajos/medios/agudos
            phase1 = (phase1 + 110.0 / out_sr) % 1.0;
            phase2 = (phase2 + 220.0 / out_sr) % 1.0;
            phase3 = (phase3 + 329.63 / out_sr) % 1.0;
            let tone = 0.05 * (two_pi * phase1).sin()
                + 0.035 * (two_pi * phase2).sin()
                + 0.025 * (two_pi * phase3).sin();

            l += pink + tone;
            r += pink * 0.95 + tone;
        }

        let (el, er) = eq_chain.process_stereo(l, r);
        (el.clamp(-0.98, 0.98), er.clamp(-0.98, 0.98))
    };

    let out_res = match out_fmt {
        SampleFormat::F32 => out_dev.build_output_stream(
            &out_cfg,
            move |data: &mut [f32], _| {
                for frame in data.chunks_mut(out_ch) {
                    let (l, r) = next_stereo_sample();
                    if out_ch >= 2 {
                        frame[0] = l;
                        frame[1] = r;
                        for ch in frame.iter_mut().skip(2) {
                            *ch = 0.0;
                        }
                    } else if let Some(ch0) = frame.first_mut() {
                        *ch0 = 0.5 * (l + r);
                    }
                }
            },
            move |err| {
                p_err.eq_active.store(false, Ordering::Relaxed);
                if let Ok(mut s) = p_err.eq_status.lock() {
                    *s = format!("Error salida EQ: {err}");
                }
            },
            None,
        ),
        SampleFormat::I16 => out_dev.build_output_stream(
            &out_cfg,
            move |data: &mut [i16], _| {
                for frame in data.chunks_mut(out_ch) {
                    let (l, r) = next_stereo_sample();
                    if out_ch >= 2 {
                        frame[0] = (l * 32767.0) as i16;
                        frame[1] = (r * 32767.0) as i16;
                    } else if let Some(ch0) = frame.first_mut() {
                        *ch0 = (0.5 * (l + r) * 32767.0) as i16;
                    }
                }
            },
            move |err| {
                p_err.eq_active.store(false, Ordering::Relaxed);
                if let Ok(mut s) = p_err.eq_status.lock() {
                    *s = format!("Error salida EQ: {err}");
                }
            },
            None,
        ),
        _ => {
            set_eq_status(params, false, format!("Formato no soportado en {out_name}"));
            return None;
        }
    };

    match out_res {
        Ok(out_stream) => {
            if let Err(e) = out_stream.play() {
                set_eq_status(params, false, format!("Error iniciando salida EQ: {e}"));
                return None;
            }
            set_eq_status(
                params,
                true,
                format!("{mode_label} -> {out_name} ({} Hz)", out_cfg.sample_rate.0),
            );
            Some(ActiveEqStreams {
                _input: in_stream_opt,
                _output: out_stream,
            })
        }
        Err(e) => {
            set_eq_status(params, false, format!("Error abriendo {out_name}: {e}"));
            None
        }
    }
}
