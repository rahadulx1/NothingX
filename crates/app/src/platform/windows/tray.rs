//! The tray icon and its right-click menu.

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};

use super::shell::{accent_color, taskbar_is_dark};
use crate::app::from_any_thread;
use crate::art;
use crate::platform::{MenuCommand, TrayLook};
use crate::settings::{Settings, TrayBattery};

pub struct Tray {
    icon: TrayIcon,
    battery: Vec<(TrayBattery, CheckMenuItem)>,
    alerts: CheckMenuItem,
    accent: CheckMenuItem,
    autostart: CheckMenuItem,
    /// What is currently drawn: look, color, size.
    shown: Option<(TrayLook, [u8; 3], u32)>,
}

fn command(id: &MenuId) -> Option<MenuCommand> {
    Some(match id.0.as_str() {
        "open" => MenuCommand::Open,
        "alerts" => MenuCommand::Alerts,
        "accent" => MenuCommand::SystemAccent,
        "autostart" => MenuCommand::Autostart,
        "quit" => MenuCommand::Quit,
        other => MenuCommand::Battery(TrayBattery::ALL.iter().find(|(_, label)| *label == other)?.0),
    })
}

impl Tray {
    pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let check = |id: &str, label: &str| CheckMenuItem::with_id(id, label, true, false, None);
        let battery: Vec<_> = TrayBattery::ALL.iter().map(|(mode, label)| (*mode, check(label, label))).collect();
        let alerts = check("alerts", "Low Battery Alerts");
        let accent = check("accent", "Use Windows Accent Color");
        let autostart = check("autostart", "Start with Windows");

        let battery_menu = Submenu::new("Battery in Tray Icon", true);
        for (_, item) in &battery {
            battery_menu.append(item)?;
        }
        let menu = Menu::new();
        menu.append_items(&[
            &MenuItem::with_id("open", "Open Nothing X", true, None),
            &PredefinedMenuItem::separator(),
            &autostart,
            &battery_menu,
            &alerts,
            &accent,
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id("quit", "Quit Nothing X", true, None),
        ])?;

        MenuEvent::set_event_handler(Some(std::sync::Arc::new(|event: MenuEvent| {
            if let Some(command) = command(&event.id) {
                from_any_thread(move |app| app.on_menu(command));
            }
        })));
        TrayIconEvent::set_event_handler(Some(|event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                from_any_thread(|app| app.on_tray_click());
            }
        }));

        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("Nothing X")
            .build()?;
        Ok(Self { icon, battery, alerts, accent, autostart, shown: None })
    }

    pub fn update(&mut self, look: &TrayLook, settings: &Settings, autostart: bool) {
        for (mode, item) in &self.battery {
            item.set_checked(*mode == settings.tray_battery);
        }
        self.alerts.set_checked(settings.low_battery_alerts);
        self.accent.set_checked(settings.system_accent);
        self.autostart.set_checked(autostart);

        let dark = taskbar_is_dark();
        let color = if look.low {
            let accent = settings.system_accent.then(accent_color).flatten();
            accent.unwrap_or(if dark { [0xFF, 0x5A, 0x4D] } else { [0xD9, 0x2D, 0x20] })
        } else if dark {
            [255; 3]
        } else {
            [0x1B; 3]
        };
        // SAFETY: no pointers involved.
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as u32;
        let wanted = (look.clone(), color, size);
        if self.shown.as_ref() == Some(&wanted) {
            return;
        }
        let picture = Icon::from_rgba(art::tray_icon(size, look.glyph, color), size, size);
        let result = picture.map_err(|e| e.to_string()).and_then(|icon| {
            self.icon
                .set_icon(Some(icon))
                .and_then(|()| self.icon.set_tooltip(Some(&look.tooltip)))
                .map_err(|e| e.to_string())
        });
        match result {
            Ok(()) => self.shown = Some(wanted),
            Err(error) => crate::log(&format!("tray icon: {error}")),
        }
    }

    /// Center of the icon on screen; None while it's hidden in the overflow.
    pub fn anchor(&self) -> Option<(i32, i32)> {
        let rect = self.icon.rect()?;
        let center = |at: f64, size: u32| at as i32 + size as i32 / 2;
        Some((center(rect.position.x, rect.size.width), center(rect.position.y, rect.size.height)))
    }
}
