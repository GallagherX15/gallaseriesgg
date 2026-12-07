use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::Duration;

use crate::config::{AppConfig, ChannelId, ChannelState};

#[derive(Debug, Clone)]
pub struct AudioAppSession {
    #[allow(dead_code)]
    pub stream_id: u32,
    pub pid: u32,
    pub exe_name: String,
    pub display_name: String,
    pub volume: f32,
    pub muted: bool,
    pub peak: f32,
    pub is_active: bool,
    pub is_system_sounds: bool,
    pub device_name: String,
    #[allow(dead_code)]
    pub endpoint_id: String,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SessionUpdateFlags {
    pub master_vol_changed: bool,
    pub mic_vol_changed: bool,
    pub mic_device_changed: bool,
    pub routing_changed: bool,
    pub clear_default_overrides: bool,
}

#[derive(Debug, Clone)]
pub struct MixerDesiredState {
    pub channels: BTreeMap<ChannelId, ChannelState>,
    pub chat_mix: f32,
    pub app_assignments: BTreeMap<String, ChannelId>,
    pub mic_input_device: Option<String>,
    pub mic_output_device: Option<String>,
    pub master_dirty: bool,
    pub mic_dirty: bool,
    pub mic_device_dirty: bool,
    pub clear_default_overrides: bool,
    pub routing_generation: u64,
}

#[derive(Debug, Clone, Default)]
pub struct SessionSnapshot {
    pub sessions: Vec<AudioAppSession>,
    pub master_volume: f32,
    pub master_muted: bool,
    pub master_read_ok: bool,
    pub master_peak: f32,
    pub mic_endpoint_volume: f32,
    pub mic_endpoint_muted: bool,
    pub mic_endpoint_peak: f32,
    pub default_output_name: String,
    pub default_input_name: String,
    pub routing_supported: bool,
    pub routing_status: Option<String>,
    pub last_error: Option<String>,
}

pub struct WasapiSessionManager {
    desired: Arc<Mutex<MixerDesiredState>>,
    snapshot: Arc<Mutex<SessionSnapshot>>,
    running: Arc<AtomicBool>,
    wake_flag: Arc<AtomicBool>,
}

impl WasapiSessionManager {
    pub fn start(initial_cfg: &AppConfig) -> Self {
        let desired = Arc::new(Mutex::new(MixerDesiredState {
            channels: initial_cfg.channels.clone(),
            chat_mix: initial_cfg.chat_mix,
            app_assignments: initial_cfg.app_assignments.clone(),
            mic_input_device: initial_cfg.mic.input_device.clone(),
            mic_output_device: initial_cfg.mic.output_device.clone(),
            master_dirty: false,
            mic_dirty: false,
            mic_device_dirty: false,
            clear_default_overrides: false,
            routing_generation: 1,
        }));
        let snapshot = Arc::new(Mutex::new(SessionSnapshot {
            master_volume: initial_cfg.channel(ChannelId::Master).volume,
            master_muted: initial_cfg.channel(ChannelId::Master).muted,
            mic_endpoint_volume: initial_cfg.channel(ChannelId::Mic).volume,
            mic_endpoint_muted: initial_cfg.channel(ChannelId::Mic).muted,
            ..Default::default()
        }));
        let running = Arc::new(AtomicBool::new(true));
        let wake_flag = Arc::new(AtomicBool::new(true));

        let d_clone = Arc::clone(&desired);
        let s_clone = Arc::clone(&snapshot);
        let r_clone = Arc::clone(&running);
        let w_clone = Arc::clone(&wake_flag);

        thread::Builder::new()
            .name("galla-audio-sessions".to_string())
            .spawn(move || platform::session_worker_loop(d_clone, s_clone, r_clone, w_clone))
            .ok();

        Self {
            desired,
            snapshot,
            running,
            wake_flag,
        }
    }

    pub fn update_from_config(&self, cfg: &AppConfig, flags: SessionUpdateFlags) {
        if let Ok(mut d) = self.desired.lock() {
            d.channels = cfg.channels.clone();
            d.chat_mix = cfg.chat_mix;
            d.app_assignments = cfg.app_assignments.clone();
            d.mic_input_device = cfg.mic.input_device.clone();
            d.mic_output_device = cfg.mic.output_device.clone();
            if flags.master_vol_changed {
                d.master_dirty = true;
            }
            if flags.mic_vol_changed {
                d.mic_dirty = true;
            }
            if flags.mic_device_changed {
                d.mic_device_dirty = true;
            }
            if flags.clear_default_overrides {
                d.clear_default_overrides = true;
            }
            if flags.routing_changed || flags.clear_default_overrides {
                d.routing_generation = d.routing_generation.saturating_add(1);
            }
        }
        self.wake_flag.store(true, Ordering::Release);
    }

    pub fn snapshot(&self) -> SessionSnapshot {
        self.snapshot
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    }
}

impl Drop for WasapiSessionManager {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
    }
}

fn compute_effective_gain(
    desired: &MixerDesiredState,
    ch: ChannelId,
    on_default_endpoint: bool,
) -> (f32, bool) {
    let master = desired
        .channels
        .get(&ChannelId::Master)
        .cloned()
        .unwrap_or_default();
    let state = desired.channels.get(&ch).cloned().unwrap_or_default();
    let chatmix_factor = match ch {
        ChannelId::Game if desired.chat_mix > 0.0 => (1.0 - desired.chat_mix).clamp(0.0, 1.0),
        ChannelId::Chat if desired.chat_mix < 0.0 => (1.0 + desired.chat_mix).clamp(0.0, 1.0),
        _ => 1.0,
    };
    let master_scale = if on_default_endpoint {
        1.0
    } else {
        master.volume.clamp(0.0, 1.0)
    };
    let gain = (state.volume * chatmix_factor * master_scale).clamp(0.0, 1.0);
    let muted = state.muted || master.muted;
    (gain, muted)
}

fn pretty_app_name(exe: &str) -> String {
    let stem = exe.strip_suffix(".exe").unwrap_or(exe);
    let mut chars = stem.chars();
    match chars.next() {
        None => exe.to_string(),
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use windows::core::{IInspectable, IUnknown, Interface, GUID, HRESULT, HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Foundation::{CloseHandle, BOOL, S_OK};
    use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
    use windows::Win32::Media::Audio::{
        eCapture, eCommunications, eConsole, eMultimedia, eRender, AudioSessionStateActive,
        AudioSessionStateExpired, EDataFlow, ERole, IAudioSessionControl2, IAudioSessionManager2,
        IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::StructuredStorage::{
        PropVariantClear, PropVariantToStringAlloc,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, STGM_READ,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::System::WinRT::{RoGetActivationFactory, RoInitialize, RO_INIT_MULTITHREADED};

    const _: () = assert!(std::mem::size_of::<HSTRING>() == std::mem::size_of::<*mut c_void>());

    const CLSID_POLICY_CONFIG_CLIENT: GUID =
        GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const IID_POLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

    const IID_AUDIO_POLICY_21H2: GUID = GUID::from_u128(0xab3d4648_e242_459f_b02f_541c70306324);
    const IID_AUDIO_POLICY_DOWNLEVEL: GUID =
        GUID::from_u128(0x2a59116d_6c4f_45e0_a74f_707e3fef9258);

    struct RawComInterface {
        ptr: *mut *const usize,
    }

    impl RawComInterface {
        /// # Safety
        /// `self.ptr` must point to a live COM object whose vtable starts with `IUnknown`
        /// (`QueryInterface`, `AddRef`, `Release`).
        unsafe fn release_fn(&self) -> Option<unsafe extern "system" fn(*mut c_void) -> u32> {
            if self.ptr.is_null() {
                return None;
            }
            let vtbl = *self.ptr;
            if vtbl.is_null() {
                return None;
            }
            // SAFETY: Slot 2 of any valid COM vtable is `IUnknown::Release`.
            Some(std::mem::transmute::<
                usize,
                unsafe extern "system" fn(*mut c_void) -> u32,
            >(*vtbl.add(2)))
        }

        /// # Safety
        /// Caller must ensure `idx` is within the verified COM interface vtable layout.
        unsafe fn vtbl_slot(&self, idx: usize) -> Option<usize> {
            if self.ptr.is_null() {
                return None;
            }
            let vtbl = *self.ptr;
            if vtbl.is_null() {
                return None;
            }
            // SAFETY: `vtbl` is non-null and `idx` corresponds to the queried IID's vtable slot.
            let slot = *vtbl.add(idx);
            if slot == 0 {
                None
            } else {
                Some(slot)
            }
        }
    }

    impl Drop for RawComInterface {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                // SAFETY: `self.ptr` owns one COM refcount acquired via `QueryInterface`.
                unsafe {
                    if let Some(release) = self.release_fn() {
                        release(self.ptr as *mut c_void);
                    }
                }
            }
        }
    }

    struct PolicyConfigClient {
        com: RawComInterface,
    }

    impl PolicyConfigClient {
        unsafe fn new() -> Option<Self> {
            let unk: IUnknown =
                CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_INPROC_SERVER).ok()?;
            let mut raw: *mut c_void = std::ptr::null_mut();
            let hr = unk.query(&IID_POLICY_CONFIG, &mut raw);
            if hr.is_err() || raw.is_null() {
                return None;
            }
            Some(Self {
                com: RawComInterface {
                    ptr: raw as *mut *const usize,
                },
            })
        }

        unsafe fn set_default_endpoint(&self, endpoint_id: &str) -> Result<(), String> {
            type SetDefaultFn =
                unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT;
            let wide: Vec<u16> = endpoint_id.encode_utf16().chain(Some(0)).collect();
            let slot = self
                .com
                .vtbl_slot(13)
                .ok_or_else(|| "Vtable inválida en PolicyConfigClient".to_string())?;
            // SAFETY: Slot 13 on `IPolicyConfig` (IID_POLICY_CONFIG) is `SetDefaultEndpoint`.
            let func: SetDefaultFn = std::mem::transmute(slot);
            for role in [eConsole, eMultimedia, eCommunications] {
                let hr = func(
                    self.com.ptr as *mut c_void,
                    PCWSTR(wide.as_ptr()),
                    role,
                );
                if hr.is_err() {
                    return Err(format!("SetDefaultEndpoint falló: 0x{:08X}", hr.0 as u32));
                }
            }
            Ok(())
        }
    }

    struct AudioPolicyRouter {
        com: RawComInterface,
    }

    impl AudioPolicyRouter {
        unsafe fn new() -> Option<Self> {
            let class_id = HSTRING::from("Windows.Media.Internal.AudioPolicyConfig");
            let factory: IInspectable = RoGetActivationFactory(&class_id).ok()?;
            let mut raw: *mut c_void = std::ptr::null_mut();
            let mut hr = factory.query(&IID_AUDIO_POLICY_21H2, &mut raw);
            if hr.is_err() || raw.is_null() {
                hr = factory.query(&IID_AUDIO_POLICY_DOWNLEVEL, &mut raw);
            }
            if hr.is_err() || raw.is_null() {
                return None;
            }
            Some(Self {
                com: RawComInterface {
                    ptr: raw as *mut *const usize,
                },
            })
        }

        unsafe fn set_persisted_render_endpoint(
            &self,
            pid: u32,
            swd_device_id: Option<&str>,
        ) -> Result<(), i32> {
            type SetPersistedFn =
                unsafe extern "system" fn(*mut c_void, u32, u32, u32, *mut c_void) -> HRESULT;
            let Some(slot) = self.com.vtbl_slot(25) else {
                return Err(-1);
            };
            // SAFETY: Slot 25 on `IAudioPolicyConfigFactory` is `SetPersistedDefaultAudioEndpoint`.
            let func: SetPersistedFn = std::mem::transmute(slot);

            let hs_owned = swd_device_id.map(HSTRING::from);
            // SAFETY: `HSTRING` is layout-compatible with a raw `HSTRING` handle pointer (checked by const assert).
            let hs_raw: *mut c_void = match &hs_owned {
                Some(hs) => std::mem::transmute_copy(hs),
                None => std::ptr::null_mut(),
            };

            let mut primary_hr = S_OK;
            for role in [0_u32, 1_u32, 2_u32] {
                let hr = func(
                    self.com.ptr as *mut c_void,
                    pid,
                    eRender.0 as u32,
                    role,
                    hs_raw,
                );
                if role == 0 {
                    primary_hr = hr;
                }
            }
            if primary_hr.is_err() {
                Err(primary_hr.0)
            } else {
                Ok(())
            }
        }

        unsafe fn get_persisted_render_endpoint(&self, pid: u32) -> Option<String> {
            type GetPersistedFn =
                unsafe extern "system" fn(*mut c_void, u32, u32, u32, *mut HSTRING) -> HRESULT;
            let slot = self.com.vtbl_slot(26)?;
            // SAFETY: Slot 26 on `IAudioPolicyConfigFactory` is `GetPersistedDefaultAudioEndpoint`.
            let func: GetPersistedFn = std::mem::transmute(slot);
            let mut out_hs = HSTRING::new();
            let hr = func(
                self.com.ptr as *mut c_void,
                pid,
                eRender.0 as u32,
                0,
                &mut out_hs,
            );
            if hr.is_ok() && !out_hs.is_empty() {
                Some(out_hs.to_string())
            } else {
                None
            }
        }
    }

    struct EndpointEntry {
        id: String,
        name: String,
        device: IMMDevice,
    }

    #[derive(Default)]
    struct RouterState {
        applied_pid_targets: HashMap<u32, (u64, Option<String>)>,
        routed_pids: HashSet<u32>,
    }

    pub fn session_worker_loop(
        desired: Arc<Mutex<MixerDesiredState>>,
        snapshot: Arc<Mutex<SessionSnapshot>>,
        running: Arc<AtomicBool>,
        wake_flag: Arc<AtomicBool>,
    ) {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }

        let policy_client = unsafe { PolicyConfigClient::new() };
        let audio_router = unsafe { AudioPolicyRouter::new() };
        let mut pid_cache: HashMap<u32, String> = HashMap::new();
        let mut router_state = RouterState::default();

        while running.load(Ordering::Acquire) {
            let state = desired.lock().map(|mut d| {
                let copy = d.clone();
                d.master_dirty = false;
                d.mic_dirty = false;
                d.mic_device_dirty = false;
                d.clear_default_overrides = false;
                copy
            });

            if let Ok(st) = state {
                let snap = unsafe {
                    poll_and_apply_wasapi(
                        &st,
                        &mut pid_cache,
                        policy_client.as_ref(),
                        audio_router.as_ref(),
                        &mut router_state,
                    )
                };
                if let Ok(mut out) = snapshot.lock() {
                    *out = snap;
                }
            }

            for _ in 0..10 {
                if !running.load(Ordering::Acquire) {
                    break;
                }
                if wake_flag.swap(false, Ordering::AcqRel) {
                    break;
                }
                thread::sleep(Duration::from_millis(12));
            }
        }

        unsafe {
            CoUninitialize();
        }
    }

    fn format_swd_render_id(endpoint_id: &str) -> String {
        if endpoint_id.starts_with(r"\\?\") {
            endpoint_id.to_string()
        } else {
            format!(
                r"\\?\SWD#MMDEVAPI#{endpoint_id}#{{e6327cad-dcec-4949-ae8a-991e976a79d2}}"
            )
        }
    }

    unsafe fn read_device_friendly_name(dev: &IMMDevice) -> String {
        let Ok(store) = dev.OpenPropertyStore(STGM_READ) else {
            return String::new();
        };
        let Ok(mut prop) = store.GetValue(&PKEY_Device_FriendlyName) else {
            return String::new();
        };
        let name = if let Ok(pwstr) = PropVariantToStringAlloc(&prop) {
            let s = pwstr.to_string().unwrap_or_default();
            CoTaskMemFree(Some(pwstr.0 as *const _));
            s
        } else {
            String::new()
        };
        let _ = PropVariantClear(&mut prop);
        name
    }

    unsafe fn enumerate_endpoints(
        enumerator: &IMMDeviceEnumerator,
        flow: EDataFlow,
    ) -> Vec<EndpointEntry> {
        let mut list = Vec::new();
        let Ok(coll) = enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else {
            return list;
        };
        let count = coll.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(dev) = coll.Item(i) else {
                continue;
            };
            let id = read_pwstr(dev.GetId().ok());
            if id.is_empty() {
                continue;
            }
            let raw_name = read_device_friendly_name(&dev);
            let name = if raw_name.is_empty() {
                id.clone()
            } else {
                raw_name
            };
            list.push(EndpointEntry {
                id,
                name,
                device: dev,
            });
        }
        list
    }

    fn find_endpoint_by_name<'a>(
        endpoints: &'a [EndpointEntry],
        target_name: &str,
    ) -> Option<&'a EndpointEntry> {
        endpoints
            .iter()
            .find(|e| e.name == target_name)
            .or_else(|| {
                endpoints
                    .iter()
                    .find(|e| e.name.eq_ignore_ascii_case(target_name))
            })
    }

    unsafe fn poll_and_apply_wasapi(
        desired: &MixerDesiredState,
        pid_cache: &mut HashMap<u32, String>,
        policy_client: Option<&PolicyConfigClient>,
        audio_router: Option<&AudioPolicyRouter>,
        router_state: &mut RouterState,
    ) -> SessionSnapshot {
        let mut snap = SessionSnapshot {
            routing_supported: audio_router.is_some(),
            ..Default::default()
        };

        let enumerator: IMMDeviceEnumerator =
            match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) {
                Ok(e) => e,
                Err(e) => {
                    snap.last_error = Some(format!("WASAPI enumerator: {e}"));
                    return snap;
                }
            };

        let render_endpoints = enumerate_endpoints(&enumerator, eRender);
        let capture_endpoints = enumerate_endpoints(&enumerator, eCapture);

        // Si el usuario cambió el micrófono y NO usa Cable Virtual en salida limpia,
        // también fijarlo como entrada predeterminada de Windows
        if desired.mic_device_dirty && desired.mic_output_device.is_none() {
            if let Some(target_mic) = desired.mic_input_device.as_deref() {
                if let Some(ep) = find_endpoint_by_name(&capture_endpoints, target_mic) {
                    if let Some(pc) = policy_client {
                        let _ = pc.set_default_endpoint(&ep.id);
                    }
                }
            }
        }

        let default_render_dev = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok();
        let default_render_id = default_render_dev
            .as_ref()
            .map(|d| read_pwstr(d.GetId().ok()))
            .unwrap_or_default();
        if let Some(ep) = render_endpoints
            .iter()
            .find(|e| e.id.eq_ignore_ascii_case(&default_render_id))
        {
            snap.default_output_name = ep.name.clone();
        } else if let Some(d) = default_render_dev.as_ref() {
            snap.default_output_name = read_device_friendly_name(d);
        }

        let default_cap_dev = enumerator.GetDefaultAudioEndpoint(eCapture, eConsole).ok();
        let default_cap_id = default_cap_dev
            .as_ref()
            .map(|d| read_pwstr(d.GetId().ok()))
            .unwrap_or_default();
        if let Some(ep) = capture_endpoints
            .iter()
            .find(|e| e.id.eq_ignore_ascii_case(&default_cap_id))
        {
            snap.default_input_name = ep.name.clone();
        } else if let Some(d) = default_cap_dev.as_ref() {
            snap.default_input_name = read_device_friendly_name(d);
        }

        // Master siempre controla la mezcla/volumen general del endpoint predeterminado de Windows
        if let Some(render_dev) = default_render_dev.as_ref() {
            if let Ok(ep_vol) = render_dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                if desired.master_dirty {
                    if let Some(master) = desired.channels.get(&ChannelId::Master) {
                        let _ = ep_vol.SetMasterVolumeLevelScalar(
                            master.volume.clamp(0.0, 1.0),
                            std::ptr::null(),
                        );
                        let _ = ep_vol.SetMute(BOOL::from(master.muted), std::ptr::null());
                    }
                }
                if let Ok(v) = ep_vol.GetMasterVolumeLevelScalar() {
                    snap.master_volume = v;
                    snap.master_read_ok = true;
                } else {
                    snap.master_volume = 1.0;
                }
                snap.master_muted = ep_vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            }

            if let Ok(meter) = render_dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) {
                snap.master_peak = meter.GetPeakValue().unwrap_or(0.0);
            }
        }

        // Detectar si falta algún dispositivo elegido en alguna pista
        let mut missing_devices: Vec<String> = Vec::new();
        for ch in ChannelId::APP_ROUTABLE {
            if let Some(dev_name) = desired
                .channels
                .get(&ch)
                .and_then(|c| c.output_device.as_deref())
            {
                if find_endpoint_by_name(&render_endpoints, dev_name).is_none() {
                    missing_devices.push(format!("{}: {}", ch.label(), dev_name));
                }
            }
        }
        if !missing_devices.is_empty() {
            snap.routing_status = Some(format!(
                "Dispositivo no conectado ({})",
                missing_devices.join(", ")
            ));
        }

        // Enumerar sesiones de audio en TODOS los dispositivos de salida activos
        let mut agg: BTreeMap<(u32, String), AudioAppSession> = BTreeMap::new();
        let mut seen_pids: HashSet<u32> = HashSet::new();

        for ep in &render_endpoints {
            let Ok(mgr) = ep.device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(session_enum) = mgr.GetSessionEnumerator() else {
                continue;
            };
            let count = session_enum.GetCount().unwrap_or(0);

            for i in 0..count {
                let Ok(ctrl) = session_enum.GetSession(i) else {
                    continue;
                };
                let state = ctrl.GetState().unwrap_or(AudioSessionStateActive);
                if state == AudioSessionStateExpired {
                    continue;
                }

                let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                let is_sys = ctrl2.IsSystemSoundsSession() == S_OK;
                let pid = ctrl2.GetProcessId().unwrap_or(0);

                let exe_name = if is_sys || pid == 0 {
                    "sonidos del sistema".to_string()
                } else if let Some(cached) = pid_cache.get(&pid) {
                    cached.clone()
                } else {
                    let resolved = resolve_process_exe_name(pid)
                        .unwrap_or_else(|| format!("pid-{pid}.exe"));
                    pid_cache.insert(pid, resolved.clone());
                    resolved
                };

                let display_raw = read_pwstr(ctrl.GetDisplayName().ok());
                let display_name =
                    if !display_raw.is_empty() && !display_raw.starts_with('@') {
                        display_raw
                    } else {
                        pretty_app_name(&exe_name)
                    };

                let Ok(simple_vol) = ctrl.cast::<ISimpleAudioVolume>() else {
                    continue;
                };

                let mut current_vol = simple_vol.GetMasterVolume().unwrap_or(1.0);
                let mut current_muted =
                    simple_vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);

                let assigned_ch_opt = desired.app_assignments.get(&exe_name).copied();
                if let Some(assigned_ch) = assigned_ch_opt {
                    let on_default = ep.id.eq_ignore_ascii_case(&default_render_id);
                    let (target_vol, target_mute) =
                        compute_effective_gain(desired, assigned_ch, on_default);
                    if (current_vol - target_vol).abs() > 0.005
                        && simple_vol
                            .SetMasterVolume(target_vol, std::ptr::null())
                            .is_ok()
                    {
                        current_vol = target_vol;
                    }
                    if current_muted != target_mute
                        && simple_vol
                            .SetMute(BOOL::from(target_mute), std::ptr::null())
                            .is_ok()
                    {
                        current_muted = target_mute;
                    }
                }

                // Ruteo de dispositivo por pista (solo para procesos reales con PID > 0)
                if pid > 0 && !is_sys {
                    seen_pids.insert(pid);
                    if let Some(router) = audio_router {
                        let target_dev_name = assigned_ch_opt.and_then(|ch| {
                            desired
                                .channels
                                .get(&ch)
                                .and_then(|c| c.output_device.as_deref())
                        });

                        if let Some(target_name) = target_dev_name {
                            if let Some(target_ep) =
                                find_endpoint_by_name(&render_endpoints, target_name)
                            {
                                let wanted =
                                    (desired.routing_generation, Some(target_ep.id.clone()));
                                if router_state.applied_pid_targets.get(&pid) != Some(&wanted) {
                                    let swd = format_swd_render_id(&target_ep.id);
                                    if router
                                        .set_persisted_render_endpoint(pid, Some(&swd))
                                        .is_ok()
                                    {
                                        router_state.routed_pids.insert(pid);
                                    }
                                    router_state.applied_pid_targets.insert(pid, wanted);
                                }
                            }
                        } else {
                            let wanted = (desired.routing_generation, None);
                            let was_routed_by_us = router_state.routed_pids.contains(&pid);
                            let should_clear = (was_routed_by_us
                                || desired.clear_default_overrides)
                                && router_state.applied_pid_targets.get(&pid) != Some(&wanted);
                            if should_clear {
                                let has_override =
                                    was_routed_by_us || router.get_persisted_render_endpoint(pid).is_some();
                                if has_override {
                                    let _ = router.set_persisted_render_endpoint(pid, None);
                                }
                                router_state.routed_pids.remove(&pid);
                                router_state.applied_pid_targets.insert(pid, wanted);
                            }
                        }
                    }
                }

                let peak = ctrl
                    .cast::<IAudioMeterInformation>()
                    .ok()
                    .and_then(|m| m.GetPeakValue().ok())
                    .unwrap_or(0.0);

                let is_active = state == AudioSessionStateActive;
                let key = (pid, exe_name.clone());
                agg.entry(key)
                    .and_modify(|existing| {
                        let prefer_new = (is_active && !existing.is_active)
                            || (is_active == existing.is_active && peak > existing.peak);
                        if prefer_new {
                            existing.device_name = ep.name.clone();
                            existing.endpoint_id = ep.id.clone();
                            existing.volume = current_vol;
                            existing.muted = current_muted;
                        }
                        existing.peak = existing.peak.max(peak);
                        existing.is_active |= is_active;
                    })
                    .or_insert(AudioAppSession {
                        stream_id: 0,
                        pid,
                        exe_name,
                        display_name,
                        volume: current_vol,
                        muted: current_muted,
                        peak,
                        is_active,
                        is_system_sounds: is_sys,
                        device_name: ep.name.clone(),
                        endpoint_id: ep.id.clone(),
                    });
            }
        }

        // Limpiar PIDs que ya terminaron para evitar crecimiento sin cota
        router_state
            .applied_pid_targets
            .retain(|pid, _| seen_pids.contains(pid));
        router_state
            .routed_pids
            .retain(|pid| seen_pids.contains(pid));

        snap.sessions = agg.into_values().collect();
        snap.sessions.sort_by(|a, b| {
            b.is_active
                .cmp(&a.is_active)
                .then_with(|| a.exe_name.cmp(&b.exe_name))
        });

        // Endpoint objetivo para Micrófono (seleccionado manualmente o predeterminado)
        let mic_dev_ref: Option<&IMMDevice> = desired
            .mic_input_device
            .as_deref()
            .and_then(|name| find_endpoint_by_name(&capture_endpoints, name))
            .map(|e| &e.device)
            .or(default_cap_dev.as_ref());

        if let Some(cap_dev) = mic_dev_ref {
            if let Ok(ep_vol) = cap_dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                if desired.mic_dirty {
                    if let Some(mic) = desired.channels.get(&ChannelId::Mic) {
                        let _ = ep_vol.SetMasterVolumeLevelScalar(
                            mic.volume.clamp(0.0, 1.0),
                            std::ptr::null(),
                        );
                        let _ = ep_vol.SetMute(BOOL::from(mic.muted), std::ptr::null());
                    }
                }
                snap.mic_endpoint_volume = ep_vol.GetMasterVolumeLevelScalar().unwrap_or(1.0);
                snap.mic_endpoint_muted = ep_vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            }
            if let Ok(meter) = cap_dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) {
                snap.mic_endpoint_peak = meter.GetPeakValue().unwrap_or(0.0);
            }
        }

        if pid_cache.len() > 256 {
            pid_cache.clear();
        }

        snap
    }

    unsafe fn read_pwstr(ptr: Option<PWSTR>) -> String {
        let Some(p) = ptr else {
            return String::new();
        };
        if p.0.is_null() {
            return String::new();
        }
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }

    unsafe fn resolve_process_exe_name(pid: u32) -> Option<String> {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let res = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(handle);
        res.ok()?;
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        let file_name = full.rsplit(['\\', '/']).next()?.to_lowercase();
        Some(file_name)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn windows_policy_interfaces_activate() {
            unsafe {
                let _ = RoInitialize(RO_INIT_MULTITHREADED);
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                assert!(
                    PolicyConfigClient::new().is_some(),
                    "PolicyConfigClient should activate"
                );
                assert!(
                    AudioPolicyRouter::new().is_some(),
                    "AudioPolicyRouter should activate"
                );
                CoUninitialize();
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::process::Command;
    use std::time::Instant;

    struct PulseTopologyCache {
        sinks: HashMap<u32, String>,
        sources: HashMap<u32, String>,
        default_sink: String,
        default_source: String,
        last_refresh: Instant,
        last_routing_gen: u64,
    }

    impl PulseTopologyCache {
        fn new() -> Self {
            Self {
                sinks: HashMap::new(),
                sources: HashMap::new(),
                default_sink: String::new(),
                default_source: String::new(),
                last_refresh: Instant::now() - Duration::from_secs(10),
                last_routing_gen: 0,
            }
        }

        fn ensure_fresh(&mut self, force: bool, routing_gen: u64) {
            let needs_refresh = force
                || self.sinks.is_empty()
                || routing_gen != self.last_routing_gen
                || self.last_refresh.elapsed() >= Duration::from_millis(2000);
            if !needs_refresh {
                return;
            }
            self.sinks = list_pulse_nodes("sinks");
            self.sources = list_pulse_nodes("sources");
            let mut default_sink = run_pactl(&["get-default-sink"])
                .map(|s| s.trim().to_string())
                .filter(|s| {
                    !s.is_empty() && !s.starts_with(crate::audio::linux_dsp::VIRTUAL_SINK_PREFIX)
                })
                .unwrap_or_default();
            if default_sink.is_empty() {
                default_sink = self
                    .sinks
                    .values()
                    .find(|s| !s.starts_with(crate::audio::linux_dsp::VIRTUAL_SINK_PREFIX))
                    .cloned()
                    .unwrap_or_else(|| "@DEFAULT_SINK@".to_string());
            }
            self.default_sink = default_sink;
            self.default_source = run_pactl(&["get-default-source"])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "@DEFAULT_SOURCE@".to_string());
            self.last_refresh = Instant::now();
            self.last_routing_gen = routing_gen;
        }
    }

    pub fn session_worker_loop(
        desired: Arc<Mutex<MixerDesiredState>>,
        snapshot: Arc<Mutex<SessionSnapshot>>,
        running: Arc<AtomicBool>,
        wake_flag: Arc<AtomicBool>,
    ) {
        let mut applied_routes: HashMap<u32, (u64, Option<String>)> = HashMap::new();
        let mut managed_inputs: HashMap<u32, ChannelId> = HashMap::new();
        let mut topo_cache = PulseTopologyCache::new();
        let mut poll_counter: u64 = 0;

        while running.load(Ordering::Acquire) {
            let state = desired.lock().map(|mut d| {
                let copy = d.clone();
                d.master_dirty = false;
                d.mic_dirty = false;
                d.mic_device_dirty = false;
                d.clear_default_overrides = false;
                copy
            });

            if let Ok(st) = state {
                let force_topo = st.mic_device_dirty || st.clear_default_overrides;
                topo_cache.ensure_fresh(force_topo, st.routing_generation);
                let snap = poll_and_apply_pulse(
                    &st,
                    &mut topo_cache,
                    &mut applied_routes,
                    &mut managed_inputs,
                    poll_counter,
                );
                poll_counter = poll_counter.wrapping_add(1);
                if let Ok(mut out) = snapshot.lock() {
                    *out = snap;
                }
            }

            // Polling relajado (~450 ms) con despertar inmediato (<20 ms) ante cambios desde UI
            for _ in 0..22 {
                if !running.load(Ordering::Acquire) {
                    break;
                }
                if wake_flag.swap(false, Ordering::AcqRel) {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
    }

    fn run_pactl(args: &[&str]) -> Option<String> {
        let out = Command::new("pactl")
            .env("LC_ALL", "C")
            .args(args)
            .output()
            .ok()?;
        if out.status.success() {
            Some(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            None
        }
    }

    fn parse_first_pct(text: &str) -> Option<f32> {
        for tok in text.split_whitespace() {
            if let Some(num) = tok.strip_suffix('%') {
                if let Ok(pct) = num.parse::<f32>() {
                    return Some((pct / 100.0).clamp(0.0, 1.5));
                }
            }
        }
        None
    }

    fn list_pulse_nodes(kind: &str) -> HashMap<u32, String> {
        let mut map = HashMap::new();
        if let Some(raw) = run_pactl(&["list", "short", kind]) {
            for line in raw.lines() {
                let mut cols = line.split('\t');
                if let (Some(id_str), Some(name)) = (cols.next(), cols.next()) {
                    if let Ok(id) = id_str.trim().parse::<u32>() {
                        map.insert(id, name.trim().to_string());
                    }
                }
            }
        }
        map
    }

    fn is_generic_wrapper_binary(bin_lower: &str) -> bool {
        matches!(
            bin_lower,
            "qtwebengineprocess"
                | "electron"
                | "xdg-dbus-proxy"
                | "wine64-preloader"
                | "wine-preloader"
        )
    }

    fn poll_and_apply_pulse(
        desired: &MixerDesiredState,
        topo: &mut PulseTopologyCache,
        applied_routes: &mut HashMap<u32, (u64, Option<String>)>,
        managed_inputs: &mut HashMap<u32, ChannelId>,
        poll_counter: u64,
    ) -> SessionSnapshot {
        let mut snap = SessionSnapshot {
            routing_supported: true,
            ..Default::default()
        };

        let sinks = &topo.sinks;
        let sources = &topo.sources;

        if desired.mic_device_dirty && desired.mic_output_device.is_none() {
            if let Some(target_src) = desired.mic_input_device.as_deref() {
                if sources.values().any(|s| s == target_src) {
                    let _ = run_pactl(&["set-default-source", target_src]);
                }
            }
        }

        let default_sink = topo.default_sink.clone();
        snap.default_output_name = default_sink.clone();

        let default_source = topo.default_source.clone();
        snap.default_input_name = default_source.clone();

        let mut missing_devices: Vec<String> = Vec::new();
        for ch in ChannelId::APP_ROUTABLE {
            if let Some(dev_name) = desired
                .channels
                .get(&ch)
                .and_then(|c| c.output_device.as_deref())
            {
                if !sinks.values().any(|s| s == dev_name) {
                    missing_devices.push(format!("{}: {}", ch.label(), dev_name));
                }
            }
        }
        if !missing_devices.is_empty() {
            snap.routing_status = Some(format!(
                "Dispositivo no conectado ({}); usando predeterminado",
                missing_devices.join(", ")
            ));
        }

        let master_sink = default_sink.as_str();

        if desired.master_dirty {
            if let Some(master) = desired.channels.get(&ChannelId::Master) {
                let pct = format!("{}%", (master.volume.clamp(0.0, 1.0) * 100.0).round() as u32);
                let _ = run_pactl(&["set-sink-volume", master_sink, &pct]);
                let _ = run_pactl(&[
                    "set-sink-mute",
                    master_sink,
                    if master.muted { "1" } else { "0" },
                ]);
            }
        }
        if let Some(vol_out) = run_pactl(&["get-sink-volume", master_sink]) {
            if let Some(v) = parse_first_pct(&vol_out) {
                snap.master_volume = v.clamp(0.0, 1.0);
                snap.master_read_ok = true;
            } else {
                snap.master_volume = 1.0;
            }
        } else {
            snap.master_volume = 1.0;
            snap.last_error = Some("No se detectó pactl o dispositivo de salida".to_string());
            return snap;
        }
        if let Some(mute_out) = run_pactl(&["get-sink-mute", master_sink]) {
            let low = mute_out.to_lowercase();
            snap.master_muted = low.contains("yes") || low.contains("sí");
        }

        let mic_src = desired
            .mic_input_device
            .as_deref()
            .filter(|name| sources.values().any(|s| s == name))
            .unwrap_or(default_source.as_str());

        if desired.mic_dirty {
            if let Some(mic) = desired.channels.get(&ChannelId::Mic) {
                let pct = format!("{}%", (mic.volume.clamp(0.0, 1.0) * 100.0).round() as u32);
                let _ = run_pactl(&["set-source-volume", mic_src, &pct]);
                let _ = run_pactl(&[
                    "set-source-mute",
                    mic_src,
                    if mic.muted { "1" } else { "0" },
                ]);
            }
        }
        if let Some(vol_out) = run_pactl(&["get-source-volume", mic_src]) {
            snap.mic_endpoint_volume = parse_first_pct(&vol_out).unwrap_or(1.0).clamp(0.0, 1.0);
        }
        if let Some(mute_out) = run_pactl(&["get-source-mute", mic_src]) {
            let low = mute_out.to_lowercase();
            snap.mic_endpoint_muted = low.contains("yes") || low.contains("sí");
        }

        let mut seen_ids: HashSet<u32> = HashSet::new();

        if let Some(raw) = run_pactl(&["list", "sink-inputs"]) {
            let mut cur_id: Option<u32> = None;
            let mut cur_pid: u32 = 0;
            let mut cur_sink_id: Option<u32> = None;
            let mut cur_bin = String::new();
            let mut cur_app = String::new();
            let mut cur_node_name = String::new();
            let mut cur_vol: f32 = 1.0;
            let mut cur_muted = false;
            let mut cur_corked = false;

            let mut flush = |id: Option<u32>,
                             pid: u32,
                             sink_id: Option<u32>,
                             bin: &str,
                             app: &str,
                             node_name: &str,
                             vol: f32,
                             muted: bool,
                             corked: bool,
                             sessions: &mut Vec<AudioAppSession>| {
                let Some(sink_input_id) = id else { return };
                seen_ids.insert(sink_input_id);

                let device_name = sink_id
                    .and_then(|sid| sinks.get(&sid).cloned())
                    .unwrap_or_else(|| default_sink.clone());

                // Si este sink-input es la salida del filter-chain de una pista, moverla al dispositivo físico elegido.
                if let Some(ch) = crate::audio::linux_dsp::channel_from_playback_node(node_name) {
                    let configured = desired
                        .channels
                        .get(&ch)
                        .and_then(|c| c.output_device.as_deref())
                        .filter(|dev| sinks.values().any(|s| s == dev));
                    let target_sink = configured.unwrap_or(default_sink.as_str());
                    if target_sink != "@DEFAULT_SINK@" && device_name != target_sink {
                        let id_str = sink_input_id.to_string();
                        let _ = run_pactl(&["move-sink-input", &id_str, target_sink]);
                    }
                    return;
                }

                let app_low = app.to_lowercase();
                let bin_low = bin.to_lowercase();
                if app_low.contains("gallaseries")
                    || node_name.starts_with(crate::audio::linux_dsp::VIRTUAL_SINK_PREFIX)
                    || bin_low == "pacat"
                {
                    return;
                }

                let exe_name = if !bin_low.is_empty() && !is_generic_wrapper_binary(&bin_low) {
                    bin_low
                } else if !app_low.is_empty() {
                    app_low
                } else if !bin_low.is_empty() {
                    bin_low
                } else {
                    format!("stream-{sink_input_id}")
                };
                let display_name = if !app.is_empty() {
                    app.to_string()
                } else {
                    pretty_app_name(&exe_name)
                };

                let mut final_vol = vol;
                let mut final_muted = muted;

                let assigned =
                    AppConfig::resolve_app_assignment_in_map(&desired.app_assignments, &exe_name);
                if let Some(assigned_ch) = assigned {
                    managed_inputs.insert(sink_input_id, assigned_ch);

                    let ch_out_dev = desired
                        .channels
                        .get(&assigned_ch)
                        .and_then(|c| c.output_device.as_deref())
                        .filter(|dev| sinks.values().any(|s| s == dev));
                    let on_default =
                        ch_out_dev.is_none() || ch_out_dev == Some(default_sink.as_str());
                    let (target_vol, target_mute) =
                        compute_effective_gain(desired, assigned_ch, on_default);
                    if (final_vol - target_vol).abs() > 0.01 {
                        let id_str = sink_input_id.to_string();
                        let pct = format!("{}%", (target_vol * 100.0).round() as u32);
                        if run_pactl(&["set-sink-input-volume", &id_str, &pct]).is_some() {
                            final_vol = target_vol;
                        }
                    }
                    if final_muted != target_mute {
                        let id_str = sink_input_id.to_string();
                        if run_pactl(&[
                            "set-sink-input-mute",
                            &id_str,
                            if target_mute { "1" } else { "0" },
                        ])
                        .is_some()
                        {
                            final_muted = target_mute;
                        }
                    }

                    let virtual_target = crate::audio::linux_dsp::virtual_sink_name(assigned_ch)
                        .filter(|vs| sinks.values().any(|s| s == vs));

                    if let Some(target_sink) = virtual_target.or(ch_out_dev) {
                        let wanted = (desired.routing_generation, Some(target_sink.to_string()));
                        if device_name != target_sink
                            || applied_routes.get(&sink_input_id) != Some(&wanted)
                        {
                            let id_str = sink_input_id.to_string();
                            let _ = run_pactl(&["move-sink-input", &id_str, target_sink]);
                            applied_routes.insert(sink_input_id, wanted);
                        }
                    }
                } else if managed_inputs.remove(&sink_input_id).is_some() {
                    // La app pasó a "Sin asignar": restaurar volumen/mute y devolver al sink predeterminado.
                    let id_str = sink_input_id.to_string();
                    if final_muted && run_pactl(&["set-sink-input-mute", &id_str, "0"]).is_some() {
                        final_muted = false;
                    }
                    if (final_vol - 1.0).abs() > 0.01
                        && run_pactl(&["set-sink-input-volume", &id_str, "100%"]).is_some()
                    {
                        final_vol = 1.0;
                    }
                    if default_sink != "@DEFAULT_SINK@" && device_name != default_sink {
                        let _ = run_pactl(&["move-sink-input", &id_str, &default_sink]);
                    }
                    applied_routes.remove(&sink_input_id);
                }

                // En Linux sin monitor dedicado por stream, reflejar actividad modulada suavemente por volumen
                let activity_peak = if !corked && !final_muted && final_vol > 0.01 {
                    let phase = ((poll_counter.wrapping_add(sink_input_id as u64)) as f32) * 0.7;
                    let pulse = 0.42 + 0.16 * phase.sin().abs();
                    (pulse * final_vol).clamp(0.05, 0.92)
                } else {
                    0.0
                };

                sessions.push(AudioAppSession {
                    stream_id: sink_input_id,
                    pid,
                    exe_name,
                    display_name,
                    volume: final_vol.clamp(0.0, 1.0),
                    muted: final_muted,
                    peak: activity_peak,
                    is_active: !corked,
                    is_system_sounds: false,
                    device_name: device_name.clone(),
                    endpoint_id: device_name,
                });
            };

            for line in raw.lines() {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix("Sink Input #") {
                    flush(
                        cur_id,
                        cur_pid,
                        cur_sink_id,
                        &cur_bin,
                        &cur_app,
                        &cur_node_name,
                        cur_vol,
                        cur_muted,
                        cur_corked,
                        &mut snap.sessions,
                    );
                    cur_id = rest.trim().parse::<u32>().ok();
                    cur_pid = 0;
                    cur_sink_id = None;
                    cur_bin.clear();
                    cur_app.clear();
                    cur_node_name.clear();
                    cur_vol = 1.0;
                    cur_muted = false;
                    cur_corked = false;
                } else if let Some(v) = t.strip_prefix("Sink:") {
                    cur_sink_id = v.trim().parse::<u32>().ok();
                } else if let Some(v) = t.strip_prefix("Mute:") {
                    let low = v.trim().to_lowercase();
                    cur_muted = low == "yes" || low == "sí";
                } else if let Some(v) = t.strip_prefix("Corked:") {
                    let low = v.trim().to_lowercase();
                    cur_corked = low == "yes" || low == "sí";
                } else if t.starts_with("Volume:") {
                    if let Some(v) = parse_first_pct(t) {
                        cur_vol = v;
                    }
                } else if let Some(v) = t.strip_prefix("application.process.id = ") {
                    cur_pid = v.trim().trim_matches('"').parse::<u32>().unwrap_or(0);
                } else if let Some(v) = t.strip_prefix("application.process.binary = ") {
                    cur_bin = v.trim().trim_matches('"').to_string();
                } else if let Some(v) = t.strip_prefix("application.name = ") {
                    cur_app = v.trim().trim_matches('"').to_string();
                } else if let Some(v) = t.strip_prefix("node.name = ") {
                    cur_node_name = v.trim().trim_matches('"').to_string();
                }
            }
            flush(
                cur_id,
                cur_pid,
                cur_sink_id,
                &cur_bin,
                &cur_app,
                &cur_node_name,
                cur_vol,
                cur_muted,
                cur_corked,
                &mut snap.sessions,
            );
        }

        applied_routes.retain(|id, _| seen_ids.contains(id));
        managed_inputs.retain(|id, _| seen_ids.contains(id));

        snap
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
mod platform {
    use super::*;
    pub fn session_worker_loop(
        _desired: Arc<Mutex<MixerDesiredState>>,
        _snapshot: Arc<Mutex<SessionSnapshot>>,
        _running: Arc<AtomicBool>,
        _wake_flag: Arc<AtomicBool>,
    ) {
    }
}
