//! All device logic: what to read on connect, how changes are sent and
//! confirmed, and how incoming frames update `DeviceState`.
//!
//! The earbuds often report the old value for a moment after a change. While a
//! setting is pending its state already holds the wanted value; reports that
//! differ are ignored and the value is read again until it matches or 4 s pass.
//! Changes to a setting that is still pending are dropped, so rapid clicks
//! can't queue up commands on the earbuds.

use crate::codec::*;
use crate::frame::{self, Frame, FrameParser};
use crate::models::*;
use crate::state::*;

const BATTERY_POLL: u64 = 60_000;
const STARTUP_GAP: u64 = 150;
const CONFIRM_FIRST_READ: u64 = 400;
const CONFIRM_RETRY: u64 = 500;
const CONFIRM_TIMEOUT: u64 = 4_000;
const CUSTOM_EQ_SEND_DELAY: u64 = 120;
/// Incoming custom EQ reports are ignored this long after a local change.
const CUSTOM_EQ_LOCAL_WINS: u64 = 1_000;
const RING_AUTO_STOP: u64 = 30_000;
const DUAL_BUSY_TIMEOUT: u64 = 15_000;
const MAX_DUAL_PAGES: u32 = 20;
const EAR_TIP_TIMEOUT: u64 = 15_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    Noise,
    Bass,
    Toggle(Toggle),
    Spatial,
    Eq,
    Dual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Timer {
    Read(u16),
    DualList,
    BatteryPoll,
    ConfirmRead(Key),
    ConfirmTimeout(Key),
    SendCustomEq,
    StopRing,
    DualBusy,
    GesturePending,
    EarTip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoiseMode {
    Anc,
    Transparency,
    Off,
}

/// Everything the user can do to the connected earbuds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    RefreshBattery,
    NoiseMode(NoiseMode),
    AncStrength(AncStrength),
    BassEnabled(bool),
    /// Also turns Bass Enhance on.
    BassLevel(u8),
    Toggle(Toggle, bool),
    Spatial(SpatialMode),
    EqPreset(u8),
    CustomEq(CustomEq),
    /// Set the bands and switch to the Custom preset if needed.
    ApplySavedEq(CustomEq),
    DualEnabled(bool),
    DualDevice(Mac, bool),
    Gesture(Side, u8, GestureChoice),
    GestureCycle(Side, u8, NoiseCycle),
    /// Side is ignored by single-battery devices. Stops by itself after 30 s.
    Ring(RingTarget, bool),
    StartEarTipTest,
    ResetEarTipTest,
}

#[derive(Default)]
pub struct Controller {
    pub state: DeviceState,
    now: u64,
    parser: FrameParser,
    operation_id: u8,
    outgoing: Vec<Vec<u8>>,
    timers: Vec<(u64, Timer)>,
    /// Strength to use when noise cancellation is turned back on.
    last_strength: Option<AncStrength>,
    last_spatial: Option<SpatialMode>,
    custom_eq_changed_at: Option<u64>,
    dual_pages: u32,
}

impl Controller {
    /// Frames waiting to be written to the earbuds.
    pub fn take_outgoing(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.outgoing)
    }

    /// When `tick` next has something to do.
    pub fn next_deadline(&self) -> Option<u64> {
        self.timers.iter().map(|(at, _)| *at).min()
    }

    /// The spatial mode to use when the user just turns spatial audio on.
    pub fn preferred_spatial(&self) -> Option<SpatialMode> {
        let modes = &self.state.capabilities.spatial;
        self.last_spatial
            .filter(|m| modes.contains(m))
            .or_else(|| modes.iter().copied().find(|m| *m != SpatialMode::Off))
    }

    // MARK: Connection

    pub fn connecting(&mut self, name: Option<String>) {
        if !self.state.connected {
            self.state.connecting = name;
        }
    }

    pub fn connected(&mut self, now: u64, name: &str, address: &str) {
        self.reset(now);
        self.state = DeviceState {
            connected: true,
            name: name.to_owned(),
            address: address.to_owned(),
            recognized: Capabilities::is_recognized(name),
            capabilities: Capabilities::for_name(name),
            ..DeviceState::default()
        };

        let caps = &self.state.capabilities;
        let mut reads = vec![cmd::GET_BATTERY, cmd::GET_NOISE];
        if caps.bass_steps > 0 {
            reads.push(cmd::GET_BASS);
        }
        reads.extend([cmd::GET_FIRMWARE, cmd::GET_SERIAL]);
        reads.extend(Toggle::ALL.into_iter().filter_map(|t| self.toggle_spec(t)).map(|s| s.get));
        if !caps.spatial.is_empty() {
            reads.push(cmd::GET_SPATIAL);
        }
        reads.push(self.eq_commands().0);
        if caps.eq.custom_id.is_some() {
            reads.push(cmd::GET_CUSTOM_EQ);
        }
        if caps.dual {
            reads.push(cmd::GET_DUAL_ENABLE);
        }
        if !caps.gestures.is_empty() {
            reads.push(cmd::GET_GESTURES);
        }

        // Staggered so the earbuds aren't flooded.
        let mut timers: Vec<Timer> = reads.into_iter().map(Timer::Read).collect();
        if caps.dual {
            timers.push(Timer::DualList);
        }
        for (i, timer) in timers.into_iter().enumerate() {
            self.schedule(i as u64 * STARTUP_GAP, timer);
        }
        self.schedule(BATTERY_POLL, Timer::BatteryPoll);
        self.tick(now);
    }

    pub fn disconnected(&mut self, now: u64) {
        self.reset(now);
        self.state = DeviceState::default();
    }

    fn reset(&mut self, now: u64) {
        self.now = now;
        self.parser.reset();
        self.timers.clear();
        self.outgoing.clear();
        self.last_strength = None;
        self.last_spatial = None;
        self.custom_eq_changed_at = None;
        self.dual_pages = 0;
    }

    pub fn received(&mut self, now: u64, bytes: &[u8]) {
        self.now = now;
        for frame in self.parser.push(bytes) {
            self.handle(&frame);
        }
    }

    // MARK: Timers

    /// (Re)schedules `timer`; each timer runs at most once per schedule.
    fn schedule(&mut self, delay: u64, timer: Timer) {
        self.cancel(timer);
        self.timers.push((self.now + delay, timer));
    }

    fn cancel(&mut self, timer: Timer) {
        self.timers.retain(|(_, t)| *t != timer);
    }

    pub fn tick(&mut self, now: u64) {
        self.now = now;
        while let Some(i) =
            (0..self.timers.len()).filter(|i| self.timers[*i].0 <= now).min_by_key(|i| self.timers[*i].0)
        {
            let (_, timer) = self.timers.remove(i);
            self.fire(timer);
        }
    }

    fn fire(&mut self, timer: Timer) {
        match timer {
            Timer::Read(command) => self.send(command, &[]),
            Timer::DualList => self.refresh_dual_list(),
            Timer::BatteryPoll => {
                self.send(cmd::GET_BATTERY, &[]);
                self.schedule(BATTERY_POLL, Timer::BatteryPoll);
            }
            Timer::ConfirmRead(key) => self.read(key),
            Timer::ConfirmTimeout(key) => {
                self.cancel(Timer::ConfirmRead(key));
                *self.pending(key) = false;
                self.read(key); // show whatever the earbuds settled on
            }
            Timer::SendCustomEq => {
                if let Some(eq) = self.state.custom_eq {
                    self.send(cmd::SET_CUSTOM_EQ, &encode_custom_eq(eq, self.state.capabilities.eq.treble_hz));
                }
            }
            Timer::StopRing => self.stop_ring(),
            Timer::DualBusy => {
                self.state.dual.busy = None;
                self.refresh_dual_list(); // show whatever actually happened
            }
            Timer::GesturePending => self.state.gestures.pending.clear(),
            Timer::EarTip => {
                if self.state.ear_tip == EarTipTest::Running {
                    self.state.ear_tip = EarTipTest::Failed;
                }
            }
        }
    }

    // MARK: Confirmed settings

    fn pending(&mut self, key: Key) -> &mut bool {
        let s = &mut self.state;
        match key {
            Key::Noise => &mut s.noise.pending,
            Key::Bass => &mut s.bass.pending,
            Key::Toggle(t) => &mut s.toggles[t as usize].pending,
            Key::Spatial => &mut s.spatial.pending,
            Key::Eq => &mut s.eq_preset.pending,
            Key::Dual => &mut s.dual.enabled.pending,
        }
    }

    fn read(&mut self, key: Key) {
        let command = match key {
            Key::Noise => cmd::GET_NOISE,
            Key::Bass => cmd::GET_BASS,
            Key::Toggle(t) => match self.toggle_spec(t) {
                Some(spec) => spec.get,
                None => return,
            },
            Key::Spatial => cmd::GET_SPATIAL,
            Key::Eq => self.eq_commands().0,
            Key::Dual => cmd::GET_DUAL_ENABLE,
        };
        self.send(command, &[]);
    }

    /// Call after sending a change and storing the wanted value.
    fn begin(&mut self, key: Key) {
        *self.pending(key) = true;
        self.schedule(CONFIRM_FIRST_READ, Timer::ConfirmRead(key));
        self.schedule(CONFIRM_TIMEOUT, Timer::ConfirmTimeout(key));
    }

    /// Whether a report should be applied. `matches`: it equals the wanted value.
    fn accept(&mut self, key: Key, matches: bool) -> bool {
        if !*self.pending(key) {
            return true;
        }
        if !matches {
            self.schedule(CONFIRM_RETRY, Timer::ConfirmRead(key));
            return false;
        }
        *self.pending(key) = false;
        self.cancel(Timer::ConfirmRead(key));
        self.cancel(Timer::ConfirmTimeout(key));
        true
    }

    // MARK: Actions

    pub fn perform(&mut self, now: u64, action: Action) {
        self.now = now;
        if !self.state.connected {
            return;
        }
        match action {
            Action::RefreshBattery => self.send(cmd::GET_BATTERY, &[]),
            Action::NoiseMode(mode) => {
                let same = matches!(
                    (mode, self.state.noise.value),
                    (NoiseMode::Anc, Some(Noise::Anc(_)))
                        | (NoiseMode::Transparency, Some(Noise::Transparency))
                        | (NoiseMode::Off, Some(Noise::Off))
                );
                if !same {
                    self.set_noise(match mode {
                        NoiseMode::Anc => Noise::Anc(self.usable_strength(self.last_strength)),
                        NoiseMode::Transparency => Noise::Transparency,
                        NoiseMode::Off => Noise::Off,
                    });
                }
            }
            Action::AncStrength(s) => self.set_noise(Noise::Anc(self.usable_strength(Some(s)))),
            Action::BassEnabled(on) => self.set_bass(on, None),
            Action::BassLevel(level) => self.set_bass(true, Some(level)),
            Action::Toggle(toggle, on) => self.set_toggle(toggle, on),
            Action::Spatial(mode) => self.set_spatial(mode),
            Action::EqPreset(id) => self.set_eq_preset(id),
            Action::CustomEq(eq) => self.set_custom_eq(eq),
            Action::ApplySavedEq(eq) => {
                self.set_custom_eq(eq);
                if let Some(id) = self.state.capabilities.eq.custom_id {
                    self.set_eq_preset(id);
                }
            }
            Action::DualEnabled(on) => self.set_dual(on),
            Action::DualDevice(mac, connect) => self.set_dual_device(mac, connect),
            Action::Gesture(side, kind, choice) => self.set_gesture(side, kind, choice),
            Action::GestureCycle(side, kind, cycle) => {
                let current = self.state.gestures.codes.get(&(side, kind)).copied();
                if let (Some(code), Some(_)) = (cycle.code(), current.and_then(NoiseCycle::from_code)) {
                    self.write_gesture(side, kind, code);
                }
            }
            Action::Ring(target, on) => self.ring(target, on),
            Action::StartEarTipTest => {
                if self.state.capabilities.ear_tip_test && self.state.ear_tip != EarTipTest::Running {
                    self.send(cmd::START_EAR_TIP_TEST, &[1]);
                    self.state.ear_tip = EarTipTest::Running;
                    self.schedule(EAR_TIP_TIMEOUT, Timer::EarTip);
                }
            }
            Action::ResetEarTipTest => {
                self.cancel(Timer::EarTip);
                self.state.ear_tip = EarTipTest::Idle;
            }
        }
    }

    fn usable_strength(&self, wanted: Option<AncStrength>) -> AncStrength {
        wanted.filter(|s| self.state.capabilities.strengths.contains(s)).unwrap_or(AncStrength::High)
    }

    fn set_noise(&mut self, noise: Noise) {
        if self.state.noise.pending || self.state.noise.value == Some(noise) {
            return;
        }
        if noise == Noise::Transparency && !self.state.capabilities.transparency {
            return;
        }
        self.send(cmd::SET_NOISE, &encode_noise(noise));
        self.store_noise(noise);
        self.begin(Key::Noise);
    }

    fn store_noise(&mut self, noise: Noise) {
        if let Noise::Anc(strength) = noise {
            self.last_strength = Some(strength);
        }
        self.state.noise.value = Some(noise);
    }

    fn set_bass(&mut self, enabled: bool, level: Option<u8>) {
        let caps = &self.state.capabilities;
        let (steps, levels) = (caps.bass_steps, caps.bass_levels());
        if self.state.bass.pending || levels == 0 {
            return;
        }
        let current = self.state.bass.value;
        let level = level.or(current.map(|b| b.level)).filter(|l| (1..=levels).contains(l)).unwrap_or(1);
        let bass = Bass { enabled, level };
        if current.is_some_and(|c| same_bass(c, bass)) {
            return;
        }
        self.send(cmd::SET_BASS, &encode_bass(bass, steps));
        self.state.bass.value = Some(bass);
        self.begin(Key::Bass);
    }

    fn on_bass(&mut self, p: &[u8]) {
        let caps = &mut self.state.capabilities;
        if caps.bass_steps == 0 {
            return;
        }
        // A wire level of 5 only exists on 3-step models: correct a name-based guess.
        if caps.bass_steps == 5 && p.get(1) == Some(&5) {
            caps.bass_steps = 3;
        }
        let (enabled, level) = decode_bass(p, caps.bass_steps);
        // Keep showing the last level when the report doesn't carry one.
        let current = self.state.bass.value;
        let bass = Bass { enabled, level: level.or(current.map(|b| b.level)).unwrap_or(1) };
        if self.accept(Key::Bass, current.is_some_and(|c| same_bass(bass, c))) {
            self.state.bass.value = Some(bass);
        }
    }

    fn toggle_spec(&self, toggle: Toggle) -> Option<ToggleSpec> {
        let caps = &self.state.capabilities;
        let (get, set, replies): (u16, u16, &'static [u16]) = match toggle {
            Toggle::InEar if caps.in_ear => (cmd::GET_IN_EAR, cmd::SET_IN_EAR, &[0x400E]),
            Toggle::LowLatency if caps.low_latency => (cmd::GET_LOW_LATENCY, cmd::SET_LOW_LATENCY, &[0x4041]),
            Toggle::PersonalSound => match caps.personal_sound? {
                PersonalSound::Mimi => (cmd::GET_MIMI, cmd::SET_MIMI, &[0x4022]),
                PersonalSound::Audiodo => (cmd::GET_AUDIODO, cmd::SET_AUDIODO, &[0x405A, 0xE019, 0x6019]),
            },
            _ => return None,
        };
        Some(ToggleSpec { get, set, replies })
    }

    fn set_toggle(&mut self, toggle: Toggle, on: bool) {
        let Some(spec) = self.toggle_spec(toggle) else { return };
        let current = self.state.toggle(toggle);
        if current.pending || current.value == Some(on) {
            return;
        }
        match toggle {
            Toggle::InEar => self.send(spec.set, &encode_in_ear(on)),
            Toggle::LowLatency => self.send(spec.set, &encode_low_latency(on)),
            Toggle::PersonalSound => self.send(spec.set, &[u8::from(on)]),
        }
        self.state.toggles[toggle as usize].value = Some(on);
        self.begin(Key::Toggle(toggle));
    }

    fn set_spatial(&mut self, mode: SpatialMode) {
        let current = self.state.spatial;
        if current.pending || current.value == Some(mode) || !self.state.capabilities.spatial.contains(&mode) {
            return;
        }
        self.send(cmd::SET_SPATIAL, &mode.wire());
        self.store_spatial(mode);
        self.begin(Key::Spatial);
    }

    fn store_spatial(&mut self, mode: SpatialMode) {
        if mode != SpatialMode::Off {
            self.last_spatial = Some(mode);
        }
        self.state.spatial.value = Some(mode);
    }

    // MARK: Equalizer

    /// (read, write)
    fn eq_commands(&self) -> (u16, u16) {
        match self.state.capabilities.eq.style {
            EqStyle::Eq => (cmd::GET_EQ, cmd::SET_EQ),
            EqStyle::Listening => (cmd::GET_LISTENING_MODE, cmd::SET_LISTENING_MODE),
        }
    }

    fn set_eq_preset(&mut self, id: u8) {
        let current = self.state.eq_preset;
        let eq = &self.state.capabilities.eq;
        if current.pending || current.value == Some(id) || !eq.presets.iter().any(|p| p.id == id) {
            return;
        }
        let is_custom = eq.custom_id == Some(id);
        self.send(self.eq_commands().1, &[id, 0]);
        self.state.eq_preset.value = Some(id);
        self.begin(Key::Eq);
        if is_custom {
            // Load the saved bands so the sliders show them.
            self.schedule(300, Timer::Read(cmd::GET_CUSTOM_EQ));
        }
    }

    fn set_custom_eq(&mut self, eq: CustomEq) {
        if self.state.capabilities.eq.custom_id.is_none() {
            return;
        }
        self.state.custom_eq = Some(eq.clamped());
        self.custom_eq_changed_at = Some(self.now);
        self.schedule(CUSTOM_EQ_SEND_DELAY, Timer::SendCustomEq);
    }

    // MARK: Dual connection

    fn set_dual(&mut self, on: bool) {
        let current = self.state.dual.enabled;
        if !self.state.capabilities.dual || current.pending || current.value == Some(on) {
            return;
        }
        self.send(cmd::SET_DUAL_ENABLE, &[u8::from(on)]);
        self.state.dual.enabled.value = Some(on);
        self.begin(Key::Dual);
        if on {
            self.schedule(CONFIRM_FIRST_READ, Timer::DualList);
        }
    }

    /// One at a time. This computer can't be disconnected from here: that would
    /// drop the app's own connection.
    fn set_dual_device(&mut self, mac: Mac, connect: bool) {
        let dual = &self.state.dual;
        let allowed = dual.enabled.value == Some(true)
            && dual.busy.is_none()
            && !(connect && dual.connected_count() >= DualState::MAX_CONNECTED)
            && dual.devices.iter().any(|d| d.mac == mac && !d.is_self && d.connected != connect);
        if allowed {
            self.send(cmd::SET_DUAL_CONNECT, &encode_dual_connect(mac, connect));
            self.state.dual.busy = Some(mac);
            self.schedule(DUAL_BUSY_TIMEOUT, Timer::DualBusy);
        }
    }

    fn refresh_dual_list(&mut self) {
        self.dual_pages = 0;
        self.state.dual.devices.clear();
        self.request_dual_page();
    }

    fn request_dual_page(&mut self) {
        self.dual_pages += 1;
        self.send(cmd::GET_DUAL_LIST, &[self.state.dual.devices.len() as u8]);
    }

    /// Pages may repeat devices; keep requesting while new ones keep arriving.
    fn on_dual_page(&mut self, page: Vec<DualDevice>) {
        let devices = &mut self.state.dual.devices;
        let before = devices.len();
        for device in page {
            match devices.iter_mut().find(|d| d.mac == device.mac) {
                Some(known) => *known = device,
                None => devices.push(device),
            }
        }
        let added = devices.len() > before;
        sort_devices(devices);
        if added && self.dual_pages < MAX_DUAL_PAGES {
            self.request_dual_page();
        }
    }

    fn on_dual_event(&mut self, mac: Mac, connected: bool) {
        let devices = &mut self.state.dual.devices;
        let Some(device) = devices.iter_mut().find(|d| d.mac == mac) else {
            return self.refresh_dual_list(); // a device we haven't seen yet
        };
        device.connected = connected;
        sort_devices(devices);
        if self.state.dual.busy == Some(mac) {
            self.state.dual.busy = None;
            self.cancel(Timer::DualBusy);
        }
    }

    // MARK: Gestures

    fn set_gesture(&mut self, side: Side, kind: u8, choice: GestureChoice) {
        let slots = self.state.capabilities.gestures;
        let offered = slots.iter().any(|s| s.kind == kind && s.actions.iter().any(|(c, _)| *c == choice));
        let current = self.state.gestures.codes.get(&(side, kind)).copied();
        if !offered || current.map(GestureChoice::from_code) == Some(choice) {
            return;
        }
        let code = match choice {
            GestureChoice::Action(code) => code,
            GestureChoice::NoiseControl => NoiseCycle::DEFAULT_CODE,
        };
        self.write_gesture(side, kind, code);
    }

    fn write_gesture(&mut self, side: Side, kind: u8, code: u8) {
        let slot = (side, kind);
        if self.state.gestures.codes.get(&slot) == Some(&code) {
            return;
        }
        self.send(cmd::SET_GESTURE, &encode_gesture(side.wire(), kind, code));
        self.state.gestures.codes.insert(slot, code);
        self.state.gestures.pending.insert(slot);
        self.schedule(CONFIRM_FIRST_READ, Timer::Read(cmd::GET_GESTURES));
        self.schedule(CONFIRM_TIMEOUT, Timer::GesturePending);
    }

    // MARK: Find Buds

    fn ring(&mut self, side: RingTarget, on: bool) {
        let style = self.state.capabilities.ring;
        let target = if style == RingStyle::Buds { side } else { RingTarget::All };
        if !on || self.state.ringing.is_some_and(|r| r != target) {
            self.stop_ring();
        }
        if on {
            self.send(cmd::RING, &encode_ring(style, target, true));
            self.state.ringing = Some(target);
            self.schedule(RING_AUTO_STOP, Timer::StopRing);
        }
    }

    fn stop_ring(&mut self) {
        if let Some(target) = self.state.ringing.take() {
            self.send(cmd::RING, &encode_ring(self.state.capabilities.ring, target, false));
            self.cancel(Timer::StopRing);
        }
    }

    // MARK: Frames

    fn send(&mut self, command: u16, payload: &[u8]) {
        self.operation_id = self.operation_id.wrapping_add(1);
        self.outgoing.push(frame::encode(command, payload, self.operation_id));
    }

    fn handle(&mut self, frame: &Frame) {
        let p = &frame.payload[..];
        match frame.command {
            0x4007 | 0xE001 => self.state.battery = decode_battery(p),
            0x401E | 0xE003 | 0x6003 => {
                if let Some(noise) = decode_noise(p) {
                    if self.accept(Key::Noise, self.state.noise.value == Some(noise)) {
                        self.store_noise(noise);
                    }
                }
            }
            0x404E => self.on_bass(p),
            0x401F | 0x4050 => {
                if let Some(id) = p.first().copied() {
                    if self.accept(Key::Eq, self.state.eq_preset.value == Some(id)) {
                        self.state.eq_preset.value = Some(id);
                    }
                }
            }
            0x4044 => {
                // Don't let a read that crossed a slider change undo it.
                if self.custom_eq_changed_at.is_none_or(|at| self.now > at + CUSTOM_EQ_LOCAL_WINS) {
                    self.state.custom_eq = Some(decode_custom_eq(p));
                }
            }
            0x404F => {
                let mode = decode_spatial(p);
                if self.accept(Key::Spatial, self.state.spatial.value == Some(mode)) {
                    self.store_spatial(mode);
                }
            }
            0x4042 => self.state.firmware = decode_firmware(p),
            0x4006 => {
                if let Some(serial) = decode_serial(p) {
                    self.state.serial = Some(serial);
                }
            }
            0x4027 => {
                let on = decode_flag(p);
                let was_off = self.state.dual.enabled.value == Some(false);
                if self.accept(Key::Dual, self.state.dual.enabled.value == Some(on)) {
                    self.state.dual.enabled.value = Some(on);
                    if on && was_off {
                        self.refresh_dual_list();
                    }
                }
            }
            0x4028 => self.on_dual_page(decode_dual_list(p)),
            0xE00E => {
                if let Some((mac, connected)) = decode_dual_event(p) {
                    self.on_dual_event(mac, connected);
                }
            }
            0x4018 => {
                for record in decode_gestures(p) {
                    let known = self.state.capabilities.gestures.iter().any(|s| s.kind == record.kind);
                    if let (Some(side), true) = (Side::from_wire(record.device), known) {
                        self.state.gestures.codes.insert((side, record.kind), record.action);
                    }
                }
                self.state.gestures.pending.clear();
                self.cancel(Timer::GesturePending);
            }
            0xE00D | 0x600D => {
                // A late result after Cancel or leaving the page is stale.
                if self.state.ear_tip == EarTipTest::Running {
                    self.cancel(Timer::EarTip);
                    let (left, right) = decode_ear_tip(p);
                    self.state.ear_tip = EarTipTest::Finished(left, right);
                }
            }
            command => {
                let toggle = Toggle::ALL
                    .into_iter()
                    .find(|t| self.toggle_spec(*t).is_some_and(|s| s.replies.contains(&command)));
                if let Some(toggle) = toggle {
                    let on = if toggle == Toggle::InEar { decode_in_ear(p) } else { decode_flag(p) };
                    if self.accept(Key::Toggle(toggle), self.state.toggle(toggle).value == Some(on)) {
                        self.state.toggles[toggle as usize].value = Some(on);
                    }
                }
            }
        }
    }
}

struct ToggleSpec {
    get: u16,
    set: u16,
    replies: &'static [u16],
}

/// The level doesn't matter while Bass Enhance is off.
fn same_bass(a: Bass, b: Bass) -> bool {
    a.enabled == b.enabled && (!a.enabled || a.level == b.level)
}

/// This computer first, then connected devices, then the rest by name.
fn sort_devices(devices: &mut [DualDevice]) {
    devices.sort_by_cached_key(|d| (!d.is_self, !d.connected, d.name.to_lowercase()));
}
