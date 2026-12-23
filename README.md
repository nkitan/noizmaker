# NoizMaker — Launchloop Studio

Full music-production pipeline for the Novation Launchkey Mini 25 MK4: modeled synth platform ->
16-pad sampler -> modern step/live sequencer -> stereo engine, wrapped in a React + TypeScript + Vite
+ Tailwind CSS 3 hardware-style desktop DAW (Tauri v2 + Rust DSP).

See [`docs/PIPELINE.md`](docs/PIPELINE.md) for the complete synth/sampler/sequencer/MIDI reference.

## Pipeline highlights

- **Synth platform**: 10 built-in modeled engines inspired by Analog Lab, Massive, Sylenth1, Vital,
  Serum, Pigments, Phase Plant, OB-Xd, Diva and Reaktor 6. 16 voices, 7-voice unison, PolyBLEP
  oscillators, mipmapped band-limited wavetable/additive/phase-distortion/FM paths,
  LP12/LP24/HP/BP/Notch TPT filter, dual ADSR, dual LFOs (filter + pitch), drive, chorus,
  ping-pong delay, reverb, master DC blocker + soft limiter.
- **Sampler**: 16 pads with per-pad ADSR, resonant filter, one-shot/gate/loop/reverse/ping-pong
  modes, loop start/end + crossfade, trim, coarse/fine pitch, velocity sensitivity, choke groups,
  Hermite interpolation, band-limited sinc resampling, 32-bit float WAV I/O and built-in factory pads.
- **Sequencer**: 8 patterns x 8 UI channels x 64 steps; per-step probability, micro-shift, ratchet
  (1-4), gate multiplier and accent; per-channel mute/solo; synth or sampler-pad channel sources;
  quantized live recording of keyboard notes and sampler pad hits.
- **Launchkey Mini 25 MK4**: DAW-mode handshake, pads/keys/encoders/transport, mode-aware record
  button, step mirror, pad LED feedback, OLED status and hot-plug recovery.
- **Audio streaming architecture**: bounded command draining per callback, retrying ring-buffer
  forwarder, preallocated project snapshots/loop exports, `Arc<str>` sample names, 32-bit float
  WAV I/O, band-limited windowed-sinc sample-rate conversion, and centralized `protocol::PARAM_SPECS`.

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
  restores it). The demo engine mirrors the modeled synth controls, sampler ADSR/filter/loop
  controls and modern step fields for browser preview.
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
| `R` | Arm/disarm live sequencer recording |
| `Ctrl+S` | Save project |
| Knob: drag, `Shift` = fine, double-click = reset, wheel/arrows too | |
| Pad: click = trigger, `Shift`/`right-click` = arm resample | |
| Steps: click = toggle, drag across = paint, click step = inspect (velocity/note/probability) | |

## Architecture

- `src/lib/tauriBridge.ts` — typed `Command` union, Tauri IPC or demo routing, telemetry normalization.
- `docs/PIPELINE.md` — synth models, sampler voice, sequencer step/live-record and Launchkey MK4 map.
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
- **Samples**: WAV loading accepts PCM 8/16/24/32-bit and 32-bit float for mono/stereo, rejects
  empty/unsupported files with an actionable error, sanitizes non-finite values, resamples to the
  engine rate with a band-limited windowed sinc filter, and preserves signed stereo min/max peaks.
  Project samples, loop exports and master exports are written as 32-bit IEEE float WAV
  (bit-transparent from the f32 engine bus). `get_pad_peaks` returns an empty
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
  WAVs play through WebAudio with ADSR/filter/loop-region controls (crossfade/ping-pong are
  simplified). Hardware status polls `hardware_status` every 2 s on desktop; in the browser it
  reports demo mode.
- **Pipeline boundaries**: the ten synth models are original built-in DSP engines inspired by the
  named products, not third-party plugin hosts. Sampler pads are monophonic per pad; time-stretch,
  slicing and velocity layers are not implemented. Sequencer live recording captures note-on
  timing with default gate length; pattern chaining/song mode is not implemented.

## Desktop build (Tauri v2 + Rust) — integration notes

System deps (Arch): `sudo pacman -S webkit2gtk-4.1 gtk3 libappindicator-gtk3 alsa-lib` (Debian equivalents per Tauri docs). Then:

```bash
cargo test -p protocol -p dsp-engine -p midi-mk4   # 60 tests, no display/audio needed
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
cargo test --workspace   # 75 tests; requires dist/ first: src-tauri embeds it via
                         # generate_context! (frontendDist in tauri.conf.json);
                         # without it the build fails in the Tauri macro.
                         # Rust-only alternative (no dist needed):
                         # cargo test -p protocol -p dsp-engine -p midi-mk4
cargo clippy --workspace --all-targets -- -D warnings   # same dist/ prerequisite
```

## License

MIT — see [LICENSE](LICENSE).
