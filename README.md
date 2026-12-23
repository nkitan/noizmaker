# NoizMaker — Launchloop Studio (frontend)

React + TypeScript + Vite + Tailwind CSS 3 DAW frontend. Dark, dense, hardware-style UI:
transport bar, FL-style channel rack / step sequencer, MPC pad grid, Serum-style synth rack,
8-track looper deck, waveform editor, hardware status and audio settings.

## Run

```bash
pnpm install
pnpm run dev        # browser preview on http://127.0.0.1:1420 (demo engine)
pnpm run build      # tsc + vite build → dist/
```

Desktop (Rust backend in `src-tauri/` + `crates/`, owned separately):

```bash
pnpm run build && cargo build -p noizmaker   # plain cargo build (Tauri CLI optional: cargo tauri dev)
```

## Demo mode vs desktop mode

- **Browser (`pnpm run dev`)**: no Tauri runtime detected → `src/lib/tauriBridge.ts` routes every
  command to `src/lib/demoEngine.ts`, a self-contained WebAudio engine (2-osc poly synth with
  filter/drive/delay/reverb/chorus, synthesized + loaded-sample pads, lookahead step sequencer,
  MediaRecorder looper/resampler on a stream tap, ~30 fps telemetry). Project save downloads a
  JSON snapshot and also keeps the full project state in `localStorage` (the demo Open button
  restores it).
- **Desktop (Tauri v2)**: `window.__TAURI_INTERNALS__` present → commands go over IPC
  (`send_command`, `get_project`, `save_project`, `open_project`, `load_sample`, `export_loop`,
  `export_master`, `audio_settings`, `set_audio_settings`, `hardware_status`, `set_mode`,
  `sync_hardware_sequencer`, `get_pad_peaks`) and telemetry/peaks arrive as Tauri events
  (`telemetry`, `pad-peaks`). Wire format is the JSON `Command` union in `tauriBridge.ts`,
  mirroring `crates/protocol`. User-visible file/settings operations surface backend errors
  in the transport status line instead of failing silently.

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

## Behavior notes and limits

- **Projects**: Desktop `save_project` treats the path as a `.llproj` directory and writes
  `project.json` plus `samples/`; the default save path is `noizmaker-project.llproj`.
  `open_project` validates and loads every referenced WAV before mutating engine/UI state, so a
  missing/corrupt sample fails cleanly without leaving a half-open project. The UI prompt is
  still a plain `window.prompt`.
- **Samples**: WAV loading accepts PCM 8/16/24/32-bit for mono/stereo, rejects empty/unsupported
  files with an actionable error, resamples to the engine rate, and preserves signed stereo
  min/max peaks. 24-bit PCM uses full-scale signed scaling. `get_pad_peaks` returns an empty
  array for empty pads, and the waveform editor clears stale peaks on load/clear/failure.
- **Validation**: IPC command parsing rejects unknown enum actions, wrong field types,
  non-finite numbers, out-of-range pads/tracks/parameters, and oversized parameter arrays.
  Project JSON is normalized/sanitized on load (including `micro_shift`, step ranges, 16 sample
  slots, and channel-source variants).
- **Looper**: Stop pauses and keeps the loop in a muted state (matching the Rust engine), Play
  resumes, Undo swaps the previous take back, and Clear stops/cancels any active recorder and
  releases its object URLs. The demo editor's main play button unmutes a stopped loop instead of
  getting stuck in stop.
- **Demo engine**: Telemetry stays live across transport stop/start, stale scheduler callbacks
  are ignored after stop/restart, sequencer steps past the active pattern length are silent, and
  looper/resampler recorders are generation-guarded against clear/restart races.
- **Demo-only simplifications**: Looper records the master tap with `MediaRecorder` for one bar,
  then loops an `Audio` element; overdub re-records the live mix and replaces the take (undo swaps
  back). Resample records the tap for the armed bars and decodes it into the pad; unsupported
  codecs fail silently. Pad sounds without a loaded file are synthesized per pad class; loaded
  WAVs play through WebAudio with trim/pitch. Hardware status polls `hardware_status` every 2 s on
  desktop; in the browser it reports demo mode.

## Desktop build (Tauri v2 + Rust) — integration notes

System deps (Arch): `sudo pacman -S webkit2gtk-4.1 gtk3 libappindicator-gtk3 alsa-lib` (Debian equivalents per Tauri docs). Then:

```bash
cargo test -p protocol -p dsp-engine -p midi-mk4   # 49 tests, no display/audio needed
pnpm install && pnpm run build
cargo build -p noizmaker && ./target/debug/noizmaker   # or: cargo tauri dev
```

Architecture: a dedicated audio-host thread owns the cpal stream; the DSP
engine itself is owned by the audio callback, which drains an `rtrb` command
ring between blocks (no locks in the RT path). Project snapshot / pad and
looper export / project apply travel the same ring as requests with reply
channels, answered by the callback between blocks.

Verified on this machine: `cargo build -p noizmaker` succeeds and the binary
launches (ALSA warnings only — no audio device in the sandbox). Hardware
paths (Launchkey LEDs/OLED/hot-plug) are unit-tested, not run on a device.

Remaining known limits:

- Opening a project resyncs params/patterns/pads into the React store from the
  Rust engine snapshot, but the filepath prompt is a plain `window.prompt`.
- Launchkey OLED SysEx body and palette indices are best-known values
  (see `crates/midi-mk4`); verify against hardware.
- Master export is a two-call flow (first starts recording, second stops and writes
  WAV); the frontend button reflects that, but a stop with no captured frames reports
  the backend error rather than writing an empty file.

## Project Structure

```text
noizmaker/
├── src/                       # React + TypeScript frontend (Vite)
│   ├── App.tsx, main.tsx
│   ├── lib/
│   │   ├── tauriBridge.ts     # Typed Command union; Tauri IPC or demo-engine routing
│   │   ├── demoEngine.ts      # Browser WebAudio engine (demo mode)
│   │   └── synthWindow.ts
│   ├── store/useStudioStore.ts# Zustand store (params, pads, looper, patterns, telemetry)
│   └── components/            # layout/, synth/, sampler/, looper/, sequencer/, ui/ (shadcn-style)
├── src-tauri/                 # Tauri v2 desktop shell (package `noizmaker`, audio host thread)
├── crates/
│   ├── protocol/              # Shared command/param wire types (mirrored by tauriBridge.ts)
│   ├── dsp-engine/            # Synth/FX/sequencer/looper/sampler DSP (synth.rs, fx.rs, ...)
│   └── midi-mk4/              # Launchkey MK4 MIDI/LED/OLED integration
├── index.html, vite.config.ts, tailwind.config.js, tsconfig.json
├── Cargo.toml                 # Rust workspace (protocol, dsp-engine, midi-mk4, src-tauri)
└── package.json               # Frontend scripts: dev / build / preview / typecheck
```

## Development

```bash
pnpm install
pnpm run typecheck       # frontend type check
pnpm run build           # frontend production build (Vite) -> dist/
cargo test --workspace   # 63 tests; requires dist/ first: src-tauri embeds it via
                         # generate_context! (frontendDist in tauri.conf.json);
                         # without it the build fails in the Tauri macro.
                         # Rust-only alternative (no dist needed):
                         # cargo test -p protocol -p dsp-engine -p midi-mk4
cargo clippy --workspace --all-targets -- -D warnings   # same dist/ prerequisite
```

## License

MIT — see [LICENSE](LICENSE).
