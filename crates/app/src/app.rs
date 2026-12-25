//! Ties the pieces together on the UI thread: link events and clicks go into
//! the controller, its frames go out, and the panel and tray are refreshed.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use nothing_kit::controller::{Action, NoiseMode};
use nothing_kit::*;
use slint::winit_030::{winit, EventResult, WinitWindowAccessor};
use slint::{CloseRequestResponse, ComponentHandle, LogicalSize, Timer, TimerMode};

use crate::art::TrayGlyph;
use crate::link::{DemoLink, Link, LinkEvent, Paired};
use crate::platform::{self, MenuCommand, Tray, TrayLook};
use crate::settings::{Settings, TrayBattery};
use crate::view::{self, Extras, Pictures};
use crate::{log, Actions, Options, Page, Panel, State, Theme};

const PANEL_WIDTH: f32 = 330.0;
const LINK_TIMEOUT: Duration = Duration::from_secs(12);
const EAR_TIP_FRAME: Duration = Duration::from_millis(100);
/// Clicking the tray icon takes focus from the panel first, which closes it;
/// the click itself must not open it again.
const REOPEN_GUARD: Duration = Duration::from_millis(400);

pub struct App {
    panel: Panel,
    controller: Controller,
    settings: Settings,
    link: Box<dyn Link>,
    tray: Tray,
    tracker: LowBatteryTracker,
    tracked_device: String,
    pictures: Pictures,
    paired: Vec<Paired>,
    linking: Option<(String, Instant)>,
    ear_tip_started: Option<Instant>,
    started: Instant,
    timer: Timer,
    visible: bool,
    hidden_at: Option<Instant>,
    height: f32,
    /// Stay open when focus is lost (snapshots).
    pinned: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` on the app; if the app is busy (an event arrived while handling
/// another one), runs it right after.
pub fn with_app(f: impl FnOnce(&mut App) + 'static) {
    let f = APP.with(|cell| match cell.try_borrow_mut() {
        Ok(mut app) => {
            if let Some(app) = app.as_mut() {
                f(app);
            }
            None
        }
        Err(_) => Some(f),
    });
    if let Some(f) = f {
        Timer::single_shot(Duration::ZERO, move || with_app(f));
    }
}

pub fn from_any_thread(f: impl FnOnce(&mut App) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || with_app(f));
}

pub fn show_from_any_thread() {
    from_any_thread(App::show);
}

pub fn run(options: Options) -> Result<(), Box<dyn std::error::Error>> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(platform::window_attributes)
        .select()?;

    let panel = Panel::new()?;
    panel.global::<State>().set_version(env!("CARGO_PKG_VERSION").into());
    connect_actions(&panel);
    panel.window().on_close_requested(|| {
        with_app(App::hide);
        CloseRequestResponse::KeepWindowShown
    });
    panel.window().on_winit_window_event(|_, event| {
        if matches!(event, winit::event::WindowEvent::Focused(false)) {
            with_app(|app| {
                if !app.pinned {
                    app.hide();
                }
            });
        }
        EventResult::Propagate
    });

    let events = Box::new(|event| from_any_thread(move |app| app.on_link(event)));
    let demo = options.demo.is_some();
    let link: Box<dyn Link> = match options.demo {
        Some(name) => Box::new(DemoLink::start(name, events)),
        None => platform::start_link(events)?,
    };
    let settings_path = platform::data_dir().filter(|_| !demo).map(|dir| dir.join("settings.json"));
    let app = App {
        panel,
        controller: Controller::default(),
        settings: Settings::load(settings_path),
        link,
        tray: Tray::new()?,
        tracker: LowBatteryTracker::default(),
        tracked_device: String::new(),
        pictures: Pictures::default(),
        paired: Vec::new(),
        linking: None,
        ear_tip_started: None,
        started: Instant::now(),
        timer: Timer::default(),
        visible: false,
        hidden_at: None,
        height: 560.0,
        pinned: options.snapshot.is_some(),
    };
    APP.set(Some(app));
    with_app(App::refresh);
    if !options.background {
        Timer::single_shot(Duration::ZERO, || with_app(App::show));
    }
    if let Some(folder) = options.snapshot {
        crate::snapshot::start(folder)?;
    }

    slint::run_event_loop_until_quit()?;
    if let Some(mut app) = APP.take() {
        app.link.stop();
    }
    Ok(())
}

impl App {
    fn now(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    // MARK: Events

    fn on_link(&mut self, event: LinkEvent) {
        let now = self.now();
        match event {
            LinkEvent::Connecting(name) => self.controller.connecting(name),
            LinkEvent::Connected { name, address } => {
                log(&format!("connected to {name}"));
                self.linking = None;
                self.controller.connected(now, &name, &address);
                if self.tracked_device != name {
                    self.tracked_device = name;
                    self.tracker.reset();
                }
            }
            LinkEvent::Data(bytes) => {
                log_frame("<-", &bytes);
                let before = self.controller.state.battery;
                self.controller.received(now, &bytes);
                if self.controller.state.battery != before {
                    self.check_battery();
                }
            }
            LinkEvent::Disconnected => {
                log("disconnected");
                self.controller.disconnected(now);
                self.paired = self.link.paired();
                let ui = self.panel.global::<State>();
                if ui.get_page() != Page::Settings {
                    ui.set_page(Page::Main);
                }
            }
        }
        self.refresh();
    }

    fn check_battery(&mut self) {
        // Always tracked, so turning alerts on later doesn't fire stale ones.
        let alerts = self.tracker.update(&self.controller.state.battery);
        if alerts.is_empty() || !self.settings.low_battery_alerts {
            return;
        }
        let very_low = alerts.iter().any(|a| a.threshold <= 10);
        let parts: Vec<String> = alerts.iter().map(|a| format!("{} {}%", a.part.label(), a.level)).collect();
        let body = format!(
            "{}\n{}{}",
            self.controller.state.name,
            parts.join(" · "),
            if very_low { ". Charge soon." } else { "" }
        );
        platform::notify(if very_low { "Battery Very Low" } else { "Low Battery" }, &body);
    }

    pub fn perform(&mut self, action: Action) {
        self.controller.perform(self.now(), action);
        self.refresh();
    }

    fn on_timer(&mut self) {
        let now = self.now();
        self.controller.tick(now);
        if self.linking.as_ref().is_some_and(|(_, since)| since.elapsed() >= LINK_TIMEOUT) {
            self.linking = None;
            self.paired = self.link.paired();
        }
        self.refresh();
    }

    /// Call after anything changes: sends frames, updates the UI, plans the next wake-up.
    pub fn refresh(&mut self) {
        for frame in self.controller.take_outgoing() {
            log_frame("->", &frame);
            self.link.write(frame);
        }

        let state = &self.controller.state;
        let testing = state.ear_tip == EarTipTest::Running;
        self.ear_tip_started = testing.then(|| self.ear_tip_started.unwrap_or_else(Instant::now));
        let extras = Extras {
            settings: &self.settings,
            paired: &self.paired,
            linking: self.linking.as_ref().map(|(address, _)| address.as_str()),
            autostart: platform::autostart_enabled(),
            ear_tip_elapsed: self.ear_tip_started.map_or(0.0, |at| at.elapsed().as_secs_f32()),
        };
        view::update(&self.panel, state, &extras, &mut self.pictures);
        self.tray.update(&tray_look(state, &self.settings), &self.settings, extras.autostart);

        let mut wait = self.controller.next_deadline().map(|at| Duration::from_millis(at.saturating_sub(self.now())));
        let mut sooner = |d: Duration| wait = Some(wait.map_or(d, |w| w.min(d)));
        if testing {
            sooner(EAR_TIP_FRAME);
        }
        if let Some((_, since)) = &self.linking {
            sooner(LINK_TIMEOUT.saturating_sub(since.elapsed()));
        }
        match wait {
            Some(wait) => self.timer.start(TimerMode::SingleShot, wait, || with_app(App::on_timer)),
            None => self.timer.stop(),
        }
    }

    // MARK: Panel

    fn apply_theme(&self) {
        let theme = self.panel.global::<Theme>();
        let dark = platform::dark_mode();
        theme.set_dark(dark);
        let system = self.settings.system_accent.then(platform::accent_color).flatten();
        let color = |[r, g, b]: [u8; 3]| slint::Color::from_rgb_u8(r, g, b);
        let red = [0xD9, 0x2D, 0x20];
        theme.set_accent(color(system.unwrap_or(if dark { [0xFF, 0x5A, 0x4D] } else { red })));
        theme.set_accent_fill(color(system.unwrap_or(red)));
    }

    pub fn show(&mut self) {
        self.apply_theme();
        if !self.visible {
            self.panel.global::<State>().set_page(Page::Main);
        }
        if self.controller.state.connected {
            self.controller.perform(self.now(), Action::RefreshBattery);
        } else {
            self.paired = self.link.paired();
        }
        self.refresh();
        self.height = self.panel.get_wanted();
        self.place();
        self.visible = true;
        if let Err(error) = self.panel.show() {
            log(&format!("could not open the panel: {error}"));
            return;
        }
        // The native window may only exist once the event loop runs again.
        Timer::single_shot(Duration::ZERO, || {
            with_app(|app| {
                app.place();
                app.panel.window().with_winit_window(platform::style_window);
                app.panel.invoke_focus_keys();
            })
        });
    }

    pub fn hide(&mut self) {
        if !std::mem::take(&mut self.visible) {
            return;
        }
        self.hidden_at = Some(Instant::now());
        if self.controller.state.ear_tip != EarTipTest::Idle {
            self.perform(Action::ResetEarTipTest);
        }
        let _ = self.panel.hide();
        self.panel.global::<State>().set_page(Page::Main);
    }

    pub fn on_tray_click(&mut self) {
        let just_closed = self.hidden_at.is_some_and(|at| at.elapsed() < REOPEN_GUARD);
        if self.visible {
            self.hide();
        } else if !just_closed {
            self.show();
        }
    }

    /// Sizes the panel to its content and keeps it next to the tray.
    fn place(&self) {
        let window = self.panel.window();
        let spot = platform::panel_spot(self.tray.anchor(), PANEL_WIDTH, self.height);
        match spot {
            Some((position, size)) => {
                window.set_size(size);
                window.set_position(position);
            }
            None => window.set_size(LogicalSize::new(PANEL_WIDTH, self.height)),
        }
    }

    // MARK: Preferences

    fn change_settings(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings);
        self.settings.save();
        self.apply_theme();
        self.refresh();
    }

    pub fn on_menu(&mut self, command: MenuCommand) {
        match command {
            MenuCommand::Open => self.show(),
            MenuCommand::Battery(mode) => self.change_settings(|s| s.tray_battery = mode),
            MenuCommand::Alerts => self.change_settings(|s| s.low_battery_alerts ^= true),
            MenuCommand::SystemAccent => self.change_settings(|s| s.system_accent ^= true),
            MenuCommand::Autostart => {
                platform::set_autostart(!platform::autostart_enabled());
                self.refresh();
            }
            MenuCommand::Quit => {
                let _ = slint::quit_event_loop();
            }
        }
    }

    /// For the snapshot runner.
    pub fn state_mut(&mut self) -> (&Panel, &mut Controller) {
        (&self.panel, &mut self.controller)
    }
}

fn log_frame(direction: &str, bytes: &[u8]) {
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    log(&format!("{direction} {hex}"));
}

fn tray_look(state: &DeviceState, settings: &Settings) -> TrayLook {
    if !state.connected {
        let connecting = state.connecting.is_some();
        return TrayLook {
            glyph: TrayGlyph::Buds(if connecting { 70 } else { 45 }),
            low: false,
            tooltip: if connecting { "Nothing X · Connecting…" } else { "Nothing X · Not connected" }.into(),
        };
    }
    let b = &state.battery;
    let parts = [("L", b.left), ("R", b.right), ("Case", b.case), ("Battery", b.single)];
    let levels: Vec<String> = parts
        .iter()
        .filter_map(|(name, info)| info.map(|i| format!("{name} {}%{}", i.level, if i.charging { "⚡" } else { "" })))
        .collect();
    TrayLook {
        glyph: settings.tray_battery.level(b).map_or(TrayGlyph::Buds(100), TrayGlyph::Level),
        low: [b.left, b.right, b.single].into_iter().flatten().any(BatteryLevel::is_low),
        tooltip: std::iter::once(state.name.clone())
            .chain((!levels.is_empty()).then(|| levels.join(" · ")))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

// MARK: UI callbacks

fn connect_actions(panel: &Panel) {
    let ui = panel.global::<Actions>();
    let act = |action: Action| with_app(move |app| app.perform(action));
    let side = |s: i32| if s == 0 { Side::Left } else { Side::Right };

    ui.on_content_height(|height| {
        with_app(move |app| {
            if height > 0.0 && app.height != height {
                app.height = height;
                app.place();
            }
        })
    });
    ui.on_hide(|| with_app(App::hide));
    ui.on_quit(|| with_app(|app| app.on_menu(MenuCommand::Quit)));
    // Pages that depend on UI-side state (the chosen earbud) refresh on open.
    ui.on_opened(|_| with_app(App::refresh));
    ui.on_open_bluetooth_settings(platform::open_bluetooth_settings);
    ui.on_copy(|text| platform::copy(&text));
    ui.on_connect_paired(|address| {
        with_app(move |app| {
            if app.linking.is_some() {
                return;
            }
            if app.link.connect_paired(&address) {
                app.linking = Some((address.into(), Instant::now()));
                app.refresh();
            } else {
                platform::open_bluetooth_settings();
            }
        })
    });

    ui.on_noise_mode(move |mode| {
        act(Action::NoiseMode(match mode {
            0 => NoiseMode::Anc,
            1 => NoiseMode::Transparency,
            _ => NoiseMode::Off,
        }))
    });
    ui.on_strength(|id| {
        with_app(move |app| {
            let strengths = &app.controller.state.capabilities.strengths;
            if let Some(strength) = strengths.iter().copied().find(|s| *s as i32 == id) {
                app.perform(Action::AncStrength(strength));
            }
        })
    });
    ui.on_bass_on(move |on| act(Action::BassEnabled(on)));
    ui.on_bass_level(move |level| act(Action::BassLevel(level as u8)));
    ui.on_toggle(|index| {
        with_app(move |app| {
            let Some(toggle) = Toggle::ALL.get(index as usize).copied() else { return };
            if let Some(on) = app.controller.state.toggle(toggle).value {
                app.perform(Action::Toggle(toggle, !on));
            }
        })
    });
    ui.on_toggle_spatial(|| {
        with_app(|app| {
            let target = match app.controller.state.spatial.value {
                Some(SpatialMode::Off) => app.controller.preferred_spatial(),
                Some(_) => Some(SpatialMode::Off),
                None => None,
            };
            if let Some(mode) = target {
                app.perform(Action::Spatial(mode));
            }
        })
    });
    ui.on_spatial(move |id| {
        if let Some(mode) = SpatialMode::ALL.into_iter().find(|m| *m as i32 == id) {
            act(Action::Spatial(mode));
        }
    });
    ui.on_toggle_dual(|| {
        with_app(|app| {
            if let Some(on) = app.controller.state.dual.enabled.value {
                app.perform(Action::DualEnabled(!on));
            }
        })
    });
    ui.on_dual_device(|index| {
        with_app(move |app| {
            if let Some(d) = app.controller.state.dual.devices.get(index as usize) {
                app.perform(Action::DualDevice(d.mac, !d.connected));
            }
        })
    });

    ui.on_eq_preset(move |id| act(Action::EqPreset(id as u8)));
    ui.on_custom_eq(move |bass, mid, treble| act(Action::CustomEq(CustomEq { bass, mid, treble })));
    ui.on_apply_saved(|index| {
        with_app(move |app| {
            if let Some(saved) = app.settings.saved_eqs.get(index as usize) {
                app.perform(Action::ApplySavedEq(saved.bands()));
            }
        })
    });
    ui.on_save_eq(|name| {
        with_app(move |app| {
            let eq = app.controller.state.custom_eq.unwrap_or_default();
            app.change_settings(|s| s.save_eq(&name, eq));
        })
    });
    ui.on_update_saved(|index| {
        with_app(move |app| {
            let eq = app.controller.state.custom_eq.unwrap_or_default();
            if let Some(name) = app.settings.saved_eqs.get(index as usize).map(|s| s.name.clone()) {
                app.change_settings(|s| s.save_eq(&name, eq));
            }
        })
    });
    ui.on_rename_saved(|index, name| with_app(move |app| app.change_settings(|s| s.rename_eq(index as usize, &name))));
    ui.on_delete_saved(|index| {
        with_app(move |app| {
            app.change_settings(|s| {
                if (index as usize) < s.saved_eqs.len() {
                    s.saved_eqs.remove(index as usize);
                }
            })
        })
    });

    ui.on_gesture(move |s, kind, id| {
        let choice = match id {
            view::NOISE_CONTROL_ID => GestureChoice::NoiseControl,
            code => GestureChoice::Action(code as u8),
        };
        act(Action::Gesture(side(s), kind as u8, choice));
    });
    ui.on_gesture_cycle(move |s, kind, mode| {
        with_app(move |app| {
            let slot = (side(s), kind as u8);
            let code = app.controller.state.gestures.codes.get(&slot).copied();
            let Some(mut cycle) = code.and_then(NoiseCycle::from_code) else { return };
            match mode {
                0 => cycle.anc ^= true,
                1 => cycle.transparency ^= true,
                _ => cycle.off ^= true,
            }
            app.perform(Action::GestureCycle(slot.0, slot.1, cycle));
        })
    });
    ui.on_ring(|id| {
        with_app(move |app| {
            let target = match id {
                1 => RingTarget::Left,
                2 => RingTarget::Right,
                _ => RingTarget::All,
            };
            let on = view::ring_id(app.controller.state.ringing) != id;
            app.perform(Action::Ring(target, on));
        })
    });
    ui.on_start_ear_tip(move || act(Action::StartEarTipTest));
    ui.on_reset_ear_tip(move || act(Action::ResetEarTipTest));

    ui.on_tray_battery(|index| {
        let mode = TrayBattery::ALL.get(index as usize).map_or(TrayBattery::IconOnly, |(m, _)| *m);
        with_app(move |app| app.on_menu(MenuCommand::Battery(mode)));
    });
    ui.on_toggle_alerts(|| with_app(|app| app.on_menu(MenuCommand::Alerts)));
    ui.on_toggle_system_accent(|| with_app(|app| app.on_menu(MenuCommand::SystemAccent)));
    ui.on_toggle_autostart(|| with_app(|app| app.on_menu(MenuCommand::Autostart)));
}
