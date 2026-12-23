//! 8 looper tracks. Buffers preallocated to max_frames (interleaved stereo).
//! Loop length fixed at record start = 4 bars at then-current bpm, clamped to max.
//! Overdub undo snapshot is taken lazily on first overdub write (one memcpy then).
use protocol::{LoopState, LooperAction};

pub struct Track {
    pub buffer: Vec<f32>,
    pub undo: Vec<f32>,
    pub len_frames: usize, // valid frames in buffer
    pub undo_len: usize,
    pub has_undo: bool,
    pub state: LoopState,
    pub muted_from: LoopState,
    pub pos: usize, // frames
    pub snap_done: bool,
}
impl Track {
    fn new(max_frames: usize) -> Self {
        Self {
            buffer: vec![0.0; max_frames * 2],
            undo: vec![0.0; max_frames * 2],
            len_frames: 0,
            undo_len: 0,
            has_undo: false,
            state: LoopState::Empty,
            muted_from: LoopState::Playing,
            pos: 0,
            snap_done: false,
        }
    }
}

pub struct Looper {
    pub tracks: [Track; 8],
    pub max_frames: usize,
    pub sr: f32,
}

impl Looper {
    pub fn new(sr: f32, max_frames: usize) -> Self {
        Self {
            tracks: std::array::from_fn(|_| Track::new(max_frames)),
            max_frames,
            sr,
        }
    }

    pub fn loop_frames_for_bpm(&self, bpm: f32) -> usize {
        let spb = self.sr * 60.0 / bpm.max(20.0); // samples per beat
        ((4.0 * 4.0 * spb) as usize).clamp(1, self.max_frames) // 4 bars
    }

    fn begin_recording(&mut self, t: usize, bpm: f32) {
        let len = self.loop_frames_for_bpm(bpm);
        let tr = &mut self.tracks[t];
        tr.len_frames = len;
        for s in tr.buffer[..tr.len_frames * 2].iter_mut() {
            *s = 0.0;
        }
        tr.pos = 0;
        tr.state = LoopState::Recording;
        tr.snap_done = false;
        tr.has_undo = false;
        tr.undo_len = 0;
    }

    pub fn action(&mut self, track: usize, act: LooperAction, bpm: f32) {
        if track >= 8 {
            return;
        }
        let tr = &mut self.tracks[track];
        match act {
            LooperAction::ArmRecord => {
                // Quantized start handled by engine at bar boundary (or immediate if stopped).
                if tr.state != LoopState::Recording {
                    tr.state = LoopState::Armed;
                }
            }
            LooperAction::Play => match tr.state {
                LoopState::Recording => {
                    tr.state = LoopState::Playing;
                    tr.pos = 0;
                }
                LoopState::Armed => { /* leave armed; engine starts it */ }
                LoopState::Muted => {
                    tr.state = tr.muted_from;
                }
                LoopState::Empty => {
                    if tr.len_frames > 0 {
                        tr.state = LoopState::Playing;
                    }
                }
                _ => {
                    tr.state = LoopState::Playing;
                }
            },
            LooperAction::Overdub => match tr.state {
                LoopState::Playing => {
                    tr.state = LoopState::Overdubbing;
                    tr.snap_done = false;
                }
                LoopState::Empty => {
                    tr.state = LoopState::Armed;
                }
                LoopState::Muted => {
                    tr.state = LoopState::Overdubbing;
                    tr.snap_done = false;
                }
                _ => {}
            },
            LooperAction::Mute => {
                if tr.state == LoopState::Playing
                    || tr.state == LoopState::Overdubbing
                    || tr.state == LoopState::Recording
                {
                    tr.muted_from = tr.state;
                    tr.state = LoopState::Muted;
                }
            }
            LooperAction::Unmute => {
                if tr.state == LoopState::Muted {
                    tr.state = tr.muted_from;
                }
            }
            LooperAction::Clear => {
                // Only zero regions that could have been written; avoids a
                // full max-buffer memset in the real-time audio callback.
                let used = (tr.len_frames * 2).min(tr.buffer.len());
                tr.buffer[..used].fill(0.0);
                let undo_used = (tr.undo_len * 2).min(tr.undo.len());
                tr.undo[..undo_used].fill(0.0);
                tr.len_frames = 0;
                tr.pos = 0;
                tr.state = LoopState::Empty;
                tr.has_undo = false;
                tr.undo_len = 0;
                tr.snap_done = false;
            }
            LooperAction::Undo => {
                if tr.has_undo && tr.undo_len > 0 {
                    // swap current <-> undo snapshot buffers (pointer swap, no RT alloc)
                    std::mem::swap(&mut tr.buffer, &mut tr.undo);
                    tr.len_frames = tr.undo_len;
                    tr.undo_len = 0;
                    tr.has_undo = false;
                    tr.snap_done = false;
                    if tr.len_frames > 0 {
                        tr.pos %= tr.len_frames;
                    } else {
                        tr.pos = 0;
                    }
                    if tr.state == LoopState::Overdubbing {
                        tr.state = LoopState::Playing;
                    }
                }
            }
            LooperAction::Stop => {
                // halt output but keep audio; represented as Muted(from Playing)
                if tr.len_frames > 0 {
                    tr.muted_from = LoopState::Playing;
                    tr.state = LoopState::Muted;
                } else {
                    tr.state = LoopState::Empty;
                }
                tr.pos = 0;
            }
        }
        let _ = bpm;
    }

    /// Start any armed tracks (called by engine at bar boundary / when transport stopped).
    pub fn start_armed(&mut self, bpm: f32) {
        for t in 0..8 {
            if self.tracks[t].state == LoopState::Armed {
                self.begin_recording(t, bpm);
            }
        }
    }

    /// Per-sample: record/overdub `inp`, return playback sample for this track.
    /// `xf_frames` = 10ms crossfade length at loop wrap.
    pub fn tick(&mut self, t: usize, inp_l: f32, inp_r: f32, xf: usize) -> (f32, f32) {
        let tr = &mut self.tracks[t];
        match tr.state {
            LoopState::Recording => {
                if tr.pos < tr.len_frames {
                    let i = tr.pos * 2;
                    tr.buffer[i] = inp_l;
                    tr.buffer[i + 1] = inp_r;
                    tr.pos += 1;
                    if tr.pos >= tr.len_frames {
                        tr.state = LoopState::Playing;
                        tr.pos = 0;
                    }
                } else {
                    tr.state = LoopState::Playing;
                    tr.pos = 0;
                }
                (0.0, 0.0)
            }
            LoopState::Playing | LoopState::Overdubbing => {
                if tr.len_frames == 0 {
                    return (0.0, 0.0);
                }
                let pos = tr.pos % tr.len_frames;
                let i = pos * 2;
                let mut l = tr.buffer[i];
                let mut r = tr.buffer[i + 1];
                // 10ms crossfade blending tail into head near wrap
                let xf = xf.min(tr.len_frames / 2);
                if xf > 0 && pos + xf >= tr.len_frames {
                    let k = (pos + xf - tr.len_frames) as f32 / xf as f32; // 0..1
                    let hi = (pos + xf - tr.len_frames) * 2;
                    l = l * (1.0 - k) + tr.buffer[hi] * k;
                    r = r * (1.0 - k) + tr.buffer[hi + 1] * k;
                }
                if tr.state == LoopState::Overdubbing {
                    if !tr.snap_done {
                        let n = tr.len_frames * 2;
                        tr.undo[..n].copy_from_slice(&tr.buffer[..n]);
                        tr.undo_len = tr.len_frames;
                        tr.has_undo = true;
                        tr.snap_done = true;
                    }
                    let mut nl = tr.buffer[i] + inp_l * 0.9;
                    let mut nr = tr.buffer[i + 1] + inp_r * 0.9;
                    if nl.abs() > 0.99 {
                        nl = nl.tanh();
                    }
                    if nr.abs() > 0.99 {
                        nr = nr.tanh();
                    }
                    tr.buffer[i] = nl;
                    tr.buffer[i + 1] = nr;
                }
                tr.pos = (pos + 1) % tr.len_frames;
                (l, r)
            }
            _ => (0.0, 0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorded_looper() -> Looper {
        let mut l = Looper::new(100.0, 4000);
        l.action(0, LooperAction::ArmRecord, 60.0);
        l.start_armed(60.0);
        // 100 Hz, 60 bpm => 1 beat = 100 frames, 4 bars = 1600 frames.
        assert_eq!(l.tracks[0].len_frames, 1600);
        for i in 0..10 {
            let _ = l.tick(0, 0.25, -0.25, 2);
            let _ = i;
        }
        l.action(0, LooperAction::Play, 60.0);
        assert_eq!(l.tracks[0].state, LoopState::Playing);
        l
    }

    #[test]
    fn overdub_undo_restores_snapshot_and_playhead() {
        let mut l = recorded_looper();
        let original = l.tracks[0].buffer[..4].to_vec();
        l.action(0, LooperAction::Overdub, 60.0);
        assert_eq!(l.tracks[0].state, LoopState::Overdubbing);
        let _ = l.tick(0, 0.9, 0.9, 2);
        assert!(l.tracks[0].has_undo);
        assert_eq!(l.tracks[0].undo_len, 1600);
        assert_ne!(l.tracks[0].buffer[..4], original[..]);
        l.action(0, LooperAction::Undo, 60.0);
        assert_eq!(l.tracks[0].state, LoopState::Playing);
        assert!(!l.tracks[0].has_undo);
        assert_eq!(l.tracks[0].len_frames, 1600);
        assert_eq!(l.tracks[0].buffer[..4], original[..]);
        assert!(l.tracks[0].pos < l.tracks[0].len_frames);
    }

    #[test]
    fn clear_resets_buffers_and_undo_state() {
        let mut l = recorded_looper();
        l.action(0, LooperAction::Overdub, 60.0);
        let _ = l.tick(0, 0.8, 0.8, 2);
        l.action(0, LooperAction::Clear, 60.0);
        let tr = &l.tracks[0];
        assert_eq!(tr.state, LoopState::Empty);
        assert_eq!(tr.len_frames, 0);
        assert!(!tr.has_undo);
        assert!(tr.buffer.iter().all(|&x| x == 0.0));
        assert!(tr.undo.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn new_recording_invalidates_previous_undo() {
        let mut l = recorded_looper();
        l.action(0, LooperAction::Overdub, 60.0);
        let _ = l.tick(0, 0.8, 0.8, 2);
        assert!(l.tracks[0].has_undo);
        l.action(0, LooperAction::ArmRecord, 60.0);
        l.start_armed(60.0);
        assert_eq!(l.tracks[0].state, LoopState::Recording);
        assert!(!l.tracks[0].has_undo);
        assert_eq!(l.tracks[0].undo_len, 0);
    }

    #[test]
    fn muted_overdub_and_stop_transitions() {
        let mut l = recorded_looper();
        l.action(0, LooperAction::Mute, 60.0);
        assert_eq!(l.tracks[0].state, LoopState::Muted);
        l.action(0, LooperAction::Overdub, 60.0);
        assert_eq!(l.tracks[0].state, LoopState::Overdubbing);
        l.action(0, LooperAction::Stop, 60.0);
        assert_eq!(l.tracks[0].state, LoopState::Muted);
        assert_eq!(l.tracks[0].muted_from, LoopState::Playing);
        assert_eq!(l.tracks[0].pos, 0);
        l.action(0, LooperAction::Play, 60.0);
        assert_eq!(l.tracks[0].state, LoopState::Playing);
    }

    #[test]
    fn out_of_range_track_is_ignored() {
        let mut l = Looper::new(100.0, 400);
        l.action(99, LooperAction::ArmRecord, 60.0);
        l.action(99, LooperAction::Clear, 60.0);
        assert_eq!(l.tracks[0].state, LoopState::Empty);
    }
}
