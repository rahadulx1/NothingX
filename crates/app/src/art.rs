//! Pictures drawn at run time: battery gauges, the EQ curve and tray icons.

use nothing_kit::CustomEq;
use slint::Image;

fn svg(width: u32, height: u32, body: &str) -> Image {
    let text = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">{body}</svg>"#
    );
    Image::load_from_svg_data(text.as_bytes()).unwrap_or_default()
}

/// The filled part of a battery gauge, clockwise from the top.
pub fn battery_arc(level: u8) -> Image {
    let style = r##"fill="none" stroke="#000" stroke-width="4.5" stroke-linecap="round""##;
    let body = if level >= 100 {
        format!(r#"<circle cx="24" cy="24" r="21.75" {style}/>"#)
    } else {
        let angle = f32::from(level) / 100.0 * std::f32::consts::TAU;
        let (x, y) = (24.0 + 21.75 * angle.sin(), 24.0 - 21.75 * angle.cos());
        let large = u8::from(level > 50);
        format!(r#"<path d="M24 2.25A21.75 21.75 0 {large} 1 {x:.2} {y:.2}" {style}/>"#)
    };
    svg(48, 48, &body)
}

/// Response of the three bands in dB: a smooth approximation of the filters.
fn response(hz: f32, eq: CustomEq) -> f32 {
    let octaves = |center: f32| (hz / center).log2();
    let low = eq.bass as f32 / (1.0 + (octaves(150.0) * 2.2).exp());
    let peak = eq.mid as f32 * (-octaves(1000.0).powi(2) / 1.62).exp();
    let high = eq.treble as f32 / (1.0 + (-octaves(6000.0) * 2.2).exp());
    low + peak + high
}

/// (line, filled area) on a log axis from 20 Hz to 20 kHz. Sized to match `Curve` in app.slint.
pub fn eq_curve(eq: CustomEq) -> (Image, Image) {
    let (w, h) = (280.0, 84.0);
    let points: String = (0..=80)
        .map(|i| {
            let t = i as f32 / 80.0;
            let db = response(20.0 * 1000f32.powf(t), eq).clamp(-6.8, 6.8);
            format!("{:.1} {:.1} ", t * w, h / 2.0 * (1.0 - db / 7.0))
        })
        .collect();
    let line = format!(
        r##"<polyline points="{points}" fill="none" stroke="#000" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/>"##
    );
    let area = format!(r##"<polygon points="0 {m} {points} {w} {m}" fill="#000"/>"##, m = h / 2.0);
    (svg(280, 84, &line), svg(280, 84, &area))
}

// MARK: Tray icon

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayGlyph {
    /// The earbuds mark at this opacity (percent).
    Buds(u8),
    Level(u8),
}

/// Square RGBA picture, drawn for the exact pixel size so it stays sharp.
pub fn tray_icon(size: u32, glyph: TrayGlyph, color: [u8; 3]) -> Vec<u8> {
    const SAMPLES: u32 = 4;
    let (inside, opacity): (Box<dyn Fn(f32, f32) -> bool>, u32) = match glyph {
        TrayGlyph::Buds(percent) => (Box::new(in_buds), percent.into()),
        TrayGlyph::Level(level) => (Box::new(move |x, y| in_number(level, x, y, size)), 100),
    };
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let at = |p: u32, s: u32| (p as f32 + (s as f32 + 0.5) / SAMPLES as f32) / size as f32;
            let hits =
                (0..SAMPLES * SAMPLES).filter(|s| inside(at(px, s % SAMPLES), at(py, s / SAMPLES))).count() as u32;
            out.extend_from_slice(&color);
            out.push((hits * 255 / (SAMPLES * SAMPLES) * opacity / 100) as u8);
        }
    }
    out
}

/// Two mirrored buds: a round head with a stem. Coordinates are 0..1.
fn in_buds(x: f32, y: f32) -> bool {
    let x = if x > 0.5 { 1.0 - x } else { x };
    let head = (x - 0.22).hypot(y - 0.32) < 0.2;
    let stem = (x - 0.35).hypot(y - y.clamp(0.32, 0.86)) < 0.075;
    head || stem
}

/// Seven-segment digits aligned to whole pixels.
fn in_number(level: u8, x: f32, y: f32, size: u32) -> bool {
    const SEGMENTS: [u8; 10] = [0x3F, 0x06, 0x5B, 0x4F, 0x66, 0x6D, 0x7D, 0x07, 0x7F, 0x6F];
    let text = level.min(100).to_string();
    let digits = text.len() as f32;
    let px = size as f32;
    let gap = (px / 16.0).round().max(1.0);
    let stroke = (px / if digits > 2.0 { 12.0 } else { 8.0 }).round().max(1.0);
    let width = ((px - gap * (digits - 1.0)) / digits).floor().min((px * 0.45).round());
    let height = (px * 0.8).round();
    let left = ((px - width * digits - gap * (digits - 1.0)) / 2.0).floor();
    let top = ((px - height) / 2.0).floor();

    let (x, y) = (x * px - left, y * px - top);
    if x < 0.0 || !(0.0..height).contains(&y) {
        return false;
    }
    let index = (x / (width + gap)).floor();
    let x = x - index * (width + gap);
    let Some(digit) = text.as_bytes().get(index as usize).filter(|_| x < width) else { return false };
    let segments = SEGMENTS[usize::from(digit - b'0')];
    let middle = ((height - stroke) / 2.0).round();
    let (is_left, is_right) = (x < stroke, x >= width - stroke);
    let (upper, lower) = (y < middle + stroke, y >= middle);
    [
        y < stroke,
        is_right && upper,
        is_right && lower,
        y >= height - stroke,
        is_left && lower,
        is_left && upper,
        upper && lower,
    ]
    .iter()
    .enumerate()
    .any(|(bit, hit)| *hit && segments & (1 << bit) != 0)
}
