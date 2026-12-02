//! The engine. As a path, each channel is one dispersive line with an optional echo around it:
//! what comes out goes back in after a plain delay, so every repeat is spread once more. As a
//! resonator, each note is a short dispersive line closed into a loop, which rings at the note
//! and at partials set by the curve.
//!
//! The lines are convolutions with kernels designed on another thread (see `design`); this
//! thread only asks for them, and fades over to each new one when it arrives.

pub mod conv;
pub mod curve;
pub mod design;

use std::sync::Arc;

use conv::{Convolver, Kernel};
use curve::{dc_coeff, lowpass_coeff, note_hz, Curve, Kind, KernelSpec, LOOP_DC_HZ, MAX_SECONDS, PATH_DC_HZ};
use design::{Designer, Reply, Request, Worker};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Path,
    Resonator,
}

/// Notes a resonator can ring at once.
pub const VOICES: usize = 6;
/// The lowest note a resonator is built for.
pub const LOWEST_NOTE: u8 = 24;
/// The longest echo, in seconds.
pub const MAX_ECHO: f32 = 2.0;
const CHUNK: usize = 64;
/// Samples by which a path is late, and the dry signal with it. A line in which some
/// frequencies are not delayed at all while their neighbours are cannot be built: part of its
/// response would have to come before the sound went in. With this much of a head start what
/// is cut off is below a thousandth of the energy. A plugin reports it to the host as its
/// latency.
pub const LATENCY: usize = 32;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    pub mode: Mode,
    pub curve: Curve,
    /// Path: seconds from the first arrival to the last (or per step, see [`Kind::Path`]).
    pub distance: f32,
    /// Path: the frequency that `distance` is measured at, if not the last to arrive.
    pub anchor: Option<f32>,
    /// Path: seconds of plain delay before the output goes round again.
    pub echo: f32,
    /// -1 to 1. Path: the gain of the echo. Resonator: how long the notes ring, and with which
    /// sign the loop is closed.
    pub feedback: f32,
    /// The corner of the lowpass in the feedback, in Hz.
    pub damping: f32,
    /// -1 to 1: above 0 the left ear is nearer (less dispersed), below 0 the right.
    pub stereo: f32,
    /// Resonator: how far the curve pulls the partials apart, 0 to 1.
    pub stiffness: f32,
    /// Resonator: the notes to ring at.
    pub notes: [u8; VOICES],
    pub count: usize,
    /// Resonator: whether the input reaches the loops.
    pub gate: bool,
    /// Holds the wet signal under full scale when feedback builds it up.
    pub limiter: bool,
    pub mix: f32,
    pub gain: f32,
    pub bypass: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { mode: Mode::Path, curve: Curve::default(), distance: 0.5, anchor: None, echo: 0.5, feedback: 0.0, damping: 12000.0, stereo: 0.0, stiffness: 0.3, notes: [45, 0, 0, 0, 0, 0], count: 1, gate: true, limiter: true, mix: 1.0, gain: 1.0, bypass: false }
    }
}

impl Settings {
    /// How much of the distance each ear gets.
    pub fn nearness(&self) -> [f32; 2] {
        let s = self.stereo.clamp(-1.0, 1.0);
        [1.0 - s.max(0.0), 1.0 + s.min(0.0)]
    }

    pub fn path_spec(&self, channel: usize, sr: f32) -> KernelSpec {
        KernelSpec { curve: self.curve, kind: Kind::Path { unit: self.distance * self.nearness()[channel], anchor: self.anchor }, sr }
    }

    pub fn loop_spec(&self, note: u8, channel: usize, sr: f32) -> KernelSpec {
        let f0 = note_hz(note.max(LOWEST_NOTE) as f64) as f32;
        KernelSpec { curve: self.curve, kind: Kind::Loop { f0, amount: 0.97 * self.stiffness.clamp(0.0, 1.0) * self.nearness()[channel], half: self.feedback < 0.0, damping: self.damping }, sr }
    }

    /// Resonator: seconds for a note to fall by 60 dB.
    pub fn decay(&self) -> f32 {
        0.03 * 1000f32.powf(self.feedback.abs().min(1.0))
    }
}

/// Leaves ordinary levels alone and keeps runaway ones within bounds.
#[inline]
fn soft(x: f32) -> f32 {
    let a = x.abs();
    if a <= 1.0 {
        x
    } else {
        x.signum() * (1.0 + (a - 1.0).tanh())
    }
}

#[derive(Clone, Copy, Default)]
struct DcBlock {
    x: f32,
    y: f32,
}

impl DcBlock {
    #[inline]
    fn run(&mut self, x: f32, r: f32) -> f32 {
        self.y = x - self.x + r * self.y;
        self.x = x;
        // Scaled so that it passes nothing louder than it came in, not even at the very top,
        // where it would otherwise gain a hair: it sits in loops that can afford no gain.
        self.y * (0.5 + 0.5 * r)
    }
}

struct Delay {
    buffer: Vec<f32>,
    write: usize,
}

impl Delay {
    fn new(len: usize) -> Self {
        Self { buffer: vec![0.0; len.next_power_of_two()], write: 0 }
    }

    /// What was written `samples` (at least 1) ago.
    #[inline]
    fn read(&self, samples: f32) -> f32 {
        let mask = self.buffer.len() - 1;
        let whole = samples as usize;
        let frac = samples - whole as f32;
        let a = self.buffer[self.write.wrapping_sub(whole) & mask];
        let b = self.buffer[self.write.wrapping_sub(whole + 1) & mask];
        a + (b - a) * frac
    }

    #[inline]
    fn write(&mut self, v: f32) {
        self.buffer[self.write] = v;
        self.write = (self.write + 1) & (self.buffer.len() - 1);
    }
}

#[derive(Default)]
struct Slot {
    /// The spec of the kernel installed.
    have: Option<KernelSpec>,
    /// The spec being designed.
    flying: Option<KernelSpec>,
}

struct Voice {
    conv: [Convolver; 2],
    lowpass: [f32; 2],
    dc: [DcBlock; 2],
    note: Option<u8>,
    /// The note is one of those asked for; otherwise it is ringing out.
    held: bool,
    ready: [bool; 2],
    gate: f32,
    level: f32,
    quiet: usize,
}

pub struct Engine {
    sr: f32,
    worker: Worker,
    /// Wait for every kernel before going on: for rendering offline, where the result must not
    /// depend on how fast the design thread is.
    pub offline: bool,
    mode: Mode,
    path: [Convolver; 2],
    path_cap: usize,
    echo: [Delay; 2],
    echo_len: f32,
    /// The input, kept for as long as the path is late.
    dry: [Delay; 2],
    lowpass: [f32; 2],
    dc: [DcBlock; 2],
    voices: Vec<Voice>,
    voice_cap: usize,
    slots: Vec<Slot>,
    serial: u64,
    held: [Option<Arc<Kernel>>; 16],
    feedback: f32,
    mix: f32,
    gain: f32,
    wet_fade: f32,
    /// The gain the limiter is holding the wet signal at.
    limit: f32,
    primed: bool,
}

impl Engine {
    pub fn new(sr: f32) -> Self {
        let designer = Designer::new();
        let ffts = designer.ffts();
        let path_cap = ((MAX_SECONDS * sr) as usize + 4096).next_multiple_of(4096);
        let voice_cap = (sr as f64 / note_hz(LOWEST_NOTE as f64) * 1.7) as usize + 512;
        let voices = (0..VOICES)
            .map(|_| Voice { conv: [Convolver::new(ffts, voice_cap), Convolver::new(ffts, voice_cap)], lowpass: [0.0; 2], dc: [DcBlock::default(); 2], note: None, held: false, ready: [false; 2], gate: 0.0, level: 0.0, quiet: 0 })
            .collect();
        let echo_len = (MAX_ECHO * sr) as usize + 16;
        Self {
            sr,
            worker: Worker::new(),
            offline: false,
            mode: Mode::Path,
            path: [Convolver::new(ffts, path_cap), Convolver::new(ffts, path_cap)],
            path_cap,
            echo: [Delay::new(echo_len), Delay::new(echo_len)],
            echo_len: 0.0,
            dry: [Delay::new(LATENCY + 1), Delay::new(LATENCY + 1)],
            lowpass: [0.0; 2],
            dc: [DcBlock::default(); 2],
            voices,
            voice_cap,
            slots: (0..2 + 2 * VOICES).map(|_| Slot::default()).collect(),
            serial: 0,
            held: Default::default(),
            feedback: 0.0,
            mix: 0.0,
            gain: 1.0,
            wet_fade: 1.0,
            limit: 1.0,
            primed: false,
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    /// Silences everything that is still sounding.
    pub fn reset(&mut self) {
        for c in 0..2 {
            self.path[c].reset();
            self.echo[c].buffer.fill(0.0);
            self.dry[c].buffer.fill(0.0);
            self.lowpass[c] = 0.0;
            self.dc[c] = DcBlock::default();
        }
        for voice in &mut self.voices {
            for c in 0..2 {
                voice.conv[c].reset();
                voice.lowpass[c] = 0.0;
                voice.dc[c] = DcBlock::default();
            }
            voice.level = 0.0;
        }
        self.limit = 1.0;
    }

    /// The gain the limiter is holding the wet signal at: 1 when it has nothing to do.
    pub fn limiting(&self) -> f32 {
        self.limit
    }

    /// Gets the kernels for these settings ready before any audio runs. Blocks; for when the
    /// plugin starts up.
    pub fn prime(&mut self, s: &Settings) {
        let offline = std::mem::replace(&mut self.offline, true);
        self.enter(s);
        self.update(s);
        self.offline = offline;
    }

    /// Hands a kernel that is no longer used to the design thread to be dropped.
    fn bin(&mut self, kernel: Arc<Kernel>) {
        if let Some(back) = self.worker.discard(kernel) {
            // The bin is full: keep it until there is room. Should even that run out, the
            // oldest is dropped here after all.
            let free = self.held.iter().position(Option::is_none).unwrap_or(0);
            self.held[free] = Some(back);
        }
    }

    fn convolver(&mut self, slot: usize) -> &mut Convolver {
        if slot < 2 {
            &mut self.path[slot]
        } else {
            &mut self.voices[(slot - 2) / 2].conv[slot % 2]
        }
    }

    fn apply(&mut self, reply: Reply, s: &Settings) {
        for slot in [Some(reply.slot), reply.also].into_iter().flatten() {
            let Some(spec) = self.slots[slot].flying.take() else { continue };
            let kernel = reply.kernel.clone();
            if slot < 2 {
                self.slots[slot].have = Some(spec);
                if let Some(old) = self.path[slot].set(kernel) {
                    self.bin(old);
                }
                continue;
            }
            let (v, c) = ((slot - 2) / 2, slot % 2);
            // A kernel for a note the voice has since left is of no use.
            let wanted = self.voices[v].note.map(|note| s.loop_spec(note, c, self.sr));
            let same_note = matches!((wanted.map(|w| w.kind), spec.kind), (Some(Kind::Loop { f0: a, .. }), Kind::Loop { f0: b, .. }) if a == b);
            if !same_note {
                self.bin(kernel);
                continue;
            }
            self.slots[slot].have = Some(spec);
            if self.voices[v].ready[c] {
                if let Some(old) = self.voices[v].conv[c].set(kernel) {
                    self.bin(old);
                }
            } else {
                let voice = &mut self.voices[v];
                voice.ready[c] = true;
                voice.lowpass[c] = 0.0;
                voice.dc[c] = DcBlock::default();
                for old in voice.conv[c].replace(kernel).into_iter().flatten() {
                    self.bin(old);
                }
            }
        }
        self.bin(reply.kernel);
    }

    /// Asks for the kernels of a pair of slots (the two channels of a line) where they are not
    /// what is wanted.
    fn request(&mut self, a: usize, wanted: [KernelSpec; 2], cap: usize) {
        let b = a + 1;
        if self.slots[a].flying.is_some() || self.slots[b].flying.is_some() {
            return;
        }
        let stale = [self.slots[a].have != Some(wanted[0]), self.slots[b].have != Some(wanted[1])];
        if stale[0] && stale[1] && wanted[0] == wanted[1] {
            self.serial += 1;
            if self.worker.ask(Request { slot: a, also: Some(b), serial: self.serial, spec: wanted[0], cap }) {
                self.slots[a].flying = Some(wanted[0]);
                self.slots[b].flying = Some(wanted[1]);
            }
            return;
        }
        for c in 0..2 {
            if stale[c] {
                self.serial += 1;
                if self.worker.ask(Request { slot: a + c, also: None, serial: self.serial, spec: wanted[c], cap }) {
                    self.slots[a + c].flying = Some(wanted[c]);
                }
            }
        }
    }

    /// Gives every note asked for a voice, and lets the others ring out.
    fn allocate(&mut self, s: &Settings) {
        let notes = &s.notes[..s.count.min(VOICES)];
        for voice in &mut self.voices {
            voice.held = voice.note.map(|n| notes.contains(&n)).unwrap_or(false);
        }
        for &note in notes {
            if self.voices.iter().any(|v| v.note == Some(note)) {
                continue;
            }
            // A free voice, or else the quietest of those ringing out.
            let pick = self.voices.iter().position(|v| v.note.is_none()).or_else(|| self.voices.iter().enumerate().filter(|(_, v)| !v.held).min_by(|a, b| a.1.level.total_cmp(&b.1.level)).map(|(i, _)| i));
            let Some(i) = pick else { continue };
            let voice = &mut self.voices[i];
            voice.note = Some(note);
            voice.held = true;
            voice.ready = [false; 2];
            voice.gate = 0.0;
            voice.level = 0.0;
            voice.quiet = 0;
            self.slots[2 + 2 * i].have = None;
            self.slots[3 + 2 * i].have = None;
        }
    }

    /// Clears what the mode being entered left behind the last time it ran.
    fn enter(&mut self, s: &Settings) {
        if self.primed && s.mode == self.mode {
            return;
        }
        self.reset();
        for (i, voice) in self.voices.iter_mut().enumerate() {
            voice.note = None;
            voice.ready = [false; 2];
            self.slots[2 + 2 * i].have = None;
            self.slots[3 + 2 * i].have = None;
        }
        self.wet_fade = if self.primed { 0.0 } else { 1.0 };
        if !self.primed {
            self.mix = if s.bypass { 0.0 } else { s.mix };
            self.gain = if s.bypass { 1.0 } else { s.gain };
            self.feedback = s.feedback;
            self.echo_len = (s.echo * self.sr - LATENCY as f32).max(1.0);
        }
        self.mode = s.mode;
        self.primed = true;
    }

    fn update(&mut self, s: &Settings) {
        while let Some(reply) = self.worker.poll() {
            self.apply(reply, s);
        }
        for i in 0..self.held.len() {
            if let Some(kernel) = self.held[i].take() {
                self.bin(kernel);
            }
        }
        for slot in 0..self.slots.len() {
            if let Some(old) = self.convolver(slot).take_retired() {
                self.bin(old);
            }
        }
        match s.mode {
            Mode::Path => self.request(0, [s.path_spec(0, self.sr), s.path_spec(1, self.sr)], self.path_cap),
            Mode::Resonator => {
                self.allocate(s);
                for i in 0..VOICES {
                    if let Some(note) = self.voices[i].note {
                        self.request(2 + 2 * i, [s.loop_spec(note, 0, self.sr), s.loop_spec(note, 1, self.sr)], self.voice_cap);
                    }
                }
            }
        }
        if self.offline {
            while self.slots.iter().any(|slot| slot.flying.is_some()) {
                match self.worker.wait() {
                    Some(reply) => self.apply(reply, s),
                    None => break,
                }
            }
        }
    }

    /// Processes a stretch of audio in place. `tap` is shown the wet signal, chunk by chunk.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], s: &Settings, mut tap: impl FnMut(&[f32], &[f32])) {
        self.enter(s);
        let n = left.len().min(right.len());
        let mut at = 0;
        while at < n {
            let end = (at + CHUNK).min(n);
            self.update(s);
            let (l, r) = (&mut left[at..end], &mut right[at..end]);
            let len = end - at;
            let mut wet = [[0.0f32; CHUNK]; 2];
            if s.mode == Mode::Path {
                self.run_path(l, r, s, &mut wet);
            }
            // From here on the input is as late as the path.
            for i in 0..len {
                for (c, x) in [&mut l[i], &mut r[i]].into_iter().enumerate() {
                    self.dry[c].write(*x);
                    *x = self.dry[c].read((LATENCY + 1) as f32);
                }
            }
            if s.mode == Mode::Resonator {
                self.run_resonator(l, r, s, &mut wet);
            }
            // The limiter: only where feedback can build the signal up, and only as a safety
            // net. It comes down at once and lets go slowly.
            if s.limiter && (s.mode == Mode::Resonator || s.feedback.abs() > 0.001) {
                let release = 1.0 - (-1.0 / (0.2 * self.sr)).exp();
                for i in 0..len {
                    let peak = wet[0][i].abs().max(wet[1][i].abs());
                    self.limit += (1.0 - self.limit) * release;
                    if peak * self.limit > 1.0 {
                        self.limit = 1.0 / peak;
                    }
                    wet[0][i] *= self.limit;
                    wet[1][i] *= self.limit;
                }
            } else {
                self.limit = 1.0;
            }
            tap(&wet[0][..len], &wet[1][..len]);
            let (mix, gain) = if s.bypass { (0.0, 1.0) } else { (s.mix.clamp(0.0, 1.0), s.gain) };
            // About five milliseconds to follow the controls, and to fade in after a change of mode.
            let k = 1.0 - (-1.0 / (0.005 * self.sr)).exp();
            for i in 0..len {
                self.mix += (mix - self.mix) * k;
                self.gain += (gain - self.gain) * k;
                self.wet_fade += (1.0 - self.wet_fade) * k;
                let m = self.mix;
                l[i] = (l[i] * (1.0 - m) + wet[0][i] * m * self.wet_fade) * self.gain;
                r[i] = (r[i] * (1.0 - m) + wet[1][i] * m * self.wet_fade) * self.gain;
            }
            at = end;
        }
    }

    fn run_path(&mut self, l: &[f32], r: &[f32], s: &Settings, wet: &mut [[f32; CHUNK]; 2]) {
        let sr = self.sr;
        let a = lowpass_coeff(s.damping, sr);
        let pole = dc_coeff(PATH_DC_HZ, sr);
        let k = 1.0 - (-1.0 / (0.005 * sr)).exp();
        // The echo time glides like a tape being slowed, so changing it does not click.
        let glide = 1.0 - (-1.0 / (0.08 * sr)).exp();
        // The line itself is a little late already.
        let echo = (s.echo.clamp(0.0, MAX_ECHO) * sr - LATENCY as f32).max(1.0);
        let feedback = s.feedback.clamp(-0.98, 0.98);
        let input = [l, r];
        for i in 0..l.len() {
            self.feedback += (feedback - self.feedback) * k;
            self.echo_len += (echo - self.echo_len) * glide;
            for c in 0..2 {
                let back = self.echo[c].read(self.echo_len);
                self.lowpass[c] += a * (back - self.lowpass[c]);
                // Divided by what the line itself adds, so that a pass never gains.
                let back = self.dc[c].run(self.lowpass[c], pole) * self.feedback / self.path[c].peak();
                let u = input[c][i] + soft(back);
                let tail = self.path[c].tail();
                let y = self.path[c].push(u, tail);
                self.echo[c].write(y);
                wet[c][i] = y;
            }
        }
    }

    fn run_resonator(&mut self, l: &[f32], r: &[f32], s: &Settings, wet: &mut [[f32; CHUNK]; 2]) {
        let sr = self.sr;
        let a = lowpass_coeff(s.damping, sr);
        let pole = dc_coeff(LOOP_DC_HZ, sr);
        let k = 1.0 - (-1.0 / (0.004 * sr)).exp();
        let input = [l, r];
        let sign = if s.feedback < 0.0 { -1.0 } else { 1.0 };
        for voice in &mut self.voices {
            let Some(note) = voice.note else { continue };
            if voice.ready != [true; 2] {
                continue;
            }
            // Once round the loop takes a period, or half of one against inverted feedback.
            let round = 1.0 / note_hz(note.max(LOWEST_NOTE) as f64) as f32 * if sign < 0.0 { 0.5 } else { 1.0 };
            let decay = if voice.held { s.decay() } else { s.decay().min(0.35) };
            let g = 10f32.powf(-3.0 * round / decay);
            // So that a long decay rings longer, not louder.
            let drive = (1.0 - g * g).sqrt();
            let g = g * sign;
            let gate = if voice.held && s.gate { 1.0 } else { 0.0 };
            let peaks = [voice.conv[0].peak(), voice.conv[1].peak()];
            let mut peak = 0.0f32;
            for i in 0..l.len() {
                voice.gate += (gate - voice.gate) * k;
                for c in 0..2 {
                    let y = voice.conv[c].tail();
                    voice.lowpass[c] += a * (y - voice.lowpass[c]);
                    let back = voice.dc[c].run(voice.lowpass[c], pole) * g / peaks[c];
                    let u = input[c][i] * voice.gate * drive + soft(back);
                    voice.conv[c].push(u, y);
                    wet[c][i] += y;
                    peak = peak.max(y.abs());
                }
            }
            voice.level = peak;
            voice.quiet = if peak < 1e-5 { voice.quiet + l.len() } else { 0 };
            // A voice that has rung out is free again.
            if !voice.held && voice.quiet as f32 > 0.25 * sr {
                voice.note = None;
                voice.ready = [false; 2];
            }
        }
    }
}
