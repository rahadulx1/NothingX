//! `--snapshot=FOLDER`: walks through every page with simulated earbuds and
//! saves each as a BMP, in dark and light. Used to check the UI in CI.

use std::path::{Path, PathBuf};
use std::time::Duration;

use nothing_kit::controller::Action;
use nothing_kit::{BatteryLevel, CustomEq};
use slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer, Timer};

use crate::app::{with_app, App};
use crate::{Actions, Page, Panel, State, Theme};

type Step = (&'static str, fn(&mut App));

fn open(app: &mut App, page: Page) {
    app.state_mut().0.global::<State>().set_page(page);
    app.refresh();
}

const STEPS: &[Step] = &[
    ("connecting", |_| {}),
    ("main", |_| {}),
    ("main-low", |app| {
        let battery = &mut app.state_mut().1.state.battery;
        battery.left = Some(BatteryLevel { level: 9, charging: false });
        battery.case = None;
        app.refresh();
    }),
    ("quick", |app| open(app, Page::Quick)),
    ("spatial", |app| open(app, Page::Spatial)),
    ("dual", |app| open(app, Page::Dual)),
    ("equalizer", |app| open(app, Page::Equalizer)),
    ("equalizer-custom", |app| {
        app.perform(Action::ApplySavedEq(CustomEq { bass: 5, mid: -2, treble: 3 }));
        with_app(|app| app.state_mut().0.global::<Actions>().invoke_save_eq("Commute".into()));
    }),
    ("controls", |app| open(app, Page::Controls)),
    ("ear-tip", |app| open(app, Page::EarTip)),
    ("ear-tip-running", |app| app.perform(Action::StartEarTipTest)),
    ("settings", |app| open(app, Page::Settings)),
    ("disconnected", |app| {
        app.state_mut().1.disconnected(0);
        open(app, Page::Main);
    }),
];

pub fn start(folder: PathBuf) -> std::io::Result<()> {
    std::fs::create_dir_all(&folder)?;
    step(folder, 0);
    Ok(())
}

fn step(folder: PathBuf, index: usize) {
    // The first step catches "connecting"; the second waits for all startup reads.
    let wait = match index {
        0 => 700,
        1 => 4_000,
        _ => 900,
    };
    if let Some((_, prepare)) = STEPS.get(index) {
        with_app(prepare);
    }
    Timer::single_shot(Duration::from_millis(wait), move || {
        let Some((name, _)) = STEPS.get(index) else {
            let _ = slint::quit_event_loop();
            return;
        };
        with_app(|app| app.state_mut().0.global::<Theme>().set_dark(true));
        capture(folder.join(format!("{name}-dark.bmp")));
        with_app(|app| app.state_mut().0.global::<Theme>().set_dark(false));
        capture(folder.join(format!("{name}-light.bmp")));
        step(folder, index + 1);
    });
}

fn capture(path: PathBuf) {
    with_app(move |app| {
        let panel: &Panel = app.state_mut().0;
        let result = panel.window().take_snapshot().map_err(|e| e.to_string());
        if let Err(error) = result.and_then(|image| write_bmp(&path, &image).map_err(|e| e.to_string())) {
            crate::log(&format!("snapshot {} failed: {error}", path.display()));
        }
    });
}

fn write_bmp(path: &Path, image: &SharedPixelBuffer<Rgba8Pixel>) -> std::io::Result<()> {
    let (width, height) = (image.width(), image.height());
    let size = width * height * 4;
    let mut out = b"BM".to_vec();
    for field in [54 + size, 0, 54, 40, width, height.wrapping_neg(), 0x0020_0001, 0, size, 0, 0, 0, 0] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend(image.as_slice().iter().flat_map(|p| [p.b, p.g, p.r, 255]));
    std::fs::write(path, out)
}
