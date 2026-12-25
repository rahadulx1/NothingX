# Nothing X for Windows

Control Nothing and CMF earbuds from the Windows tray. A native Rust port of the
macOS app [nothing-x](https://github.com/rahadulx1/nothing-x). It talks to the
earbuds directly over Bluetooth: no account, no internet, no telemetry.

> **Early version.** The Bluetooth part has not been tried on real earbuds yet.
> See [Testing on real earbuds](#testing-on-real-earbuds).

**[Download NothingX.exe](https://github.com/rahadulx1/NothingX/releases/latest/download/NothingX.exe)** (Windows 10 or 11, 64-bit)

## Features

- Battery for each bud and the case, with alerts at 20% and 10%
- Noise Cancellation (with intensity), Transparency, Off
- Bass Enhance, equalizer presets, a 3-band custom EQ and your own saved presets
- In-Ear Detection, Low Latency, Personal Sound, Spatial Audio, Dual Connection, Find Buds
- Tap gestures for each bud, and the Ear Tip Fit Test
- Light and dark mode, Nothing red or your Windows accent color, Start with Windows

Each model only shows what it supports. The model list is the Mac app's.

## Use

1. Pair and connect the earbuds in **Settings › Bluetooth & devices**.
2. Download and run `NothingX.exe`. There is nothing to install. It isn't signed, so SmartScreen may
   warn: choose **More info › Run anyway**.
3. Click the tray icon to open the panel; right-click it for options. Windows may hide
   new icons behind the **^** arrow. Drag it out to keep it visible.

If it stays on "Connecting…", close the Nothing X or CMF app on your phone. The earbuds
accept one controller at a time. If that doesn't help, disconnect and reconnect them in
Windows Settings.

Settings are in `%APPDATA%\NothingX\settings.json`.

## Differences from the Mac app

- The tray icon can show one number (average or lowest). Windows has no text beside tray
  icons, so hover over it to see every level.
- It doesn't reset a stuck Bluetooth link by itself.
- The panel is solid, not translucent.
- Start with Windows is off until you turn it on.

## Testing on real earbuds

Run `NothingX.exe --debug`, try each control, then look at `%APPDATA%\NothingX\debug.log`.
It holds every message to and from the earbuds, including their serial number, so check it
before sharing.

`NothingX.exe --demo` runs with simulated earbuds. `--demo="Nothing Ear (a)"` picks a model.

## Build

On Windows, with [Rust](https://rustup.rs) installed:

```
cargo test --workspace
cargo build --release -p nothing-x
```

From macOS or Linux, `scripts/build-windows.sh` makes `dist/NothingX.exe`. `cargo run -p nothing-x`
opens the panel there with simulated earbuds.

| Path | What it is |
| --- | --- |
| `crates/nothing-kit` | Protocol, model table, device logic and simulated earbuds. No UI or Bluetooth. |
| `crates/app/ui` | The panel, in Slint |
| `crates/app/src/platform/windows` | Bluetooth, tray icon, notifications, registry |

## Credits

MIT licensed. Based on the Mac app by farhancdr, which builds on
[nothing-x-mac](https://github.com/yashraut362/nothing-x-mac) by Yash Raut,
[ear-web](https://github.com/radiance-project/ear-web) for the protocol and model data, and
protocol facts from [nikiomori/nothing-x-macos](https://github.com/nikiomori/nothing-x-macos).
Icons from [Lucide](https://lucide.dev) (ISC). UI made with [Slint](https://slint.dev).

Unofficial. Not affiliated with or endorsed by Nothing Technology Limited.
