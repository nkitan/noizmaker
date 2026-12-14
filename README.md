# NoizMaker — Launchloop Studio (frontend)

React + TypeScript + Vite + Tailwind CSS 3 DAW frontend. Dark, dense, hardware-style UI:
transport bar, FL-style channel rack / step sequencer, MPC pad grid, Serum-style synth rack,
8-track looper deck, waveform editor, hardware status and audio settings.

## Run

```bash
npm install
npm run dev        # browser preview on http://127.0.0.1:1420 (demo engine)
npm run build      # tsc + vite build → dist/
```

Desktop (Rust backend in `src-tauri/` + `crates/`, owned separately):

```bash
npm run tauri dev  # if the Tauri CLI is wired in src-tauri; otherwise: cargo tauri dev
```

## Demo mode vs desktop mode

- **Browser (`npm run dev`)**: no Tauri runtime detected → `src/lib/tauriBridge.ts` routes every
  command to `src/lib/demoEngine.ts`, a self-contained WebAudio engine (2-osc poly synth with
  filter/drive/delay/reverb/chorus, synthesized + loaded-sample pads, lookahead step sequencer,
  MediaRecorder looper/resampler on a stream tap, ~30 fps telemetry). Project save downloads a
  JSON file and also keeps a copy in `localStorage`.
- **Desktop (Tauri v2)**: `window.__TAURI_INTERNALS__` present → commands go over IPC
  (`audio_command`, `get_project`, `save_project`, `open_project`, `export_loop`,
  `export_master`, `audio_settings`, `set_audio_settings`, `hardware_status`,
  `get_pad_peaks`) and telemetry/peaks arrive as Tauri events (`telemetry`, `pad-peaks`).
  Wire format is the JSON `Command` union in `tauriBridge.ts`, mirroring `crates/protocol`.

## Shortcuts

| Key | Action |
|---|---|
| `Space` | Play / stop |
| `A W S E D F T G Y H U J K O L P ; '` | Piano keys (from C of current octave) |
| `Z` / `X` | Octave down / up |
| `1`–`8` | Trigger pads 1–8 |
| `←` / `→` | Previous / next pattern |
| `Ctrl+S` | Save project |
| Knob: drag, `Shift` = fine, double-click = reset, wheel/arrows too | |
| Pad: click = trigger, `Shift`/`right-click` = arm resample | |
| Steps: click = toggle, drag across = paint, click step = inspect (velocity/note/probability) | |

## Architecture

- `src/lib/tauriBridge.ts` — typed `Command` union, Tauri IPC or demo routing, telemetry normalization.
- `src/lib/demoEngine.ts` — browser WebAudio engine (synth voices, pads, sequencer scheduler, looper, resampler).
- `src/store/useStudioStore.ts` — Zustand store: `PARAM_DEFS` (all protocol `ParamId`s), pads, looper tracks,
  8 patterns × 8 channels × 64 steps, telemetry, hardware, audio settings. Actions optimistically update
  local state and forward to the bridge.
- `src/components/ui/` — hand-written shadcn-style primitives (button, slider, switch, tabs, card, badge, dialog, separator) on Tailwind + a local `cn` util. No Radix dependency.
- `src/components/{layout,synth,sampler,looper,sequencer}/` — TransportBar, HardwareStatus,
  AudioSettingsDialog, RotaryKnob, SynthRack, PianoKeys, PadGrid, WaveformEditor,
  LooperDeck/LoopTrackCard, ChannelRack/StepButton/VelocityLane.

## Shortcuts taken (demo-only simplifications)

- Looper records the master tap with `MediaRecorder` for one bar, then loops an `Audio` element; overdub re-records the live mix and replaces the take (undo swaps back).
- Resample records the tap for the armed bars and decodes it into the pad; unsupported codecs fail silently.
- Pad sounds without a loaded file are synthesized per pad class; loaded WAVs play through WebAudio with trim/pitch.
- Hardware status polls `hardware_status` every 2 s on desktop; in the browser it reports demo mode.

## Desktop build (Tauri v2 + Rust) — integration notes

System deps (Arch): `sudo pacman -S webkit2gtk-4.1 gtk3 libappindicator-gtk3 alsa-lib` (Debian equivalents per Tauri docs). Then:

```bash
cargo test -p protocol -p dsp-engine -p midi-mk4   # 19 tests, no display/audio needed
npm install && npm run build
cargo tauri dev                                     # or: cd src-tauri && cargo run
```

Architecture: `src-tauri/src/audio_host.rs` runs the `dsp-engine` on the cpal callback thread.
Shortcuts vs the full spec, deliberate for v1:

- Engine sits behind `Arc<Mutex<_>>`; the callback uses `try_lock` and outputs silence on
  contention instead of blocking (hard-RT safe). Commands are applied by a forwarder thread
  between blocks. Upgrade path: drain `rtrb` inside the callback, engine owned outright.
- Master Export is toggle-style: first press starts recording, second writes `master.wav`.
- Opening a project applies it in the Rust engine; the React store keeps its last-known
  pattern/params until the next edit (no full project→store resync yet).
- Launchkey OLED SysEx body and palette indices are best-known values (see `crates/midi-mk4`);
  verify against hardware — LED/hot-plug paths are unit-tested, not run on a real device here.
