#[derive(Debug, Clone)]
pub struct AudioDeviceInfo {
    /// Identificador técnico del dispositivo (nombre WASAPI en Windows o nodo PipeWire/Pulse en Linux).
    pub name: String,
    /// Nombre legible para mostrar en la interfaz.
    pub label: String,
    pub is_default: bool,
    pub is_virtual_cable: bool,
}

#[derive(Debug, Clone, Default)]
pub struct DeviceList {
    pub inputs: Vec<AudioDeviceInfo>,
    pub outputs: Vec<AudioDeviceInfo>,
}

impl DeviceList {
    /// Devuelve la etiqueta legible asociada a `name`, o `name` si no se encuentra.
    pub fn display_label<'a>(&'a self, is_input: bool, name: &'a str) -> &'a str {
        let list = if is_input { &self.inputs } else { &self.outputs };
        list.iter()
            .find(|d| d.name == name)
            .map(|d| d.label.as_str())
            .unwrap_or(name)
    }
}

fn looks_virtual(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("cable")
        || lower.contains("vb-audio")
        || lower.contains("voicemeeter")
        || lower.contains("virtual")
        || lower.contains("sonar")
}

#[cfg(target_os = "windows")]
pub fn enumerate_devices() -> DeviceList {
    use windows::core::PWSTR;
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::Media::Audio::{
        eCapture, eConsole, eRender, EDataFlow, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
        DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::StructuredStorage::{
        PropVariantClear, PropVariantToStringAlloc,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_APARTMENTTHREADED, STGM_READ,
    };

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

    unsafe fn read_friendly_name(dev: &IMMDevice) -> String {
        let Ok(store) = dev.OpenPropertyStore(STGM_READ) else {
            return String::new();
        };
        let Ok(mut prop) = store.GetValue(&PKEY_Device_FriendlyName) else {
            return String::new();
        };
        let name = if let Ok(pwstr) = PropVariantToStringAlloc(&prop) {
            read_pwstr(Some(pwstr))
        } else {
            String::new()
        };
        let _ = PropVariantClear(&mut prop);
        name
    }

    unsafe fn collect_flow(
        enumerator: &IMMDeviceEnumerator,
        flow: EDataFlow,
    ) -> Vec<AudioDeviceInfo> {
        let default_id = enumerator
            .GetDefaultAudioEndpoint(flow, eConsole)
            .ok()
            .map(|d| read_pwstr(d.GetId().ok()))
            .unwrap_or_default();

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
            let name = read_friendly_name(&dev);
            if name.is_empty() {
                continue;
            }
            let is_default = !default_id.is_empty() && id.eq_ignore_ascii_case(&default_id);
            let is_virtual_cable = looks_virtual(&name);
            list.push(AudioDeviceInfo {
                label: name.clone(),
                name,
                is_default,
                is_virtual_cable,
            });
        }
        list
    }

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = hr == S_OK || hr == S_FALSE;
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return DeviceList::default();
        }

        let res = match CoCreateInstance::<_, IMMDeviceEnumerator>(
            &MMDeviceEnumerator,
            None,
            CLSCTX_ALL,
        ) {
            Ok(enumerator) => DeviceList {
                inputs: collect_flow(&enumerator, eCapture),
                outputs: collect_flow(&enumerator, eRender),
            },
            Err(_) => DeviceList::default(),
        };

        if should_uninit {
            CoUninitialize();
        }
        res
    }
}

#[cfg(not(target_os = "windows"))]
fn parse_pactl_devices(
    kind: &str,
    header_prefix: &str,
    default_name: &str,
    skip_monitors: bool,
) -> Vec<AudioDeviceInfo> {
    let Ok(out) = std::process::Command::new("pactl")
        .env("LC_ALL", "C")
        .args(["list", kind])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    let mut devices = Vec::new();
    let mut cur_name: Option<String> = None;
    let mut cur_desc: Option<String> = None;

    let flush = |name_opt: Option<String>,
                 desc_opt: Option<String>,
                 out_list: &mut Vec<AudioDeviceInfo>| {
        let Some(name) = name_opt else { return };
        if name.is_empty()
            || name.starts_with("gallaseries_")
            || (skip_monitors && name.ends_with(".monitor"))
        {
            return;
        }
        let label = desc_opt
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| name.clone());
        let is_default = !default_name.is_empty() && name == default_name;
        let is_virtual_cable = looks_virtual(&name) || looks_virtual(&label);
        out_list.push(AudioDeviceInfo {
            name,
            label,
            is_default,
            is_virtual_cable,
        });
    };

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with(header_prefix) {
            flush(cur_name.take(), cur_desc.take(), &mut devices);
        } else if let Some(val) = trimmed.strip_prefix("Name:") {
            cur_name = Some(val.trim().to_string());
        } else if let Some(val) = trimmed.strip_prefix("Description:") {
            cur_desc = Some(val.trim().to_string());
        }
    }
    flush(cur_name, cur_desc, &mut devices);

    // Mostrar el dispositivo predeterminado primero, luego orden alfabético por nombre legible.
    devices.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
    });
    devices
}

#[cfg(not(target_os = "windows"))]
fn enumerate_pulse_devices() -> Option<DeviceList> {
    let run_str = |args: &[&str]| -> String {
        std::process::Command::new("pactl")
            .env("LC_ALL", "C")
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    };

    let default_sink = run_str(&["get-default-sink"]);
    let default_source = run_str(&["get-default-source"]);

    let outputs = parse_pactl_devices("sinks", "Sink #", &default_sink, false);
    let inputs = parse_pactl_devices("sources", "Source #", &default_source, true);

    if outputs.is_empty() && inputs.is_empty() {
        None
    } else {
        Some(DeviceList { inputs, outputs })
    }
}

#[cfg(not(target_os = "windows"))]
pub fn enumerate_devices() -> DeviceList {
    if let Some(pulse_list) = enumerate_pulse_devices() {
        return pulse_list;
    }

    use cpal::traits::{DeviceTrait, HostTrait};

    let host = cpal::default_host();

    let default_in = host
        .default_input_device()
        .and_then(|d| d.name().ok());
    let default_out = host
        .default_output_device()
        .and_then(|d| d.name().ok());

    let mut inputs = Vec::new();
    if let Ok(devs) = host.input_devices() {
        for d in devs {
            if let Ok(name) = d.name() {
                let is_default = default_in.as_deref() == Some(name.as_str());
                let is_virtual_cable = looks_virtual(&name);
                inputs.push(AudioDeviceInfo {
                    label: name.clone(),
                    name,
                    is_default,
                    is_virtual_cable,
                });
            }
        }
    }

    let mut outputs = Vec::new();
    if let Ok(devs) = host.output_devices() {
        for d in devs {
            if let Ok(name) = d.name() {
                let is_default = default_out.as_deref() == Some(name.as_str());
                let is_virtual_cable = looks_virtual(&name);
                outputs.push(AudioDeviceInfo {
                    label: name.clone(),
                    name,
                    is_default,
                    is_virtual_cable,
                });
            }
        }
    }

    DeviceList { inputs, outputs }
}
