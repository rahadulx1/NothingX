//! Nothing X for Windows: control Nothing and CMF earbuds from the tray.
//!
//! Other systems can run it with `--demo` (simulated earbuds) for development.
// The tray is Windows-only, so its helpers look unused elsewhere.
#![cfg_attr(not(windows), allow(dead_code))]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod art;
mod link;
mod platform;
mod settings;
mod snapshot;
mod view;

use std::sync::OnceLock;

slint::include_modules!();

static LOG: OnceLock<std::sync::Mutex<std::fs::File>> = OnceLock::new();

/// Writes to the debug log when `--debug` is on.
pub fn log(message: &str) {
    use std::io::Write;
    if cfg!(debug_assertions) {
        eprintln!("[nothing-x] {message}");
    }
    if let Some(Ok(mut file)) = LOG.get().map(|f| f.lock()) {
        let seconds =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        let _ = writeln!(file, "{seconds:.3} {message}");
    }
}

pub struct Options {
    /// Simulate earbuds with this name instead of using Bluetooth.
    pub demo: Option<String>,
    /// Start in the tray without opening the panel.
    pub background: bool,
    /// Render every page to this folder, then exit.
    pub snapshot: Option<std::path::PathBuf>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| args.iter().find_map(|a| a.strip_prefix(name)?.strip_prefix('=').map(str::to_owned));

    if flag("--debug") {
        if let Some(dir) = platform::data_dir() {
            std::fs::create_dir_all(&dir)?;
            let _ = LOG.set(std::fs::File::create(dir.join("debug.log"))?.into());
        }
    }
    std::panic::set_hook(Box::new(|info| log(&format!("panic: {info}"))));

    let snapshot = value("--snapshot").map(Into::into);
    let demo = value("--demo")
        .or_else(|| (flag("--demo") || snapshot.is_some() || !cfg!(windows)).then(|| "CMF Buds 2 Plus".to_owned()));
    let options = Options { demo, background: flag("--background"), snapshot };

    // Only one copy: a second launch just opens the running one's panel.
    if options.demo.is_none() && !platform::claim_single_instance(app::show_from_any_thread) {
        return Ok(());
    }
    let result = app::run(options);
    if let Err(error) = &result {
        log(&format!("fatal: {error}"));
        platform::show_error(&format!("Nothing X could not start.\n\n{error}"));
    }
    result
}
