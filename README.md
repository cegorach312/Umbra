# Umbra

**Ambient procedural noise & soundscape mixer for Windows.**

[![License: MIT](https://img.shields.io/badge/License-MIT-D4955A.svg)](LICENSE)
[![Platform: Windows x64](https://img.shields.io/badge/Platform-Windows%20x64-181614.svg)](https://github.com/cegorach312/umbra/releases)
[![Built with Rust + Slint](https://img.shields.io/badge/Built%20with-Rust%20%2B%20Slint-D4955A.svg)](https://slint.dev/)

---

## Why Umbra?

Most noise generators either run inside a heavy Electron/browser tab, charge recurring subscriptions, or loop short audio files with audible seams.

**Umbra** synthesizes every sound **100% procedurally in real time** using pure-Rust DSP — no `.wav` or `.mp3` loops, no internet connection required, and a single standalone executable (`~15 MB`) built with [Slint](https://slint.dev/) and [cpal](https://github.com/RustAudio/cpal). When minimized to the Windows system tray, UI rendering and waveform updates sleep completely.

---

## Features

### 12 Real-Time Procedural Audio Channels
- **Noises**
  - **Brown Noise** *(hero channel)* — leaky integrator + DC blocker + 2-pole SVF warmth filter (`95 Hz – 1.5 kHz`) and adjustable sub-bass body
  - **Pink Noise** — balanced `-3 dB/oct` natural warmth
  - **White Noise** — full-spectrum air with gentle high-frequency silk filtering
  - **Green Noise** — organic midrange canopy (`~500 Hz` resonant contour)
  - **Grey Noise** — psychoacoustic equal-loudness contour
  - **Blue Noise** — crisp `+3 dB/oct` mist
  - **Violet Noise** — delicate `+6 dB/oct` acoustic veil
- **Nature**
  - **Rain** — filtered patter bed with stochastic stereo micro-droplet pings
  - **Wind** — dual sweeping resonant SVF gusts with slow stereo drift
  - **Ocean Waves** — asymmetric shoreline surge, low brown wash, and cresting foam
- **Rhythms**
  - **Binaural Beats** — phase-pure stereo sine offset with quick neural band presets (`Delta`, `Theta`, `Alpha`, `Beta`, `Gamma`) plus exact Beat (`1–40 Hz`) and Carrier (`100–400 Hz`) sliders
  - **Ambient Drone** — warm detuned harmonic pad (root + fifth + octave)

### Progressive-Disclosure Ambient Dark UI
- Clean channel cards showing only what you need at a glance (mute indicator, volume slider, `%` readout, and `Tune` button).
- Slide-up **Tune** drawer for per-channel **Warmth / Tone**, **Stereo Width**, **Organic Breathing (LFO)**, and channel-specific **Character** controls.
- Live 36-bar waveform header that automatically pauses when the window is hidden to the tray.

### Windows Background & Device Integration
- **System Tray Resident**: Closing the window hides Umbra to the system tray; tray icon and tooltip reflect active playback and running timers, with quick access to Play/Pause, Presets, and Sleep Timer.
- **Single-Instance Guard**: Launching `umbra.exe` while already running brings the existing window to focus.
- **Launch at Startup**: Optional Windows Registry startup integration (`--minimized`) that remembers your previous playback state.
- **WASAPI Output Control**: Select `System Default` or a specific audio device, with **auto-pause on headphone disconnect** so noise never unexpectedly blasts through laptop speakers.

### Timers & Presets
- **Sleep Timer**: `15m` – `120m` countdown with a smooth 60-second fade-out before pausing.
- **Focus (Pomodoro) Timer**: Configurable Focus / Break intervals with a gentle synthesized chime on phase transitions and automatic audio ducking during breaks.
- **Presets & Persistence**: 6 curated built-in presets (*Deep Brown*, *Velvet Rain*, *Midnight Ocean*, *Alpha Focus*, *Library Hush*, *Nordic Wind*), custom mix saving in `%APPDATA%\Umbra\config.json`, and JSON Preset Import/Export.

---

## Download

Grab the latest standalone `umbra.exe` (no installer required) from the **[Releases](https://github.com/cegorach312/umbra/releases)** page.

---

## Build from Source

### Prerequisites
- Windows (x86_64 MSVC toolchain)
- [Rust](https://rustup.rs/) (`stable`)

### Commands

```powershell
git clone https://github.com/cegorach312/umbra.git
cd umbra

# Run unit tests (DSP, timers, preset import/export)
cargo test --locked

# Build optimized standalone release executable
cargo build --release --locked
```

The compiled binary will be at `target\release\umbra.exe`.

---

## License

MIT License — see [LICENSE](LICENSE) for details.
