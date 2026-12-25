//! Copies device state and settings into the UI's properties.

use std::collections::HashMap;

use nothing_kit::*;
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString};

use crate::link::Paired;
use crate::settings::{Settings, TrayBattery};
use crate::{
    art, BatteryCell, Choice, DualRow, GestureRow, Link, PairedRow, Panel, SavedRow, State, TipState, ToggleTile,
};

/// Gesture choices are identified by action code; this one stands for Noise Control.
pub const NOISE_CONTROL_ID: i32 = 255;

/// Pictures that are only redrawn when their value changes.
#[derive(Default)]
pub struct Pictures {
    arcs: HashMap<u8, Image>,
    curve: Option<(CustomEq, Image, Image)>,
}

/// Replaces a list only when it changed, so rows aren't rebuilt under the pointer.
macro_rules! set_list {
    ($ui:expr, $get:ident, $set:ident, $rows:expr) => {{
        let rows = $rows;
        if !$ui.$get().iter().eq(rows.iter().cloned()) {
            $ui.$set(ModelRc::from(rows.as_slice()));
        }
    }};
}

fn choice(id: i32, label: &str) -> Choice {
    Choice { id, label: label.into(), icon: Image::default() }
}

fn tile(supported: bool, setting: Setting<bool>) -> ToggleTile {
    ToggleTile { supported, known: setting.value.is_some(), on: setting.value == Some(true), pending: setting.pending }
}

pub fn choice_id(choice: GestureChoice) -> i32 {
    match choice {
        GestureChoice::Action(code) => code.into(),
        GestureChoice::NoiseControl => NOISE_CONTROL_ID,
    }
}

pub fn ring_id(ringing: Option<RingTarget>) -> i32 {
    match ringing {
        None => 0,
        Some(RingTarget::Left) => 1,
        Some(RingTarget::Right) => 2,
        Some(RingTarget::All) => 3,
    }
}

pub struct Extras<'a> {
    pub settings: &'a Settings,
    pub paired: &'a [Paired],
    pub linking: Option<&'a str>,
    pub autostart: bool,
    /// Seconds since the ear tip test started.
    pub ear_tip_elapsed: f32,
}

pub fn update(panel: &Panel, s: &DeviceState, extras: &Extras, pictures: &mut Pictures) {
    let ui = panel.global::<State>();
    let caps = &s.capabilities;

    ui.set_link(match (s.connected, &s.connecting) {
        (true, _) => Link::Connected,
        (_, Some(_)) => Link::Connecting,
        _ => Link::Disconnected,
    });
    ui.set_device_name(if s.connected { &s.name } else { s.connecting.as_deref().unwrap_or("") }.into());
    ui.set_recognized(s.recognized);
    let paired: Vec<PairedRow> = extras
        .paired
        .iter()
        .map(|p| PairedRow {
            name: p.name.as_str().into(),
            address: p.address.as_str().into(),
            linking: extras.linking == Some(p.address.as_str()),
        })
        .collect();
    set_list!(ui, get_paired, set_paired, paired);

    // Battery
    ui.set_headphones(caps.ring == RingStyle::Headphone && s.battery.left.is_none() && s.battery.right.is_none());
    ui.set_has_sides(caps.ring == RingStyle::Buds);
    let mut cell = |info: Option<BatteryLevel>| match info {
        Some(info) => BatteryCell {
            level: info.level.into(),
            charging: info.charging,
            low: info.is_low(),
            arc: pictures.arcs.entry(info.level).or_insert_with(|| art::battery_arc(info.level)).clone(),
        },
        None => BatteryCell { level: -1, ..Default::default() },
    };
    ui.set_left(cell(s.battery.left));
    ui.set_right(cell(s.battery.right));
    ui.set_case(cell(s.battery.case));
    ui.set_single(cell(s.battery.single));

    // Noise control
    ui.set_noise_mode(match s.noise.value {
        Some(Noise::Anc(_)) => 0,
        Some(Noise::Transparency) => 1,
        Some(Noise::Off) => 2,
        None => -1,
    });
    ui.set_transparency(caps.transparency);
    let strengths: Vec<Choice> = caps.strengths.iter().map(|s| choice(*s as i32, s.label())).collect();
    set_list!(ui, get_strengths, set_strengths, strengths);
    ui.set_strength(match s.noise.value {
        Some(Noise::Anc(strength)) => strength as i32,
        _ => -1,
    });
    ui.set_noise_pending(s.noise.pending);

    // Bass
    ui.set_bass_levels(caps.bass_levels().into());
    ui.set_bass_known(s.bass.value.is_some());
    ui.set_bass_on(s.bass.value.is_some_and(|b| b.enabled));
    ui.set_bass_level(s.bass.value.map_or(1, |b| b.level.into()));
    ui.set_bass_pending(s.bass.pending);

    // Quick settings
    ui.set_in_ear(tile(caps.in_ear, s.toggle(Toggle::InEar)));
    ui.set_low_latency(tile(caps.low_latency, s.toggle(Toggle::LowLatency)));
    ui.set_personal_sound(tile(caps.personal_sound.is_some(), s.toggle(Toggle::PersonalSound)));
    let spatial = Setting { value: s.spatial.value.map(|m| m != SpatialMode::Off), pending: s.spatial.pending };
    ui.set_spatial(tile(!caps.spatial.is_empty(), spatial));
    ui.set_spatial_label(s.spatial.value.map_or("—", SpatialMode::label).into());
    let modes: Vec<Choice> = caps.spatial.iter().map(|m| choice(*m as i32, m.label())).collect();
    set_list!(ui, get_spatial_modes, set_spatial_modes, modes);
    ui.set_spatial_mode(s.spatial.value.map_or(-1, |m| m as i32));
    ui.set_ringing(ring_id(s.ringing));
    ui.set_firmware(s.firmware.as_deref().unwrap_or("").into());
    ui.set_serial(s.serial.as_deref().unwrap_or("").into());
    ui.set_address(s.address.as_str().into());

    let dual = &s.dual;
    let connected = dual.connected_count();
    ui.set_dual(tile(caps.dual, dual.enabled));
    ui.set_dual_label(match dual.enabled {
        Setting { pending: true, .. } if caps.dual_restarts => "Restarting buds…".into(),
        Setting { value: Some(true), .. } => format!("{connected} connected").into(),
        Setting { value: Some(false), .. } => "Off".into(),
        _ => SharedString::from("—"),
    });
    ui.set_dual_count(format!("{connected} of {} connected", DualState::MAX_CONNECTED).into());
    let devices: Vec<DualRow> = dual.devices.iter().map(|d| dual_row(d, dual)).collect();
    set_list!(ui, get_dual_devices, set_dual_devices, devices);

    let mut summary = Vec::new();
    if s.toggle(Toggle::LowLatency).value == Some(true) {
        summary.push("Low Latency");
    }
    if spatial.value == Some(true) {
        summary.push("Spatial");
    }
    if dual.enabled.value == Some(true) {
        summary.push("Dual");
    }
    ui.set_quick_summary(summary.join(" · ").into());

    // Equalizer
    let presets: Vec<Choice> = caps.eq.presets.iter().map(|p| choice(p.id.into(), p.label)).collect();
    set_list!(ui, get_eq_presets, set_eq_presets, presets);
    ui.set_eq_preset(s.eq_preset.value.map_or(-1, i32::from));
    let preset = caps.eq.presets.iter().find(|p| Some(p.id) == s.eq_preset.value);
    ui.set_eq_label(preset.map_or("", |p| p.label).into());
    ui.set_eq_pending(s.eq_preset.pending);
    let is_custom = caps.eq.custom_id.is_some() && caps.eq.custom_id == s.eq_preset.value;
    ui.set_eq_has_custom(caps.eq.custom_id.is_some());
    ui.set_eq_custom(is_custom);
    let bands = s.custom_eq.unwrap_or_default();
    ui.set_bass(bands.bass);
    ui.set_mid(bands.mid);
    ui.set_treble(bands.treble);
    if pictures.curve.as_ref().is_none_or(|(eq, ..)| *eq != bands) {
        let (line, fill) = art::eq_curve(bands);
        ui.set_curve_line(line.clone());
        ui.set_curve_fill(fill.clone());
        pictures.curve = Some((bands, line, fill));
    }
    let signed = |v: i32| if v > 0 { format!("+{v}") } else { v.to_string().replace('-', "−") };
    let saved: Vec<SavedRow> = extras
        .settings
        .saved_eqs
        .iter()
        .map(|e| SavedRow {
            name: e.name.as_str().into(),
            summary: format!("B{} M{} T{}", signed(e.bass), signed(e.mid), signed(e.treble)).into(),
            selected: is_custom && e.bands() == bands,
        })
        .collect();
    set_list!(ui, get_saved, set_saved, saved);

    // Gestures
    ui.set_has_gestures(!caps.gestures.is_empty());
    let side = if ui.get_side() == 0 { Side::Left } else { Side::Right };
    let gestures: Vec<GestureRow> = caps.gestures.iter().map(|slot| gesture_row(slot, side, &s.gestures)).collect();
    // Compared by content: the nested option lists are new models every time.
    let same = |a: &GestureRow, b: &GestureRow| {
        let key = |r: &GestureRow| (r.kind, r.choice, r.pending, r.known, r.anc, r.transparency, r.off);
        key(a) == key(b)
    };
    let old: Vec<GestureRow> = ui.get_gestures().iter().collect();
    if old.len() != gestures.len() || !old.iter().zip(&gestures).all(|(a, b)| same(a, b)) {
        ui.set_gestures(ModelRc::from(gestures.as_slice()));
    }

    // Ear tip test
    ui.set_ear_tip_supported(caps.ear_tip_test);
    ui.set_ear_tip(match s.ear_tip {
        EarTipTest::Idle => TipState::Idle,
        EarTipTest::Running => TipState::Running,
        EarTipTest::Finished(..) => TipState::Finished,
        EarTipTest::Failed => TipState::Failed,
    });
    if let EarTipTest::Finished(left, right) = s.ear_tip {
        ui.set_ear_tip_left(left as i32);
        ui.set_ear_tip_right(right as i32);
    }
    const TONE_SECONDS: f32 = 5.0;
    ui.set_ear_tip_progress((extras.ear_tip_elapsed / TONE_SECONDS).min(1.0));
    let left = (TONE_SECONDS - extras.ear_tip_elapsed).ceil() as i32;
    ui.set_ear_tip_status(match left {
        ..=0 => "Checking the seal…".into(),
        1 => "Keep still. About 1 second left.".into(),
        n => format!("Keep still. About {n} seconds left.").into(),
    });

    // Preferences
    ui.set_tray_battery(
        TrayBattery::ALL.iter().position(|(m, _)| *m == extras.settings.tray_battery).unwrap_or(0) as i32
    );
    ui.set_alerts(extras.settings.low_battery_alerts);
    ui.set_system_accent(extras.settings.system_accent);
    ui.set_autostart(extras.autostart);
}

fn gesture_row(slot: &GestureSlot, side: Side, state: &GestureState) -> GestureRow {
    let code = state.codes.get(&(side, slot.kind)).copied();
    let current = code.map(GestureChoice::from_code);
    let cycle = code.and_then(NoiseCycle::from_code);
    let label = slot.actions.iter().find(|(c, _)| Some(*c) == current).map_or("—", |(_, label)| label);
    let options: Vec<Choice> = slot.actions.iter().map(|(c, label)| choice(choice_id(*c), label)).collect();
    GestureRow {
        kind: slot.kind.into(),
        label: slot.label.into(),
        value: label.into(),
        choice: current.map_or(-1, choice_id),
        pending: state.pending.contains(&(side, slot.kind)),
        known: code.is_some(),
        options: ModelRc::from(options.as_slice()),
        cycles: cycle.is_some(),
        anc: cycle.is_some_and(|c| c.anc),
        transparency: cycle.is_some_and(|c| c.transparency),
        off: cycle.is_some_and(|c| c.off),
    }
}

fn dual_row(d: &DualDevice, dual: &DualState) -> DualRow {
    let busy = dual.busy == Some(d.mac);
    let status = match (busy, d.connected) {
        (true, true) => "Disconnecting…",
        (true, false) => "Connecting…",
        (false, _) if d.is_self && !d.name.is_empty() => &d.name,
        (false, true) => "Connected",
        (false, false) => "Remembered",
    };
    DualRow {
        name: match (d.is_self, d.name.as_str()) {
            (true, _) => "This PC".into(),
            (_, "") => "Unknown device".into(),
            (_, name) => name.into(),
        },
        status: status.into(),
        kind: if d.is_self { 0 } else { device_kind(&d.name) },
        connected: d.connected && !busy,
        is_self: d.is_self,
        busy,
        can_act: dual.busy.is_none() && (d.connected || dual.connected_count() < DualState::MAX_CONNECTED),
    }
}

/// The earbuds only report names, so guess an icon from the name.
fn device_kind(name: &str) -> i32 {
    let name = name.to_lowercase();
    let has = |parts: &[&str]| parts.iter().any(|p| name.contains(p));
    let word = |w: &str| name.split(|c: char| !c.is_alphanumeric()).any(|part| part == w);
    if has(&["ipad", "tablet"]) || word("tab") {
        2
    } else if has(&["watch"]) {
        3
    } else if has(&["phone", "pixel", "galaxy", "oneplus", "redmi", "xiaomi", "android"]) {
        1
    } else if has(&["television", "bravia"]) || word("tv") {
        4
    } else if has(&["imac", "desktop", "studio"]) || word("pc") {
        5
    } else if has(&["mac", "book", "laptop", "thinkpad", "surface"]) {
        0
    } else {
        6
    }
}

#[cfg(test)]
mod tests {
    use super::device_kind;

    #[test]
    fn device_icons() {
        let kinds =
            ["John's iPhone", "Galaxy Tab S9", "Galaxy Watch", "Living Room TV", "DESKTOP-1A2B", "MacBook", "Car"];
        assert_eq!(kinds.map(device_kind), [1, 2, 3, 4, 5, 0, 6]);
    }
}
