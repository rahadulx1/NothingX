//! Decides when a battery level deserves an alert. Each part alerts once at
//! 20% and once at 10%. It re-arms after charging, or once the level is back
//! 5+ points above the last alert, so a hovering battery never repeats.

use crate::codec::{Battery, BatteryLevel};

const THRESHOLDS: [u8; 2] = [10, 20];
const REARM_MARGIN: u8 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryPart {
    Left,
    Right,
    Case,
    Single,
}

impl BatteryPart {
    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Left earbud",
            Self::Right => "Right earbud",
            Self::Case => "Case",
            Self::Single => "Battery",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LowBatteryAlert {
    pub part: BatteryPart,
    pub level: u8,
    pub threshold: u8,
}

#[derive(Default)]
pub struct LowBatteryTracker {
    /// Lowest threshold already alerted, by part.
    alerted: [Option<u8>; 4],
}

impl LowBatteryTracker {
    /// Feed the latest report; returns the alerts it triggers.
    pub fn update(&mut self, battery: &Battery) -> Vec<LowBatteryAlert> {
        [
            (BatteryPart::Left, battery.left),
            (BatteryPart::Right, battery.right),
            (BatteryPart::Case, battery.case),
            (BatteryPart::Single, battery.single),
        ]
        .into_iter()
        .filter_map(|(part, level)| self.update_part(part, level?))
        .collect()
    }

    fn update_part(&mut self, part: BatteryPart, info: BatteryLevel) -> Option<LowBatteryAlert> {
        let alerted = &mut self.alerted[part as usize];
        if info.charging || alerted.is_some_and(|last| info.level >= last + REARM_MARGIN) {
            *alerted = None;
        }
        if info.charging {
            return None;
        }
        let threshold = THRESHOLDS.into_iter().find(|t| info.level <= *t)?;
        if alerted.is_some_and(|last| threshold >= last) {
            return None;
        }
        *alerted = Some(threshold);
        Some(LowBatteryAlert { part, level: info.level, threshold })
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}
