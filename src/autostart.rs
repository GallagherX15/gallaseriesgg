#[cfg(target_os = "windows")]
mod imp {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, REG_VALUE_TYPE,
    };

    const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE_NAME: &str = "GallaSeriesGG";

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn is_autostart_enabled() -> bool {
        let subkey = to_wide_null(RUN_SUBKEY);
        let val_name = to_wide_null(VALUE_NAME);
        unsafe {
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                0,
                KEY_QUERY_VALUE,
                &mut hkey,
            ) != ERROR_SUCCESS
            {
                return false;
            }
            let mut data_type = REG_VALUE_TYPE::default();
            let mut size = 0_u32;
            let status = RegQueryValueExW(
                hkey,
                PCWSTR(val_name.as_ptr()),
                None,
                Some(&mut data_type),
                None,
                Some(&mut size),
            );
            let _ = RegCloseKey(hkey);
            status == ERROR_SUCCESS && size > 2
        }
    }

    pub fn set_autostart_enabled(enable: bool) -> Result<(), String> {
        let subkey = to_wide_null(RUN_SUBKEY);
        let val_name = to_wide_null(VALUE_NAME);

        unsafe {
            let mut hkey = HKEY::default();
            let open_res = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                0,
                KEY_SET_VALUE,
                &mut hkey,
            );
            if open_res != ERROR_SUCCESS {
                return Err(format!(
                    "No se pudo abrir la clave Run del registro: {:?}",
                    open_res
                ));
            }

            let res = if enable {
                let exe = std::env::current_exe()
                    .map_err(|e| format!("No se pudo obtener ruta del ejecutable: {e}"))?;
                let cmd = format!("\"{}\" --minimized", exe.display());
                let wide = to_wide_null(&cmd);
                let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
                let set_res =
                    RegSetValueExW(hkey, PCWSTR(val_name.as_ptr()), 0, REG_SZ, Some(bytes));
                if set_res == ERROR_SUCCESS {
                    Ok(())
                } else {
                    Err(format!("No se pudo guardar inicio automático: {:?}", set_res))
                }
            } else {
                let del_res = RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr()));
                if del_res == ERROR_SUCCESS || del_res == ERROR_FILE_NOT_FOUND {
                    Ok(())
                } else {
                    Err(format!("No se pudo quitar inicio automático: {:?}", del_res))
                }
            };

            let _ = RegCloseKey(hkey);
            res
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::fs;
    use std::path::PathBuf;

    use directories::BaseDirs;

    fn desktop_entry_path() -> PathBuf {
        if let Some(base) = BaseDirs::new() {
            base.config_dir()
                .join("autostart")
                .join("gallaseriesgg.desktop")
        } else {
            PathBuf::from(".config/autostart/gallaseriesgg.desktop")
        }
    }

    pub fn is_autostart_enabled() -> bool {
        desktop_entry_path().exists()
    }

    pub fn set_autostart_enabled(enable: bool) -> Result<(), String> {
        let path = desktop_entry_path();
        if enable {
            let exe = std::env::current_exe()
                .map_err(|e| format!("No se pudo obtener ruta del ejecutable: {e}"))?;
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("No se pudo crear ~/.config/autostart: {e}"))?;
            }
            let exe_raw = exe.to_string_lossy();
            // Escapar caracteres especiales según la especificación Desktop Entry (freedesktop.org)
            let mut exe_escaped = String::with_capacity(exe_raw.len() + 8);
            for ch in exe_raw.chars() {
                match ch {
                    '\\' | '"' | '`' | '$' => {
                        exe_escaped.push('\\');
                        exe_escaped.push(ch);
                    }
                    '%' => exe_escaped.push_str("%%"),
                    c if c.is_control() => {}
                    c => exe_escaped.push(c),
                }
            }
            let content = format!(
                "[Desktop Entry]\n\
                 Type=Application\n\
                 Name=GallaSeries GG\n\
                 Comment=Mezclador de audio, EQ y supresión de ruido RNNoise\n\
                 Exec=\"{exe_escaped}\" --minimized\n\
                 Icon=gallaseriesgg\n\
                 Terminal=false\n\
                 Categories=AudioVideo;Audio;Mixer;\n\
                 X-GNOME-Autostart-enabled=true\n",
            );
            crate::config::write_atomic_secure(&path, &content)
                .map_err(|e| format!("No se pudo escribir archivo autostart: {e}"))
        } else if path.exists() {
            fs::remove_file(&path)
                .map_err(|e| format!("No se pudo quitar archivo autostart: {e}"))
        } else {
            Ok(())
        }
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
mod imp {
    pub fn is_autostart_enabled() -> bool {
        false
    }
    pub fn set_autostart_enabled(_enable: bool) -> Result<(), String> {
        Ok(())
    }
}

pub use imp::{is_autostart_enabled, set_autostart_enabled};

pub fn sync_autostart_path_if_enabled() {
    if is_autostart_enabled() {
        let _ = set_autostart_enabled(true);
    }
}
