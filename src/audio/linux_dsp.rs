use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::Duration;

use crate::audio::engine::SharedAudioParams;
use crate::config::presets::FilterKind;
use crate::config::{write_atomic_secure, AppConfig, ChannelEqConfig, ChannelId};
use crate::dsp::gate::sanitize_f32;

pub const VIRTUAL_SINK_PREFIX: &str = "gallaseries_";

pub fn virtual_sink_name(ch: ChannelId) -> Option<&'static str> {
    match ch {
        ChannelId::Game => Some("gallaseries_game"),
        ChannelId::Chat => Some("gallaseries_chat"),
        ChannelId::Media => Some("gallaseries_media"),
        ChannelId::Aux => Some("gallaseries_aux"),
        _ => None,
    }
}

pub fn virtual_playback_node_name(ch: ChannelId) -> Option<&'static str> {
    match ch {
        ChannelId::Game => Some("gallaseries_game_out"),
        ChannelId::Chat => Some("gallaseries_chat_out"),
        ChannelId::Media => Some("gallaseries_media_out"),
        ChannelId::Aux => Some("gallaseries_aux_out"),
        _ => None,
    }
}

pub fn channel_from_playback_node(node_name: &str) -> Option<ChannelId> {
    match node_name {
        "gallaseries_game_out" => Some(ChannelId::Game),
        "gallaseries_chat_out" => Some(ChannelId::Chat),
        "gallaseries_media_out" => Some(ChannelId::Media),
        "gallaseries_aux_out" => Some(ChannelId::Aux),
        _ => None,
    }
}

fn cleanup_stale_null_sinks() {
    let Ok(out) = Command::new("pactl")
        .env("LC_ALL", "C")
        .args(["list", "short", "modules"])
        .output()
    else {
        return;
    };
    if !out.status.success() {
        return;
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    for line in raw.lines() {
        let mut cols = line.split('\t');
        let Some(id_str) = cols.next() else { continue };
        let Some(mod_name) = cols.next() else { continue };
        let args = cols.next().unwrap_or("");
        if mod_name.trim() == "module-null-sink"
            && args.contains(&format!("sink_name={VIRTUAL_SINK_PREFIX}"))
        {
            let _ = Command::new("pactl")
                .env("LC_ALL", "C")
                .args(["unload-module", id_str.trim()])
                .output();
        }
    }
}

fn pipewire_filter_chain_available() -> bool {
    let has_pw = Command::new("pipewire")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let has_pw_cli = Command::new("pw-cli")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    has_pw && has_pw_cli
}

fn filter_label(kind: FilterKind) -> &'static str {
    match kind {
        FilterKind::LowShelf => "bq_lowshelf",
        FilterKind::Peaking => "bq_peaking",
        FilterKind::HighShelf => "bq_highshelf",
    }
}

fn effective_preamp_and_band(eq: &ChannelEqConfig, idx: usize) -> (f32, f32, f32) {
    let b = &eq.current.bands[idx];
    let freq = sanitize_f32(b.freq_hz, 20.0, 20_000.0, 1000.0);
    let q = sanitize_f32(b.q, 0.2, 12.0, 1.41);
    let gain = if eq.bypass {
        0.0
    } else {
        sanitize_f32(b.gain_db, -15.0, 15.0, 0.0)
    };
    (freq, q, gain)
}

fn safe_preamp(eq: &ChannelEqConfig) -> f32 {
    if eq.bypass {
        0.0
    } else {
        sanitize_f32(eq.current.preamp_db, -15.0, 15.0, 0.0)
    }
}

fn build_filter_chain_conf(eqs: &BTreeMap<ChannelId, ChannelEqConfig>) -> String {
    let mut out = String::from(
        "context.properties = {\n    core.name = pipewire-gallaseries-eq\n}\n\
         context.spa-libs = {\n    audio.convert.* = audioconvert/libspa-audioconvert\n    support.*       = support/libspa-support\n}\n\
         context.modules = [\n    { name = libpipewire-module-protocol-native }\n    { name = libpipewire-module-client-node }\n    { name = libpipewire-module-adapter }\n",
    );

    for ch in ChannelId::APP_ROUTABLE {
        let Some(sink_name) = virtual_sink_name(ch) else { continue };
        let Some(out_name) = virtual_playback_node_name(ch) else { continue };
        let eq = eqs.get(&ch).cloned().unwrap_or_default();
        let preamp_gain = safe_preamp(&eq);

        out.push_str(&format!(
            "    {{ name = libpipewire-module-filter-chain\n        args = {{\n            node.description = \"GallaSeries {}\"\n            media.name       = \"GallaSeries {}\"\n            filter.graph = {{\n                nodes = [\n                    {{ type = builtin name = preamp label = bq_highshelf control = {{ \"Freq\" = 0.0 \"Q\" = 0.707 \"Gain\" = {:.3} }} }}\n",
            ch.label(),
            ch.label(),
            preamp_gain,
        ));

        for idx in 0..10 {
            let label = filter_label(eq.current.bands[idx].kind);
            let (freq, q, gain) = effective_preamp_and_band(&eq, idx);
            out.push_str(&format!(
                "                    {{ type = builtin name = b{idx} label = {label} control = {{ \"Freq\" = {freq:.2} \"Q\" = {q:.3} \"Gain\" = {gain:.3} }} }}\n"
            ));
        }

        out.push_str("                ]\n                links = [\n                    { output = \"preamp:Out\" input = \"b0:In\" }\n");
        for idx in 0..9 {
            let next = idx + 1;
            out.push_str(&format!(
                "                    {{ output = \"b{idx}:Out\" input = \"b{next}:In\" }}\n"
            ));
        }
        out.push_str(&format!(
            "                ]\n            }}\n            audio.channels = 2\n            audio.position = [ FL FR ]\n            capture.props = {{\n                node.name   = \"{sink_name}\"\n                media.class = Audio/Sink\n            }}\n            playback.props = {{\n                node.name        = \"{out_name}\"\n                node.description = \"GallaSeries {} Out\"\n                node.passive     = true\n            }}\n        }}\n    }}\n",
            ch.label(),
        ));
    }

    out.push_str("]\n");
    out
}

fn filter_kinds_changed(a: &ChannelEqConfig, b: &ChannelEqConfig) -> bool {
    for i in 0..10 {
        if a.current.bands[i].kind != b.current.bands[i].kind {
            return true;
        }
    }
    false
}

fn find_pipewire_node_ids() -> BTreeMap<ChannelId, u32> {
    let mut result = BTreeMap::new();
    let Ok(out) = Command::new("pw-cli")
        .env("LC_ALL", "C")
        .args(["ls", "Node"])
        .output()
    else {
        return result;
    };
    if !out.status.success() {
        return result;
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    let mut cur_id: Option<u32> = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("id ") {
            if let Some(id_part) = rest.split(',').next() {
                cur_id = id_part.trim().parse::<u32>().ok();
            }
        } else if let Some(val) = trimmed.strip_prefix("node.name = ") {
            let name = val.trim().trim_matches('"');
            if let Some(id) = cur_id {
                for ch in ChannelId::APP_ROUTABLE {
                    if virtual_sink_name(ch) == Some(name) {
                        result.insert(ch, id);
                    }
                }
            }
        }
    }
    result
}

fn apply_eq_live_pw(node_id: u32, eq: &ChannelEqConfig) -> bool {
    let preamp_gain = safe_preamp(eq);
    let mut params_items = Vec::with_capacity(31);
    params_items.push(format!("\"preamp:Gain\" {preamp_gain:.3}"));
    for idx in 0..10 {
        let (freq, q, gain) = effective_preamp_and_band(eq, idx);
        params_items.push(format!(
            "\"b{idx}:Freq\" {freq:.2} \"b{idx}:Q\" {q:.3} \"b{idx}:Gain\" {gain:.3}"
        ));
    }
    let payload = format!("{{ params = [ {} ] }}", params_items.join(" "));
    Command::new("pw-cli")
        .env("LC_ALL", "C")
        .args(["set-param", &node_id.to_string(), "Props", &payload])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub struct LinuxTrackDspManager {
    stop_flag: Arc<AtomicBool>,
    child_proc: Arc<Mutex<Option<Child>>>,
    supervisor: Option<thread::JoinHandle<()>>,
}

impl LinuxTrackDspManager {
    pub fn start(params: Arc<SharedAudioParams>) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let child_proc: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));

        let p_clone = Arc::clone(&params);
        let s_clone = Arc::clone(&stop_flag);
        let c_clone = Arc::clone(&child_proc);

        let supervisor = thread::Builder::new()
            .name("galla-pw-filter-chain".to_string())
            .spawn(move || run_pipewire_filter_supervisor(p_clone, s_clone, c_clone))
            .ok();

        Self {
            stop_flag,
            child_proc,
            supervisor,
        }
    }
}

impl Drop for LinuxTrackDspManager {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Ok(mut guard) = self.child_proc.lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        if let Some(h) = self.supervisor.take() {
            let _ = h.join();
        }
    }
}

fn read_all_track_eqs(params: &SharedAudioParams) -> BTreeMap<ChannelId, ChannelEqConfig> {
    params
        .track_eqs
        .lock()
        .map(|m| m.clone())
        .unwrap_or_default()
}

fn conf_file_path() -> PathBuf {
    let dir = AppConfig::config_dir();
    let _ = fs::create_dir_all(&dir);
    dir.join("pipewire-filter-chain.conf")
}

fn run_pipewire_filter_supervisor(
    params: Arc<SharedAudioParams>,
    stop_flag: Arc<AtomicBool>,
    child_proc: Arc<Mutex<Option<Child>>>,
) {
    cleanup_stale_null_sinks();

    if !pipewire_filter_chain_available() {
        return;
    }

    let conf_path = conf_file_path();

    while !stop_flag.load(Ordering::Acquire) {
        let mut applied_eqs = read_all_track_eqs(&params);
        let mut last_epoch = params.params_epoch.load(Ordering::Acquire);
        let conf_txt = build_filter_chain_conf(&applied_eqs);
        if write_atomic_secure(&conf_path, &conf_txt).is_err() {
            thread::sleep(Duration::from_millis(500));
            continue;
        }

        let Ok(child) = Command::new("pipewire")
            .arg("-c")
            .arg(&conf_path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            thread::sleep(Duration::from_millis(800));
            continue;
        };

        if let Ok(mut guard) = child_proc.lock() {
            *guard = Some(child);
        }

        // Esperar hasta ~1.5s a que los 4 nodos aparezcan registrados en PipeWire
        let mut node_ids = BTreeMap::new();
        for _ in 0..15 {
            if stop_flag.load(Ordering::Acquire) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
            node_ids = find_pipewire_node_ids();
            if node_ids.len() == ChannelId::APP_ROUTABLE.len() {
                break;
            }
        }

        while !stop_flag.load(Ordering::Acquire) {
            // Verificar si el proceso pipewire sigue vivo
            let exited = child_proc
                .lock()
                .ok()
                .and_then(|mut g| g.as_mut().and_then(|c| c.try_wait().ok().flatten()))
                .is_some();
            if exited {
                break;
            }

            let cur_epoch = params.params_epoch.load(Ordering::Acquire);
            if cur_epoch != last_epoch {
                last_epoch = cur_epoch;
                let new_eqs = read_all_track_eqs(&params);

                let needs_restart = ChannelId::APP_ROUTABLE.iter().any(|ch| {
                    let prev = applied_eqs.get(ch).cloned().unwrap_or_default();
                    let next = new_eqs.get(ch).cloned().unwrap_or_default();
                    filter_kinds_changed(&prev, &next)
                });

                if needs_restart {
                    break;
                }

                if node_ids.len() < ChannelId::APP_ROUTABLE.len() {
                    node_ids = find_pipewire_node_ids();
                }

                for ch in ChannelId::APP_ROUTABLE {
                    let prev = applied_eqs.get(&ch).cloned().unwrap_or_default();
                    let next = new_eqs.get(&ch).cloned().unwrap_or_default();
                    if prev.bypass != next.bypass
                        || prev.current != next.current
                    {
                        if let Some(&nid) = node_ids.get(&ch) {
                            apply_eq_live_pw(nid, &next);
                        }
                    }
                }
                applied_eqs = new_eqs;
            }

            thread::sleep(Duration::from_millis(40));
        }

        if let Ok(mut guard) = child_proc.lock() {
            if let Some(mut c) = guard.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }

        if !stop_flag.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(100));
        }
    }
}
