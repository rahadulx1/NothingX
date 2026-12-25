//! Stand-ins so the app runs with `--demo` while developing on macOS or Linux.
#![allow(clippy::unnecessary_wraps)]

use std::path::PathBuf;

use slint::winit_030::winit::window::{Window, WindowAttributes};
use slint::{PhysicalPosition, PhysicalSize};

use super::TrayLook;
use crate::link::{Events, Link};
use crate::log;
use crate::settings::Settings;

pub struct Tray;

impl Tray {
    pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self)
    }
    pub fn update(&mut self, _look: &TrayLook, _settings: &Settings, _autostart: bool) {}
    pub fn anchor(&self) -> Option<(i32, i32)> {
        None
    }
}

pub fn start_link(_events: Events) -> Result<Box<dyn Link>, Box<dyn std::error::Error>> {
    Err("Bluetooth is only supported on Windows; use --demo".into())
}

pub fn claim_single_instance(_on_second_launch: fn()) -> bool {
    true
}

pub fn data_dir() -> Option<PathBuf> {
    None
}

pub fn window_attributes(attributes: WindowAttributes) -> WindowAttributes {
    attributes
}

pub fn style_window(_window: &Window) {}

pub fn panel_spot(_anchor: Option<(i32, i32)>, _w: f32, _h: f32) -> Option<(PhysicalPosition, PhysicalSize)> {
    None
}

pub fn dark_mode() -> bool {
    true
}

pub fn accent_color() -> Option<[u8; 3]> {
    None
}

pub fn autostart_enabled() -> bool {
    false
}

pub fn set_autostart(_on: bool) {}

pub fn notify(title: &str, body: &str) {
    log(&format!("notification: {title}: {body}"));
}

pub fn show_error(text: &str) {
    eprintln!("{text}");
}

pub fn copy(text: &str) {
    log(&format!("copy: {text}"));
}

pub fn open_bluetooth_settings() {
    log("open Bluetooth settings");
}
