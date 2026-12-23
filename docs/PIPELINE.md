---
title: Music Production Pipeline
description: Synth platform, modern sampler, sequencer and Launchkey Mini 25 MK4 integration architecture and feature reference.
status: accepted
owner: audio
updated: 2026-12-23
tags: [synth, sampler, sequencer, midi, dsp]
source_of_truth_for: [synth engine models, sampler voice features, sequencer step features, live recording, Launchkey MK4 mapping]
---

# Music Production Pipeline

Noizmaker is one integrated pipeline: synth sound design -> sampler capture/resample -> sequencer composition -> audio output. All real-time work runs in `crates/dsp-engine` with zero allocation, locks or logging in `process_block`.

## 1. Synth Platform

`ParamId::SynthEngine` selects one of ten built-in modeled engines. These are original Noizmaker DSP models inspired by the named instruments, not bundled third-party plugins:

| Model | Inspired by | DSP character |
|---|---|---|
| 0 Analog Lab | Arturia Analog Lab | 2-osc poly, warm filter, chorus |
| 1 Massive | Native Instruments Massive | 2048-point wavetable morph + unison |
| 2 Sylenth1 | LennarDigital Sylenth1 | 5+ voice supersaw, wide stereo |
| 3 Vital | Vital Audio Vital | spectral table + morph + LFO movement |
| 4 Serum | Xfer Records Serum | FM/PM hybrid oscillators |
| 5 Pigments | Arturia Pigments | additive harmonic stack + modulation |
| 6 Phase Plant | Kilohearts Phase Plant | phase distortion + FM routing |
| 7 OB-Xd | discoDSP OB-Xd | vintage drift + chorus poly |
| 8 Diva | u-he Diva | analog drift + thick sub |
| 9 Reaktor 6 | Native Instruments Reaktor 6 | modular FM + phase distortion hybrid |

Shared voice architecture (`crates/dsp-engine/src/synth.rs`):

- 16-voice polyphony with oldest/released voice stealing and clean re-trigger phase handling.
- Band-limited PolyBLEP sine/saw/square/triangle/wave blend, adjustable pulse width and shape.
- 7-voice unison with stereo spread and adjustable detune.
- FM/PM modulation (`FmAmount`, `FmRatio`) and wavetable/additive/phase-distortion paths.
- Stable TPT state-variable filter: LP12, LP24, HP, BP, Notch, drive, mix, modulation envelope.
- Dual ADSR, two LFOs with filter and pitch destinations, glide, velocity sensitivity.
- Global stereo output with per-voice stereo unison panning.
- Effects: chorus, tempo-synced ping-pong delay, Freeverb-style reverb, master soft limiter.

All parameters are smoothed per block except discrete mode/type selectors. The UI `SynthRack` exposes model presets, unison, shape/FM, filter type and all modulation controls.

## 2. Sampler

`crates/dsp-engine/src/sampler.rs` provides 16 pads with Arc-backed stereo buffers (cheap host clones, no copy on load) and:

- Per-pad ADSR amplitude envelope (attack/decay/sustain/release).
- Per-pad resonant TPT low-pass filter with bypass at cutoff 1.0 / resonance 0.
- Play modes: One-shot, Gate, Loop, Reverse, Ping-Pong (`SampleMode` 0..4).
- Independent start/end trim and loop start/end with loop crossfade.
- Coarse pitch, fine cents, pan, gain, velocity sensitivity and choke groups.
- Cubic Hermite interpolation for pitch-shifted playback; band-limited
  Blackman-windowed sinc resampling on WAV load and export paths.
- Resampling from the synth bus into any pad (bars or unlimited/gated).
- Built-in factory one-shot pads when no WAV is loaded.
- Persistence of pads/loops/master exports as 32-bit IEEE float stereo WAV
  (bit-transparent f32 master, no integer quantization), plus per-pad voice
  parameters in the project file (with backward-compatible fallback for older projects).

The `WaveformEditor` shows trim, loop region and all per-pad voice controls. Loaded parameters are stored per pad in the UI and applied to the selected pad in the engine.

Known sampler boundary: one active voice per pad (retrigger restarts the voice); time-stretch, slicing and multi-velocity layers are not implemented.

## 3. Sequencer

`crates/dsp-engine/src/sequencer.rs` + `crates/dsp-engine/src/lib.rs` provide:

- 8 patterns x 16 internal channel rows (8 serialized/UI channels) x 64 steps.
- Per-step: active, velocity, note, probability, micro-shift, ratchet (1-4 hits), gate length multiplier and accent.
- Per-channel mute and solo (bit-packed in telemetry, serialized in project).
- Global pattern length (1-64), swing, tempo-synced step scheduling with sample-accurate micro-shift and ratchets.
- Channel sources: synth or any sampler pad (`pad:0..15`).
- Live recording: `SetRecording { recording }` quantizes incoming MIDI synth notes and sampler pad hits to the nearest 16th step in the active pattern. Synth notes write to the selected channel; pad hits route to an existing channel mapped to that pad or configure the selected channel.
- Project schema supports all step fields with serde defaults for backward compatibility.

UI `ChannelRack` adds mute/solo controls per row, ratchet/gate/accent/micro-shift inspectors, step accents and live-record status. `TransportBar` has a `Seq Rec` arm button and `R` shortcut.

Known sequencer boundary: pattern chaining/song arrangement and per-pattern lengths are not implemented; live note recording captures note-on timing and defaults gate length.

## 4. Launchkey Mini 25 MK4 Integration

`crates/midi-mk4` handles DAW mode handshake, both input ports, hot-plug, LED/OLED output and Shift-aware mapping:

- Pads in DAW layout (0x60..0x77) and DAW-Drum fallback (ch10 notes 36..51).
- Mode-specific pad behavior: Looper (arm/mute/clear), Sampler (select/trigger/release, Shift = resample), Sequencer (toggle steps, mirror synced from engine snapshot).
- Sequencer pads show the 16-step page: active steps amber, beat markers blue, playhead white, armed recording pulse.
- Transport Play/Stop/FN controls; Record button arms live sequencer recording in Sequencer mode, looper track 1 in Looper mode, resample in Sampler mode.
- Track buttons switch patterns; pad bank buttons switch channels; encoders are mode-specific incl. sampler loop/filter controls; Shift = fine.
- OLED shows BPM, mode, bar/beat or pad/channel and REC state; only resent on visible change.
- Telemetry sync mirrors playing, pattern, channel, selected pad, recording and step mirror to the driver.
- Unplug stops transport and clears notes; reconnect re-handshakes; handshake burst is gated to prevent stuck notes or accidental starts.

## 5. Resource & Reliability Invariants

- No allocations, locks (except try-lock master-recorder capture), I/O or logging inside the audio callback or `process_block`. Pad names are `Arc<str>` so sample loads clone without heap allocation. Looper export copies into a host-preallocated buffer.
- Bounded command draining per audio callback (256 requests) prevents UI/MIDI bursts starving render; the forwarder retries on ring-full instead of dropping requests or exiting.
- Master recorder appends only within its preallocated capacity; audio stream errors are counted and exposed in audio settings.
- Mipmapped band-limited wavetable tables + PolyBLEP oscillators minimize aliasing; master bus has a DC blocker and soft limiter.
- Parameter defaults/ranges centralized in `protocol::PARAM_SPECS` (single source of truth).
- Fixed voice arrays, fixed pending-event capacity, preallocated FX/looper/sampler state.
- All parameter updates are clamped/sanitized; NaN/inf inputs are ignored.
- Project load validates every sample before mutating engine state; WAV/load paths validate file names and ranges.
- Project snapshots and looper exports are filled into host-preallocated buffers; pad names use `Arc<str>`; cleared sampler pads reuse a shared empty buffer.
- WAV writes are 32-bit IEEE float; sample-rate conversion uses a 32-tap Blackman-windowed sinc with anti-alias cutoff when downsampling.
- Band-limited mipmapped wavetable tables keep harmonics below Nyquist per note; PolyBLEP covers saw/square/pulse/discontinuous wave blends.
- IPC parser rejects unknown commands, out-of-range values and non-finite numbers.
- Offline tests cover every synth model/filter type, sampler modes/filter/envelope, sequencer ratchet/gate/accent, mute/solo, live recording, MIDI transports/encoders and project round-trip.
