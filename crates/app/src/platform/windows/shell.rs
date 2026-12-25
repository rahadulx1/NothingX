//! Theme, autostart, single instance, notifications and window placement.

use std::path::PathBuf;

use slint::winit_030::winit::platform::windows::{CornerPreference, WindowAttributesExtWindows, WindowExtWindows};
use slint::winit_030::winit::window::{Window, WindowAttributes};
use slint::{PhysicalPosition, PhysicalSize};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

use crate::log;

const THEME_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: PCWSTR = w!("NothingX");
const APP_ID: PCWSTR = w!("NothingX.Tray");
/// Gap between the panel and the screen edges, in logical pixels.
const MARGIN: f32 = 12.0;

pub fn data_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("NothingX"))
}

// MARK: Registry

fn read_u32(key: PCWSTR, value: PCWSTR) -> Option<u32> {
    let mut data = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the buffer is 4 bytes, as `size` says.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            value,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut data).cast()),
            Some(&mut size),
        )
    };
    status.is_ok().then_some(data)
}

fn write_text(key: PCWSTR, value: PCWSTR, text: &str) -> windows::core::Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the pointer and byte length describe `wide`.
    unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, key, value, REG_SZ.0, Some(wide.as_ptr().cast()), wide.len() as u32 * 2)
    }
    .ok()
}

pub fn dark_mode() -> bool {
    read_u32(THEME_KEY, w!("AppsUseLightTheme")) == Some(0)
}

pub fn taskbar_is_dark() -> bool {
    // Windows 10 before 1903 has no such value and always has a dark taskbar.
    read_u32(THEME_KEY, w!("SystemUsesLightTheme")) != Some(1)
}

pub fn accent_color() -> Option<[u8; 3]> {
    let [r, g, b, _] = read_u32(w!(r"Software\Microsoft\Windows\DWM"), w!("AccentColor"))?.to_le_bytes();
    Some([r, g, b])
}

// MARK: Start with Windows

pub fn autostart_enabled() -> bool {
    // SAFETY: only asks whether the value exists.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE, RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

pub fn set_autostart(on: bool) {
    let result = if on {
        std::env::current_exe()
            .map_err(windows::core::Error::from)
            .and_then(|exe| write_text(RUN_KEY, RUN_VALUE, &format!("\"{}\" --background", exe.display())))
    } else {
        // SAFETY: plain registry call with static strings.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE) }.ok()
    };
    if let Err(error) = result {
        log(&format!("could not change Start with Windows: {error}"));
    }
}

// MARK: Single instance

/// False when another copy is running; that copy is told to open its panel.
pub fn claim_single_instance(on_second_launch: fn()) -> bool {
    // SAFETY: the handle is valid and stays open until the process ends.
    unsafe {
        let Ok(event) = CreateEventW(None, false, false, w!(r"Local\NothingX.Open")) else { return true };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // Let the running copy take focus.
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = SetEvent(event);
            return false;
        }
        let event = event.0 as usize;
        std::thread::spawn(move || {
            while WaitForSingleObject(HANDLE(event as _), INFINITE) == WAIT_OBJECT_0 {
                on_second_launch();
            }
        });
    }
    true
}

// MARK: Notifications and shell

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn notify(title: &str, body: &str) {
    let lines: String =
        std::iter::once(title).chain(body.lines()).map(|l| format!("<text>{}</text>", escape(l))).collect();
    let xml = format!(r#"<toast><visual><binding template="ToastGeneric">{lines}</binding></visual></toast>"#);
    let show = || -> windows::core::Result<()> {
        // Apps without an installer register their name here to be allowed to notify.
        write_text(w!(r"Software\Classes\AppUserModelId\NothingX.Tray"), w!("DisplayName"), "Nothing X")?;
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        // A newer alert replaces the older one.
        toast.SetTag(&HSTRING::from("low-battery"))?;
        // SAFETY: APP_ID is a static string.
        let id = HSTRING::from(unsafe { APP_ID.to_string() }.unwrap_or_default());
        ToastNotificationManager::CreateToastNotifierWithId(&id)?.Show(&toast)
    };
    if let Err(error) = show() {
        log(&format!("could not notify: {error}"));
    }
}

pub fn show_error(text: &str) {
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Nothing X"), MB_OK | MB_ICONERROR) };
}

pub fn open_bluetooth_settings() {
    // SAFETY: static strings only.
    unsafe { ShellExecuteW(None, w!("open"), w!("ms-settings:bluetooth"), None, None, SW_SHOWNORMAL) };
}

pub fn copy(text: &str) {
    use std::io::Write;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    // The values are plain ASCII (firmware, serial, address), which clip.exe handles.
    let run = || -> std::io::Result<()> {
        let mut clip = Command::new("clip").stdin(Stdio::piped()).creation_flags(CREATE_NO_WINDOW.0).spawn()?;
        clip.stdin.take().map_or(Ok(()), |mut stdin| stdin.write_all(text.as_bytes()))?;
        clip.wait().map(|_| ())
    };
    if let Err(error) = run() {
        log(&format!("could not copy: {error}"));
    }
}

// MARK: Panel window

pub fn window_attributes(attributes: WindowAttributes) -> WindowAttributes {
    attributes.with_skip_taskbar(true).with_corner_preference(CornerPreference::Round).with_undecorated_shadow(true)
}

pub fn style_window(window: &Window) {
    window.set_skip_taskbar(true);
    window.focus_window();
}

/// Where the panel goes, in physical pixels: beside the tray icon (or the
/// bottom right corner), inside the work area of that screen.
pub fn panel_spot(anchor: Option<(i32, i32)>, width: f32, height: f32) -> Option<(PhysicalPosition, PhysicalSize)> {
    let point = anchor.map_or(POINT::default(), |(x, y)| POINT { x, y });
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut dpi, mut dpi_y) = (96, 96);
    // SAFETY: `info` has its size set; the DPI pointers are valid.
    unsafe {
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTOPRIMARY);
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
    }
    let area = info.rcWork;
    Some(place(anchor, [area.left, area.top, area.right, area.bottom], dpi as f32 / 96.0, width, height))
}

fn place(
    anchor: Option<(i32, i32)>,
    [left, top, right, bottom]: [i32; 4],
    scale: f32,
    width: f32,
    height: f32,
) -> (PhysicalPosition, PhysicalSize) {
    let margin = (MARGIN * scale) as i32;
    let w = (width * scale).round() as i32;
    let h = ((height * scale).round() as i32).min(bottom - top - 2 * margin).max(1);
    let (ax, ay) = anchor.unwrap_or((right, bottom));
    let x = (ax - w / 2).min(right - w - margin).max(left + margin);
    let y = if ay < (top + bottom) / 2 { top + margin } else { bottom - h - margin };
    (PhysicalPosition::new(x, y), PhysicalSize::new(w as u32, h as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement() {
        // Taskbar at the bottom, 100 %.
        let screen = [0, 0, 1920, 1032];
        let (p, s) = place(Some((1700, 1056)), screen, 1.0, 330.0, 500.0);
        assert_eq!((p.x, p.y, s.width, s.height), (1535, 520, 330, 500));
        // Too tall for the screen, 200 %: kept inside.
        let (p, s) = place(None, screen, 2.0, 330.0, 900.0);
        assert_eq!((p.x, p.y, s.height), (1236, 24, 984));
        // Taskbar at the top.
        assert_eq!(place(Some((1700, 10)), [0, 48, 1920, 1080], 1.0, 330.0, 500.0).0.y, 60);
    }

    #[test]
    fn theme_and_notification_calls_do_not_fail() {
        dark_mode();
        taskbar_is_dark();
        autostart_enabled();
        assert_eq!(escape("A & <B>"), "A &amp; &lt;B&gt;");
    }
}
