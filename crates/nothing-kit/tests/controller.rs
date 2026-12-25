//! Drives the controller against simulated earbuds on a virtual clock.
use nothing_kit::controller::{Action, NoiseMode};
use nothing_kit::frame::{encode, FrameParser};
use nothing_kit::sim::SimEarbuds;
use nothing_kit::*;

struct Rig {
    c: Controller,
    sim: SimEarbuds,
    now: u64,
    inbound: Vec<(u64, Vec<u8>)>,
    sent: Vec<(u16, Vec<u8>)>,
    /// Drop everything the app sends.
    deaf: bool,
}

impl Rig {
    fn new(name: &str) -> Self {
        let mut rig = Self {
            c: Controller::default(),
            sim: SimEarbuds::new(name),
            now: 1_000,
            inbound: vec![],
            sent: vec![],
            deaf: false,
        };
        rig.c.connected(rig.now, name, "00:11:22:33:44:55");
        rig.run(4_000);
        rig.sent.clear();
        rig
    }

    fn run(&mut self, ms: u64) {
        for _ in 0..ms / 10 {
            self.now += 10;
            self.c.tick(self.now);
            for bytes in self.c.take_outgoing() {
                self.sent.extend(FrameParser::default().push(&bytes).into_iter().map(|f| (f.command, f.payload)));
                if !self.deaf {
                    let now = self.now;
                    self.inbound.extend(self.sim.receive(&bytes).into_iter().map(|(d, b)| (now + d, b)));
                }
            }
            let now = self.now;
            let due: Vec<_> = self.inbound.iter().filter(|(at, _)| *at <= now).map(|(_, b)| b.clone()).collect();
            self.inbound.retain(|(at, _)| *at > now);
            for bytes in due {
                self.c.received(now, &bytes);
            }
        }
    }

    fn act(&mut self, action: Action) {
        self.c.perform(self.now, action);
    }

    fn sent(&self, command: u16) -> usize {
        self.sent.iter().filter(|(c, _)| *c == command).count()
    }
}

#[test]
fn connecting_loads_everything() {
    let rig = Rig::new("CMF Buds 2 Plus");
    let s = &rig.c.state;
    assert_eq!(s.battery.left.unwrap().level, 82);
    assert!(s.battery.right.unwrap().charging);
    assert_eq!(s.noise.value, Some(Noise::Anc(AncStrength::Mid)));
    assert_eq!(s.bass.value, Some(Bass { enabled: true, level: 3 }));
    assert!(s.toggles.iter().all(|t| t.value.is_some() && !t.pending));
    assert_eq!(s.eq_preset.value, Some(3));
    assert_eq!(s.custom_eq, Some(CustomEq { bass: 3, mid: -1, treble: 2 }));
    assert_eq!(s.dual.devices.len(), 3); // spans two pages
    assert_eq!(s.gestures.codes.len(), 8);
    assert_eq!((s.firmware.as_deref(), s.serial.as_deref()), (Some("1.0.3.124"), Some("DEMO12345678")));
}

#[test]
fn every_model_connects_cleanly() {
    for name in ["Nothing ear (1)", "Nothing Headphone (a)", "Ear (Stick)", "CMF Buds", "Neckband Pro", "Mystery"] {
        let rig = Rig::new(name);
        assert!(rig.c.state.noise.value.is_some() && rig.c.state.eq_preset.value.is_some(), "{name}");
    }
}

#[test]
fn change_is_optimistic_then_confirmed() {
    let mut rig = Rig::new("CMF Buds 2 Plus");
    rig.act(Action::NoiseMode(NoiseMode::Transparency));
    assert_eq!(rig.c.state.noise, Setting { value: Some(Noise::Transparency), pending: true });
    rig.act(Action::NoiseMode(NoiseMode::Off)); // dropped while pending
    rig.run(1_000);
    assert_eq!(rig.c.state.noise, Setting { value: Some(Noise::Transparency), pending: false });
    assert_eq!(rig.sent(cmd::SET_NOISE), 1);

    // Turning cancellation back on restores its last strength.
    rig.act(Action::NoiseMode(NoiseMode::Anc));
    assert_eq!(rig.c.state.noise.value, Some(Noise::Anc(AncStrength::Mid)));
}

#[test]
fn stale_reports_are_ignored_while_pending() {
    let mut rig = Rig::new("CMF Buds 2 Plus");
    rig.act(Action::NoiseMode(NoiseMode::Off));
    let stale = encode(0xE003, &[1, 2, 0], 0);
    rig.c.received(rig.now, &stale);
    assert_eq!(rig.c.state.noise, Setting { value: Some(Noise::Off), pending: true });
    rig.run(1_000);
    rig.c.received(rig.now, &stale); // confirmed now, so reports are trusted again
    assert_eq!(rig.c.state.noise.value, Some(Noise::Anc(AncStrength::Mid)));
}

#[test]
fn unconfirmed_change_times_out() {
    let mut rig = Rig::new("CMF Buds 2 Plus");
    rig.deaf = true;
    rig.act(Action::Toggle(Toggle::LowLatency, true));
    rig.run(3_900);
    assert!(rig.c.state.toggle(Toggle::LowLatency).pending);
    rig.deaf = false;
    rig.run(300);
    // The final read shows what the earbuds really have.
    assert_eq!(rig.c.state.toggle(Toggle::LowLatency), Setting { value: Some(false), pending: false });
}

#[test]
fn bass_revision_is_corrected() {
    let mut rig = Rig::new("CMF Buds 2");
    rig.c.received(rig.now, &encode(0x404E, &[1, 5], 0));
    assert_eq!(rig.c.state.capabilities.bass_levels(), 2);
    assert_eq!(rig.c.state.bass.value, Some(Bass { enabled: true, level: 1 }));
    rig.act(Action::BassLevel(2));
    rig.run(1_000);
    assert_eq!(rig.sent.iter().find(|(c, _)| *c == cmd::SET_BASS).unwrap().1, [1, 10]);
    assert!(!rig.c.state.bass.pending);
}

#[test]
fn custom_eq_is_debounced() {
    let mut rig = Rig::new("CMF Buds 2 Plus");
    for bass in 0..=9 {
        rig.act(Action::CustomEq(CustomEq { bass, ..Default::default() }));
        rig.run(20);
    }
    rig.run(300);
    assert_eq!(rig.sent(cmd::SET_CUSTOM_EQ), 1);
    assert_eq!(rig.c.state.custom_eq.unwrap().bass, 6); // clamped

    // Applying a saved EQ also switches to Custom and survives the read-back.
    let saved = CustomEq { bass: -4, mid: 2, treble: 1 };
    rig.act(Action::ApplySavedEq(saved));
    rig.run(2_000);
    assert_eq!((rig.c.state.eq_preset.value, rig.c.state.custom_eq), (Some(6), Some(saved)));
}

#[test]
fn dual_devices() {
    let mut rig = Rig::new("CMF Buds 2 Plus");
    let (me, phone, tv) = ([2, 0, 0, 0, 0, 1], [2, 0, 0, 0, 0, 2], [2, 0, 0, 0, 0, 3]);
    rig.act(Action::DualDevice(me, false)); // can't drop ourselves
    rig.act(Action::DualDevice(tv, true)); // already two connected
    rig.run(20);
    assert_eq!(rig.sent(cmd::SET_DUAL_CONNECT), 0);
    rig.act(Action::DualDevice(phone, false));
    assert_eq!(rig.c.state.dual.busy, Some(phone));
    rig.run(1_500);
    assert_eq!((rig.c.state.dual.busy, rig.c.state.dual.connected_count()), (None, 1));

    rig.act(Action::DualEnabled(false));
    rig.run(1_000);
    rig.act(Action::DualEnabled(true));
    rig.run(1_500);
    assert_eq!(rig.c.state.dual.devices.len(), 3);
}

#[test]
fn gestures() {
    let mut rig = Rig::new("CMF Buds 2 Plus");
    let hold = (Side::Left, 7);
    rig.act(Action::Gesture(Side::Left, 7, GestureChoice::Action(2))); // not offered for this gesture
    rig.act(Action::Gesture(Side::Left, 7, GestureChoice::NoiseControl)); // already set
    rig.run(20);
    assert_eq!(rig.sent(cmd::SET_GESTURE), 0);
    rig.act(Action::GestureCycle(Side::Left, 7, NoiseCycle { anc: true, transparency: true, off: true }));
    assert!(rig.c.state.gestures.pending.contains(&hold));
    rig.run(1_000);
    assert_eq!(rig.c.state.gestures.codes[&hold], 10);
    assert_eq!(rig.c.state.gestures.codes[&(Side::Right, 7)], 22);
    assert!(rig.c.state.gestures.pending.is_empty());
}

#[test]
fn ring_stops_by_itself_and_switches_sides() {
    let mut rig = Rig::new("CMF Buds 2 Plus");
    rig.act(Action::Ring(RingTarget::Left, true));
    rig.act(Action::Ring(RingTarget::Right, true));
    rig.run(20);
    let rings: Vec<_> = rig.sent.iter().filter(|(c, _)| *c == cmd::RING).map(|(_, p)| p.clone()).collect();
    assert_eq!(rings, [[2, 1], [2, 0], [3, 1]]);
    rig.run(30_100);
    assert_eq!(rig.c.state.ringing, None);
    assert_eq!(rig.sent.iter().rfind(|(c, _)| *c == cmd::RING).unwrap().1, [3, 0]);
}

#[test]
fn ear_tip_test() {
    let mut rig = Rig::new("CMF Buds 2 Plus");
    rig.act(Action::StartEarTipTest);
    rig.run(6_000);
    assert_eq!(rig.c.state.ear_tip, EarTipTest::Finished(EarTipFit::Good, EarTipFit::Poor));

    rig.act(Action::StartEarTipTest);
    rig.act(Action::ResetEarTipTest);
    rig.run(6_000); // the late result is dropped
    assert_eq!(rig.c.state.ear_tip, EarTipTest::Idle);

    rig.deaf = true;
    rig.act(Action::StartEarTipTest);
    rig.run(15_100);
    assert_eq!(rig.c.state.ear_tip, EarTipTest::Failed);
}

#[test]
fn disconnect_clears_state_and_timers() {
    let mut rig = Rig::new("CMF Buds 2 Plus");
    rig.act(Action::NoiseMode(NoiseMode::Off));
    rig.c.disconnected(rig.now);
    assert_eq!(rig.c.state, DeviceState::default());
    assert_eq!(rig.c.next_deadline(), None);
    rig.act(Action::NoiseMode(NoiseMode::Off));
    assert!(rig.c.take_outgoing().is_empty());
}

#[test]
fn garbage_never_panics() {
    let mut rig = Rig::new("CMF Buds 2 Plus");
    for command in (0x4000..0x4100).chain(0xE000..0xE020).chain(0x6000..0x6020) {
        for len in 0..12u8 {
            let payload: Vec<u8> = (0..len).map(|i| i.wrapping_mul(97).wrapping_add(command as u8)).collect();
            rig.c.received(rig.now, &encode(command, &payload, 0));
        }
    }
}
