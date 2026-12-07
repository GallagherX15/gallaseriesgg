#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod autostart;
mod config;
mod dsp;
mod tray;
mod ui;

use egui::IconData;

use tray::{ensure_ico_asset, generate_app_icon_rgba};
use ui::app::GallaSeriesApp;

#[cfg(target_os = "windows")]
fn acquire_single_instance_or_focus() -> Option<windows::Win32::Foundation::HANDLE> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::{
        CreateMutexW, OpenEventW, SetEvent, EVENT_MODIFY_STATE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };

    let mutex_name: Vec<u16> = "Local\\GallaSeriesGG_SingleInstance\0"
        .encode_utf16()
        .collect();
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr())) }.ok()?;
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let ev_name: Vec<u16> = "Local\\GallaSeriesGG_ShowWindow\0".encode_utf16().collect();
        unsafe {
            if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(ev_name.as_ptr())) {
                let _ = SetEvent(ev);
                let _ = CloseHandle(ev);
            }
            let title: Vec<u16> = "GallaSeries GG\0".encode_utf16().collect();
            if let Ok(hwnd) = FindWindowW(None, PCWSTR(title.as_ptr())) {
                if !hwnd.0.is_null() {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    let _ = SetForegroundWindow(hwnd);
                }
            }
        }
        return None;
    }
    Some(handle)
}

#[cfg(target_os = "linux")]
pub fn linux_ipc_socket_path() -> std::path::PathBuf {
    if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR") {
        std::path::PathBuf::from(rt).join("gallaseriesgg.sock")
    } else {
        // Fallback seguro por usuario en /tmp para evitar colisiones/symlink entre usuarios
        let user = std::env::var("USER").unwrap_or_else(|_| "user".to_string());
        let safe_user: String = user
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .take(32)
            .collect();
        std::env::temp_dir().join(format!("gallaseriesgg-{safe_user}.sock"))
    }
}

#[cfg(target_os = "linux")]
fn acquire_single_instance_or_focus() -> Option<()> {
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    let sock_path = linux_ipc_socket_path();
    if let Ok(mut stream) = UnixStream::connect(&sock_path) {
        let _ = stream.write_all(b"SHOW\n");
        return None;
    }
    let _ = std::fs::remove_file(&sock_path);
    Some(())
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn acquire_single_instance_or_focus() -> Option<()> {
    Some(())
}

fn main() -> eframe::Result<()> {
    let Some(_instance_guard) = acquire_single_instance_or_focus() else {
        return Ok(());
    };

    let start_minimized = std::env::args().any(|a| a == "--minimized" || a == "--tray");
    autostart::sync_autostart_path_if_enabled();
    let _ = ensure_ico_asset();
    let (rgba, width, height) = generate_app_icon_rgba();

    let viewport = egui::ViewportBuilder::default()
        .with_title("GallaSeries GG")
        .with_app_id("gallaseriesgg")
        .with_decorations(false)
        .with_inner_size([1060.0, 725.0])
        .with_min_inner_size([740.0, 450.0])
        .with_visible(!start_minimized)
        .with_icon(IconData {
            rgba,
            width,
            height,
        });

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "GallaSeries GG",
        options,
        Box::new(move |cc| Ok(Box::new(GallaSeriesApp::new(cc, start_minimized)))),
    )
}
