//! Preferences, kept as JSON in the user's app data folder.

use std::path::PathBuf;

use nothing_kit::{Battery, CustomEq};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrayBattery {
    #[default]
    IconOnly,
    Average,
    Lowest,
}

impl TrayBattery {
    pub const ALL: [(Self, &'static str); 3] =
        [(Self::IconOnly, "Icon only"), (Self::Average, "Average"), (Self::Lowest, "Lowest")];

    pub fn level(self, battery: &Battery) -> Option<u8> {
        let levels: Vec<u8> =
            [battery.left, battery.right, battery.single].into_iter().flatten().map(|b| b.level).collect();
        match self {
            Self::IconOnly => None,
            Self::Lowest => levels.iter().min().copied(),
            Self::Average => {
                let sum: usize = levels.iter().map(|l| usize::from(*l)).sum();
                sum.checked_div(levels.len()).map(|l| l as u8)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedEq {
    pub name: String,
    pub bass: i32,
    pub mid: i32,
    pub treble: i32,
}

impl SavedEq {
    pub fn bands(&self) -> CustomEq {
        CustomEq { bass: self.bass, mid: self.mid, treble: self.treble }.clamped()
    }

    fn set(&mut self, eq: CustomEq) {
        (self.bass, self.mid, self.treble) = (eq.bass, eq.mid, eq.treble);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub tray_battery: TrayBattery,
    pub low_battery_alerts: bool,
    pub system_accent: bool,
    pub saved_eqs: Vec<SavedEq>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tray_battery: TrayBattery::IconOnly,
            low_battery_alerts: true,
            system_accent: false,
            saved_eqs: Vec::new(),
            path: None,
        }
    }
}

impl Settings {
    /// Without a path nothing is saved (demo mode).
    pub fn load(path: Option<PathBuf>) -> Self {
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        let mut settings: Self = text.as_deref().and_then(|t| serde_json::from_str(t).ok()).unwrap_or_default();
        if let (Some(path), Some(text), true) = (&path, &text, settings == Self::default()) {
            // Unreadable file: keep a copy rather than overwrite it on the next change.
            if serde_json::from_str::<Self>(text).is_err() {
                let _ = std::fs::copy(path, path.with_extension("json.bad"));
            }
        }
        settings.path = path;
        settings
    }

    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            // Replace in one step so a crash can't leave half a file.
            let temp = path.with_extension("json.tmp");
            std::fs::write(&temp, serde_json::to_string_pretty(self)?)?;
            std::fs::rename(temp, path)
        };
        if let Err(error) = write() {
            crate::log(&format!("could not save settings: {error}"));
        }
    }

    /// Saving under an existing name replaces it.
    pub fn save_eq(&mut self, name: &str, eq: CustomEq) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        match self.saved_eqs.iter_mut().find(|s| s.name.to_lowercase() == name.to_lowercase()) {
            Some(saved) => saved.set(eq),
            None => {
                let mut saved = SavedEq { name: name.to_owned(), bass: 0, mid: 0, treble: 0 };
                saved.set(eq);
                self.saved_eqs.push(saved);
            }
        }
    }

    pub fn rename_eq(&mut self, index: usize, name: &str) {
        if let (Some(saved), false) = (self.saved_eqs.get_mut(index), name.trim().is_empty()) {
            saved.name = name.trim().to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nothing_kit::BatteryLevel;

    #[test]
    fn tray_level() {
        let b = |level| Some(BatteryLevel { level, charging: false });
        let battery = Battery { left: b(80), right: b(61), case: b(5), single: None };
        assert_eq!(TrayBattery::IconOnly.level(&battery), None);
        assert_eq!(TrayBattery::Average.level(&battery), Some(70));
        assert_eq!(TrayBattery::Lowest.level(&battery), Some(61));
        assert_eq!(TrayBattery::Average.level(&Battery::default()), None);
    }

    #[test]
    fn round_trip_and_bad_file() {
        let dir = std::env::temp_dir().join(format!("nothing-x-test-{}", std::process::id()));
        let path = dir.join("settings.json");
        let mut s = Settings::load(Some(path.clone()));
        assert!(s.low_battery_alerts);
        s.save_eq(" Gym ", CustomEq { bass: 5, mid: 0, treble: 1 });
        s.save_eq("gym", CustomEq { bass: 6, mid: 0, treble: 1 });
        s.save_eq("  ", CustomEq::default());
        s.tray_battery = TrayBattery::Lowest;
        s.save();
        let loaded = Settings::load(Some(path.clone()));
        assert_eq!(loaded, s);
        assert_eq!((loaded.saved_eqs.len(), loaded.saved_eqs[0].bass), (1, 6));

        std::fs::write(&path, "{ broken").unwrap();
        assert!(Settings::load(Some(path.clone())).saved_eqs.is_empty());
        assert!(path.with_extension("json.bad").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
