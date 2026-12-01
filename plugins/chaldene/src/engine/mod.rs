//! The audio engine: voices that move over the atlas and render the frames under them.

pub mod fx;
pub mod synth;

use std::f32::consts::TAU;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

use crossbeam_channel::{bounded, Receiver, Sender};
use parking_lot::Mutex;

use crate::analysis::embed::{Atlas, Ranges, ASPECT, NONE, NUM_LAYERS};
use crate::analysis::DEFAULT_ROOT;
use crate::params::{BlockParams, EngineCfg, Mode, PathDir, SlideTarget};
use fx::Fx;
use synth::{PhaseBank, Sel, Synth, Tone, MAX_SEL};

pub const MAX_VOICES: usize = 16;
/// A few voices beyond the limit, so that a stolen voice can fade out instead of being cut.
pub const POOL: usize = MAX_VOICES + 4;
pub const VIZ_PTS: usize = 8;
const MAX_SPREAD: usize = 20;
/// Channel number used for notes played with the mouse.
pub const MOUSE_CHANNEL: u8 = 255;

pub enum Command {
    /// A note from the editor, with the map position (0..1) it was played at.
    NoteOn { note: u8, vel: f32, pos: [f32; 2] },
    NoteOff { note: u8 },
    /// Play a layer's sample as it is, between two points given as fractions of its length.
    Preview { layer: usize, from: f32, to: f32 },
    PreviewStop,
    Panic,
}

#[derive(Clone, Copy, Default)]
pub struct VoiceViz {
    pub active: bool,
    pub x: f32,
    pub y: f32,
    pub level: f32,
    pub n: u8,
    pub pts: [u32; VIZ_PTS],
    pub w: [f32; VIZ_PTS],
}

#[derive(Clone, Copy, Default)]
pub struct Viz {
    pub voices: [VoiceViz; POOL],
    pub atlas_id: u64,
    pub base_id: u64,
    /// The layer being auditioned and where in it, in seconds.
    pub preview: Option<(usize, f32)>,
}

/// What the engine shares with the other threads.
pub struct EngineShared {
    atlas: Mutex<Arc<Atlas>>,
    atlas_ver: AtomicU64,
    /// Every atlas the audio thread may still hold, so it never frees one itself.
    keep: Mutex<Vec<Arc<Atlas>>>,
    cfg: Mutex<EngineCfg>,
    cfg_ver: AtomicU64,
    cmd_tx: Sender<Command>,
    cmd_rx: Receiver<Command>,
    pub viz: Mutex<Viz>,
    pub peak_l: AtomicU32,
    pub peak_r: AtomicU32,
}

impl EngineShared {
    pub fn new() -> Arc<Self> {
        let (cmd_tx, cmd_rx) = bounded(256);
        let atlas = Arc::new(Atlas::empty());
        Arc::new(Self {
            atlas: Mutex::new(atlas.clone()),
            atlas_ver: AtomicU64::new(1),
            keep: Mutex::new(vec![atlas]),
            cfg: Mutex::new(EngineCfg::default()),
            cfg_ver: AtomicU64::new(1),
            cmd_tx,
            cmd_rx,
            viz: Mutex::new(Viz::default()),
            peak_l: AtomicU32::new(0),
            peak_r: AtomicU32::new(0),
        })
    }

    pub fn set_atlas(&self, atlas: Arc<Atlas>) {
        let mut keep = self.keep.lock();
        keep.push(atlas.clone());
        *self.atlas.lock() = atlas;
        self.atlas_ver.fetch_add(1, Ordering::AcqRel);
        // Atlases nobody else refers to any more can go (this is never the audio thread).
        let current = keep.len() - 1;
        let mut i = 0;
        keep.retain(|a| {
            let live = i == current || Arc::strong_count(a) > 1;
            i += 1;
            live
        });
    }

    pub fn atlas(&self) -> Arc<Atlas> {
        self.atlas.lock().clone()
    }

    pub fn set_cfg(&self, cfg: EngineCfg) {
        let mut c = self.cfg.lock();
        if *c != cfg {
            *c = cfg;
            self.cfg_ver.fetch_add(1, Ordering::AcqRel);
        }
    }

    pub fn send(&self, cmd: Command) {
        let _ = self.cmd_tx.try_send(cmd);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Attack,
    Decay,
    Release,
    /// Stolen: fades out within a few milliseconds.
    Kill,
}

struct Voice {
    active: bool,
    note: u8,
    channel: u8,
    voice_id: Option<i32>,
    vel: f32,
    age: u64,
    stage: Stage,
    env: f32,
    /// The key is up but the sustain pedal is holding the note.
    pedal: bool,
    tuning: f32,
    pressure: f32,
    pressure_s: f32,
    slide: f32,
    pos: [f32; 2],
    /// Position before the wander offset.
    base: [f32; 2],
    anchor: [f32; 2],
    phase: f64,
    drift_layer: usize,
    drift_t: f64,
    wander: [f32; 2],
    wander_target: [f32; 2],
    wander_timer: f32,
    bank: PhaseBank,
    time: f64,
    ring_l: Vec<f32>,
    ring_r: Vec<f32>,
    rd: usize,
    hop_left: usize,
    /// Samples of silence before the voice starts, see `note_on`.
    delay: usize,
    fresh: bool,
    sel: [Sel; MAX_SEL],
    n_sel: usize,
    n_near: usize,
    rng: u32,
}

impl Voice {
    fn new(n: usize, seed: u32) -> Self {
        Self {
            active: false,
            note: 0,
            channel: 0,
            voice_id: None,
            vel: 0.0,
            age: 0,
            stage: Stage::Release,
            env: 0.0,
            pedal: false,
            tuning: 0.0,
            pressure: 1.0,
            pressure_s: 1.0,
            slide: 0.5,
            pos: [0.0; 2],
            base: [0.0; 2],
            anchor: [0.0; 2],
            phase: 0.0,
            drift_layer: 0,
            drift_t: 0.0,
            wander: [0.0; 2],
            wander_target: [0.0; 2],
            wander_timer: 0.0,
            bank: PhaseBank::new(),
            time: 0.0,
            ring_l: vec![0.0; n],
            ring_r: vec![0.0; n],
            rd: 0,
            hop_left: 0,
            delay: 0,
            fresh: false,
            sel: [Sel::default(); MAX_SEL],
            n_sel: 0,
            n_near: 0,
            rng: seed,
        }
    }

    #[inline]
    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng as f32 / u32::MAX as f32
    }
}

/// A sample being auditioned as recorded.
struct Preview {
    layer: usize,
    /// Position and end in the sample's own frames.
    pos: f64,
    end: f64,
    gain: f32,
    stopping: bool,
}

pub struct Engine {
    sr: f32,
    shared: Arc<EngineShared>,
    atlas: Arc<Atlas>,
    atlas_ver: u64,
    cfg: EngineCfg,
    cfg_ver: u64,
    voices: Vec<Voice>,
    synth: Synth,
    fx: Fx,
    cursor: [f32; 2],
    cursor_primed: bool,
    bend: f32,
    sustain: bool,
    preview: Option<Preview>,
    clock: u64,
    peak: [f32; 2],
}

/// A point along the path, `u` in 0..1.
pub fn path_point(nodes: &[[f32; 2]], u: f32, closed: bool, curve: f32) -> [f32; 2] {
    let n = nodes.len();
    if n == 0 {
        return [0.5, 0.5];
    }
    if n == 1 {
        return nodes[0];
    }
    let segs = if closed { n } else { n - 1 };
    let at = |i: isize| -> [f32; 2] {
        if closed {
            nodes[i.rem_euclid(n as isize) as usize]
        } else {
            nodes[i.clamp(0, n as isize - 1) as usize]
        }
    };
    let mut total = 0f32;
    let mut lens = [0f32; crate::params::MAX_NODES];
    for s in 0..segs {
        let (a, b) = (at(s as isize), at(s as isize + 1));
        // The map is wider than tall; measure in real proportions.
        lens[s] = (((b[0] - a[0]) * ASPECT).powi(2) + (b[1] - a[1]).powi(2)).sqrt().max(1e-5);
        total += lens[s];
    }
    let mut d = u.clamp(0.0, 1.0) * total;
    let mut s = 0;
    while s + 1 < segs && d > lens[s] {
        d -= lens[s];
        s += 1;
    }
    let t = (d / lens[s]).clamp(0.0, 1.0);
    let (p0, p1, p2, p3) = (at(s as isize - 1), at(s as isize), at(s as isize + 1), at(s as isize + 2));
    let mut out = [0f32; 2];
    for c in 0..2 {
        let lin = p1[c] + (p2[c] - p1[c]) * t;
        let cr = 0.5
            * (2.0 * p1[c]
                + (p2[c] - p0[c]) * t
                + (2.0 * p0[c] - 5.0 * p1[c] + 4.0 * p2[c] - p3[c]) * t * t
                + (3.0 * p1[c] - p0[c] - 3.0 * p2[c] + p3[c]) * t * t * t);
        out[c] = lin + (cr - lin) * curve;
    }
    out
}

impl Engine {
    pub fn new(shared: Arc<EngineShared>, sr: f32, p: &BlockParams) -> Self {
        let synth = Synth::new(sr);
        let n = synth.n;
        // Anything queued while no engine was running is stale by now.
        while shared.cmd_rx.try_recv().is_ok() {}
        Self {
            sr,
            atlas: shared.atlas(),
            atlas_ver: 0,
            cfg: EngineCfg::default(),
            cfg_ver: 0,
            shared,
            voices: (0..POOL).map(|i| Voice::new(n, 0x9E3779B9u32.wrapping_mul(i as u32 + 1) | 1)).collect(),
            synth,
            fx: Fx::new(sr, p),
            cursor: [p.cursor[0] * ASPECT, p.cursor[1]],
            cursor_primed: false,
            bend: 0.0,
            sustain: false,
            preview: None,
            clock: 0,
            peak: [0.0; 2],
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    pub fn panic(&mut self) {
        for v in self.voices.iter_mut() {
            v.active = false;
        }
        self.preview = None;
        self.fx.clear();
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active && v.stage != Stage::Kill).count()
    }

    /// Sustain pedal: while down, released keys keep sounding.
    pub fn set_sustain(&mut self, down: bool) {
        self.sustain = down;
        if !down {
            for v in self.voices.iter_mut().filter(|v| v.active && v.pedal) {
                v.pedal = false;
                if v.stage != Stage::Kill {
                    v.stage = Stage::Release;
                }
            }
        }
    }

    pub fn set_bend(&mut self, v: f32) {
        self.bend = v.clamp(-1.0, 1.0);
    }

    pub fn note_on(&mut self, note: u8, channel: u8, voice_id: Option<i32>, vel: f32, p: &BlockParams, pos: Option<[f32; 2]>) {
        if let Some(pos) = pos {
            self.cursor = [pos[0] * ASPECT, pos[1]];
            self.cursor_primed = true;
        }
        self.clock += 1;
        // At the limit, the oldest released voice (else the oldest of all) makes room. It fades
        // out quickly while the new note starts in a spare slot.
        let sounding = |v: &Voice| v.active && v.stage != Stage::Kill;
        let mut victim = None;
        if self.voices.iter().filter(|v| sounding(v)).count() >= MAX_VOICES {
            victim = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, v)| sounding(v) && v.stage == Stage::Release)
                .min_by_key(|(_, v)| v.age)
                .or_else(|| self.voices.iter().enumerate().filter(|(_, v)| sounding(v)).min_by_key(|(_, v)| v.age))
                .map(|(i, _)| i);
            if let Some(i) = victim {
                self.voices[i].stage = Stage::Kill;
            }
        }
        // Only when every spare slot is still fading is a voice cut short.
        let idx = self.voices.iter().position(|v| !v.active).or(victim).unwrap_or(0);
        let anchor = match pos {
            Some(pos) => [pos[0] * ASPECT, pos[1]],
            None => [p.cursor[0] * ASPECT, p.cursor[1]],
        };
        let v = &mut self.voices[idx];
        v.active = true;
        v.note = note;
        v.channel = channel;
        v.voice_id = voice_id;
        v.vel = vel.clamp(0.0, 1.0);
        v.age = self.clock;
        v.stage = Stage::Attack;
        v.env = 0.0;
        v.pedal = false;
        v.tuning = 0.0;
        v.pressure = 1.0;
        v.pressure_s = 1.0;
        v.slide = 0.5;
        v.anchor = anchor;
        v.pos = anchor;
        v.base = anchor;
        v.phase = 0.0;
        v.wander = [0.0; 2];
        v.wander_timer = 0.0;
        let seed = v.rng;
        v.bank.reset(seed);
        v.time = v.rand() as f64 * 4.0;
        v.ring_l.fill(0.0);
        v.ring_r.fill(0.0);
        v.rd = 0;
        v.hop_left = 0;
        // Voices render a frame every hop. Starting each a little later than the last keeps a
        // chord from doing all of its frames in the same instant, now and for as long as it
        // sounds. The strum this adds is at most a few milliseconds.
        v.delay = (idx % MAX_VOICES) * self.synth.hop / MAX_VOICES;
        v.fresh = true;
        v.n_sel = 0;
        v.n_near = 0;
        // Drift starts from the frame nearest to where the note was played.
        let ranges = usable(&self.atlas, &self.cfg, p);
        let mut near = [(0u32, 0f32); 1];
        if self.atlas.nearest(anchor[0], anchor[1], &ranges, &mut near) > 0 {
            let (l, f) = self.atlas.frame_of(near[0].0);
            v.drift_layer = l;
            v.drift_t = f as f64;
        }
    }

    fn matching<'a>(&'a mut self, note: u8, channel: u8, voice_id: Option<i32>) -> impl Iterator<Item = &'a mut Voice> {
        // A note the pedal is holding no longer belongs to its key: playing the key again
        // starts a new voice, and releasing it must not touch the held one.
        self.voices.iter_mut().filter(move |v| {
            v.active && !v.pedal && ((voice_id.is_some() && v.voice_id == voice_id) || (v.note == note && v.channel == channel))
        })
    }

    pub fn note_off(&mut self, note: u8, channel: u8, voice_id: Option<i32>) {
        let sustain = self.sustain && channel != MOUSE_CHANNEL;
        for v in self.matching(note, channel, voice_id) {
            if v.stage == Stage::Kill || v.pedal {
                continue;
            }
            if sustain {
                v.pedal = true;
            } else {
                v.stage = Stage::Release;
            }
        }
    }

    pub fn choke(&mut self, note: u8, channel: u8, voice_id: Option<i32>) {
        for v in self.matching(note, channel, voice_id) {
            v.active = false;
        }
    }

    pub fn poly_tuning(&mut self, note: u8, channel: u8, voice_id: Option<i32>, semis: f32) {
        for v in self.matching(note, channel, voice_id) {
            v.tuning = semis;
        }
    }

    pub fn poly_pressure(&mut self, note: u8, channel: u8, voice_id: Option<i32>, pressure: f32) {
        for v in self.matching(note, channel, voice_id) {
            v.pressure = pressure.clamp(0.0, 1.0);
        }
    }

    pub fn poly_slide(&mut self, note: u8, channel: u8, voice_id: Option<i32>, slide: f32) {
        for v in self.matching(note, channel, voice_id) {
            v.slide = slide.clamp(0.0, 1.0);
        }
    }

    fn sync(&mut self, p: &BlockParams) {
        let ver = self.shared.atlas_ver.load(Ordering::Acquire);
        if ver != self.atlas_ver {
            if let Some(a) = self.shared.atlas.try_lock() {
                // A new arrangement of the same samples moves the points but they stay the same
                // points, so voices carry on. Other samples: everything stops.
                if a.base_id != self.atlas.base_id {
                    for v in self.voices.iter_mut() {
                        v.active = false;
                    }
                    self.preview = None;
                }
                self.atlas = a.clone();
                self.atlas_ver = ver;
            }
        }
        let ver = self.shared.cfg_ver.load(Ordering::Acquire);
        if ver != self.cfg_ver {
            if let Some(c) = self.shared.cfg.try_lock() {
                self.cfg = *c;
                self.cfg_ver = ver;
            }
        }
        while let Ok(cmd) = self.shared.cmd_rx.try_recv() {
            match cmd {
                Command::NoteOn { note, vel, pos } => self.note_on(note, MOUSE_CHANNEL, None, vel, p, Some(pos)),
                Command::NoteOff { note } => self.note_off(note, MOUSE_CHANNEL, None),
                Command::Preview { layer, from, to } => {
                    if let Some(l) = self.atlas.layers.get(layer).and_then(|l| l.as_ref()) {
                        let n = l.audio_l.len() as f64;
                        let pos = (from.clamp(0.0, 1.0) as f64 * n).floor();
                        let end = (to.clamp(0.0, 1.0) as f64 * n).max(pos);
                        self.preview = Some(Preview { layer, pos, end, gain: 0.0, stopping: false });
                    }
                }
                Command::PreviewStop => {
                    if let Some(pv) = self.preview.as_mut() {
                        pv.stopping = true;
                    }
                }
                Command::Panic => self.panic(),
            }
        }
    }

    /// Renders `l.len()` samples (replacing what is in the buffers).
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], p: &BlockParams) {
        self.sync(p);
        let n = l.len();
        l.fill(0.0);
        r.fill(0.0);
        let sr = self.sr;
        if !self.cursor_primed {
            self.cursor = [p.cursor[0] * ASPECT, p.cursor[1]];
            self.cursor_primed = true;
        }
        let target = [p.cursor[0] * ASPECT, p.cursor[1]];

        let att = 1.0 / (p.attack * sr).max(1.0);
        let dec = 1.0 - (-4.0 / (p.decay * sr).max(1.0)).exp();
        let rel = (-6.9 / (p.release * sr).max(1.0)).exp();
        let kill = (-6.9 / (0.006 * sr)).exp();
        let press = 1.0 - (-1.0 / (0.01 * sr)).exp();
        let ring_mask = self.synth.n - 1;

        // The cursor glides by elapsed time, whatever size the pieces of audio arrive in.
        let k = 1.0 - (-(n as f32 / sr) / 0.035).exp();
        self.cursor[0] += (target[0] - self.cursor[0]) * k;
        self.cursor[1] += (target[1] - self.cursor[1]) * k;

        for vi in 0..self.voices.len() {
            if !self.voices[vi].active {
                continue;
            }
            let skip = self.voices[vi].delay.min(n);
            self.voices[vi].delay -= skip;
            for i in skip..n {
                if self.voices[vi].hop_left == 0 {
                    hop(&mut self.voices[vi], &mut self.synth, &self.atlas, &self.cfg, p, self.cursor, self.bend, sr);
                }
                let v = &mut self.voices[vi];
                v.hop_left -= 1;
                match v.stage {
                    Stage::Attack => {
                        v.env += att;
                        if v.env >= 1.0 {
                            v.env = 1.0;
                            v.stage = Stage::Decay;
                        }
                    }
                    Stage::Decay => v.env += (p.sustain - v.env) * dec,
                    Stage::Release => v.env *= rel,
                    Stage::Kill => v.env *= kill,
                }
                v.pressure_s += (v.pressure - v.pressure_s) * press;
                let g = v.env * v.pressure_s * (0.25 + 0.75 * v.vel * v.vel) * 0.7;
                l[i] += v.ring_l[v.rd] * g;
                r[i] += v.ring_r[v.rd] * g;
                v.ring_l[v.rd] = 0.0;
                v.ring_r[v.rd] = 0.0;
                v.rd = (v.rd + 1) & ring_mask;
                if matches!(v.stage, Stage::Release | Stage::Kill) && v.env < 1e-4 {
                    v.active = false;
                    break;
                }
            }
        }

        self.fx.set(p);
        self.fx.process(l, r);
        // Should a non-finite value ever appear, it must not live on in the feedback paths.
        if !l.iter().chain(r.iter()).all(|v| v.is_finite()) {
            l.fill(0.0);
            r.fill(0.0);
            self.panic();
        }

        // The audition goes straight to the output: it is for hearing the sample as it is.
        let mut done = false;
        if let Some(pv) = self.preview.as_mut() {
            match self.atlas.layers[pv.layer].as_ref() {
                Some(layer) => {
                    let step = (layer.sr / sr) as f64;
                    let ramp = 1.0 / (0.005 * sr);
                    let fade = (0.005 * layer.sr) as f64;
                    let last = layer.audio_l.len().saturating_sub(1);
                    for i in 0..n {
                        if pv.stopping || pv.pos >= pv.end - fade {
                            pv.gain -= ramp;
                            if pv.gain <= 0.0 {
                                done = true;
                                break;
                            }
                        } else {
                            pv.gain = (pv.gain + ramp).min(1.0);
                        }
                        let i0 = (pv.pos as usize).min(last);
                        let i1 = (i0 + 1).min(last);
                        let fr = (pv.pos - i0 as f64) as f32;
                        l[i] += (layer.audio_l[i0] + (layer.audio_l[i1] - layer.audio_l[i0]) * fr) * pv.gain * 0.7;
                        r[i] += (layer.audio_r[i0] + (layer.audio_r[i1] - layer.audio_r[i0]) * fr) * pv.gain * 0.7;
                        pv.pos += step;
                        if pv.pos >= pv.end {
                            done = true;
                            break;
                        }
                    }
                }
                None => done = true,
            }
        }
        if done {
            self.preview = None;
        }

        // Feedback for the editor; skipped whenever it is busy reading.
        if let Some(mut viz) = self.shared.viz.try_lock() {
            viz.atlas_id = self.atlas.id;
            viz.base_id = self.atlas.base_id;
            viz.preview = self.preview.as_ref().and_then(|pv| self.atlas.layers[pv.layer].as_ref().map(|l| (pv.layer, (pv.pos / l.sr as f64) as f32)));
            for (i, v) in self.voices.iter().enumerate() {
                let o = &mut viz.voices[i];
                o.active = v.active && v.stage != Stage::Kill;
                if o.active {
                    o.x = v.pos[0] / ASPECT;
                    o.y = v.pos[1];
                    o.level = v.env * v.pressure_s;
                    o.n = v.n_sel.min(VIZ_PTS) as u8;
                    for j in 0..o.n as usize {
                        o.pts[j] = v.sel[j].pt;
                        o.w[j] = v.sel[j].w;
                    }
                }
            }
        }
    }

    /// Call with the final output (after the gain stage) to feed the meter.
    pub fn meter(&mut self, l: &[f32], r: &[f32]) {
        let fall = (-(l.len() as f32) / (0.3 * self.sr)).exp();
        self.peak[0] = (self.peak[0] * fall).max(l.iter().fold(0f32, |m, v| m.max(v.abs())));
        self.peak[1] = (self.peak[1] * fall).max(r.iter().fold(0f32, |m, v| m.max(v.abs())));
        self.shared.peak_l.store(self.peak[0].to_bits(), Ordering::Relaxed);
        self.shared.peak_r.store(self.peak[1].to_bits(), Ordering::Relaxed);
    }
}

/// The points voices may use: per layer its chosen section, or nothing when it is muted, turned
/// all the way down or empty.
fn usable(atlas: &Atlas, cfg: &EngineCfg, p: &BlockParams) -> Ranges {
    let mut r = [(0u32, 0u32); NUM_LAYERS];
    for l in 0..NUM_LAYERS {
        if atlas.layers[l].is_some() && !cfg.mute[l] && p.level[l] > 0.001 {
            r[l] = atlas.section(l, cfg.region[l]);
        }
    }
    r
}

/// Moves a voice one hop along, picks the frames it should sound like and renders them.
#[allow(clippy::too_many_arguments)]
fn hop(v: &mut Voice, synth: &mut Synth, atlas: &Atlas, cfg: &EngineCfg, p: &BlockParams, cursor: [f32; 2], bend: f32, sr: f32) {
    let hop = synth.hop;
    v.hop_left = hop;
    let dt = if v.fresh { 0.0 } else { hop as f32 / sr };
    let ranges = usable(atlas, cfg, p);
    let enabled: [bool; NUM_LAYERS] = std::array::from_fn(|l| ranges[l].1 > ranges[l].0);

    // --- where is the voice ---
    let centre = if p.hold { v.anchor } else { cursor };
    let mut drift_frames: Option<(u32, u32, f32)> = None;
    let mut pos = match p.mode {
        Mode::Static => centre,
        Mode::Orbit => {
            v.phase += (p.orbit_rate * dt) as f64;
            let a = TAU * ((v.phase + p.start as f64).fract() as f32);
            let rad = p.orbit_radius * 0.5;
            let minor = rad * (1.0 - p.orbit_shape.abs() * 0.85);
            // The ellipse leans with the shape control and slowly precesses.
            let lean = p.orbit_shape * 0.7 + TAU * ((v.phase * 0.031).fract() as f32);
            let (ex, ey) = (rad * a.cos(), minor * a.sin());
            [centre[0] + ex * lean.cos() - ey * lean.sin(), centre[1] + ex * lean.sin() + ey * lean.cos()]
        }
        Mode::Path => {
            let rate = if p.path_sync { p.tempo.max(20.0) / 60.0 / p.path_beats } else { p.path_speed };
            v.phase += (rate * dt) as f64;
            let ph = (v.phase + p.start as f64).fract() as f32;
            let u = match p.path_dir {
                PathDir::Forward | PathDir::Loop => ph,
                PathDir::Bounce => 1.0 - (2.0 * ph - 1.0).abs(),
            };
            let pt = path_point(&cfg.nodes[..cfg.n_nodes], u, p.path_dir == PathDir::Loop, p.path_curve);
            [pt[0] * ASPECT, pt[1]]
        }
        Mode::Drift => {
            let mut li = v.drift_layer;
            if !enabled[li] {
                // The layer went away under the voice: carry on from the nearest frame.
                let mut near = [(0u32, 0f32); 1];
                if atlas.nearest(v.base[0], v.base[1], &ranges, &mut near) > 0 {
                    let (l, f) = atlas.frame_of(near[0].0);
                    li = l;
                    v.drift_layer = l;
                    v.drift_t = f as f64;
                }
            }
            match atlas.layers[li].as_ref() {
                Some(layer) if enabled[li] => {
                    let force = p.drift_force.clamp(0.0, 1.0);
                    // With less force the voice lets go of the timeline now and then and picks
                    // it up again at a moment that sounds like the current one.
                    let jump = 4.0 * force * (1.0 - force) * p.drift_rate.abs().min(1.0) * 3.0 * dt;
                    if !v.fresh && v.rand() < jump {
                        // Somewhere close on the chart but not just the next moment in time.
                        let mut near = [(0u32, 0f32); 10];
                        let found = atlas.nearest(v.base[0], v.base[1], &ranges, &mut near);
                        let first = (v.rand() * found as f32) as usize;
                        for k in 0..found {
                            let (l, f) = atlas.frame_of(near[(first + k) % found].0);
                            if l != li || (f as f64 - v.drift_t).abs() > 4.0 {
                                li = l;
                                v.drift_layer = l;
                                v.drift_t = f as f64;
                                break;
                            }
                        }
                    }
                    let layer = atlas.layers[li].as_ref().unwrap_or(layer);
                    // The timeline is the layer's chosen section, end joined to start.
                    let lo = ranges[li].0 as usize - atlas.start[li];
                    let hi = (ranges[li].1 as usize - atlas.start[li]).min(layer.n_frames).max(lo + 1);
                    let fps = (layer.sr / layer.hop as f32) as f64;
                    let along = v.drift_t + (p.drift_rate * force * dt) as f64 * fps - lo as f64;
                    v.drift_t = lo as f64 + along.rem_euclid((hi - lo) as f64);
                    let f0 = (v.drift_t.floor() as usize).clamp(lo, hi - 1);
                    let f1 = if f0 + 1 >= hi { lo } else { f0 + 1 };
                    let fr = (v.drift_t - f0 as f64) as f32;
                    let (a, b) = (atlas.point(li, f0), atlas.point(li, f1));
                    drift_frames = Some((a, b, fr));
                    let (ax, ay, bx, by) = (atlas.x[a as usize], atlas.y[a as usize], atlas.x[b as usize], atlas.y[b as usize]);
                    let tgt = [ax + (bx - ax) * fr, ay + (by - ay) * fr];
                    if v.fresh || force > 0.97 {
                        tgt
                    } else {
                        let k = 1.0 - (-dt / (0.05 + 0.25 * (1.0 - force))).exp();
                        [v.base[0] + (tgt[0] - v.base[0]) * k, v.base[1] + (tgt[1] - v.base[1]) * k]
                    }
                }
                _ => v.base,
            }
        }
    };
    v.base = pos;
    if p.wander > 0.0 {
        v.wander_timer -= dt;
        if v.wander_timer <= 0.0 {
            let a = v.rand() * TAU;
            let rad = v.rand().sqrt();
            v.wander_target = [rad * a.cos(), rad * a.sin()];
            v.wander_timer = 0.12 + 0.5 * v.rand();
        }
        let k = 1.0 - (-dt / 0.22).exp();
        v.wander[0] += (v.wander_target[0] - v.wander[0]) * k;
        v.wander[1] += (v.wander_target[1] - v.wander[1]) * k;
        pos[0] += v.wander[0] * p.wander * 0.12;
        pos[1] += v.wander[1] * p.wander * 0.12;
    }
    pos[0] = pos[0].clamp(0.0, ASPECT);
    pos[1] = pos[1].clamp(0.0, 1.0);
    v.pos = pos;

    // --- which frames does it sound like ---
    let spread = (p.spread.round() as usize).min(MAX_SPREAD);
    let mut near = [(0u32, 0f32); MAX_SPREAD + 4];
    let mut n_sel = 0;
    let want = if drift_frames.is_some() { spread } else { spread + 1 };
    if let Some((a, b, fr)) = drift_frames {
        v.sel[0] = Sel { pt: a, w: 1.0 - fr };
        v.sel[1] = Sel { pt: b, w: fr };
        n_sel = 2;
    }
    // One more than needed: the distance to it is where the blend kernel reaches zero, so
    // frames fade in and out instead of popping as the voice moves.
    // A drifting voice already has its two timeline frames; they are not neighbours as well.
    let extra = if drift_frames.is_some() && want > 0 { 2 } else { 0 };
    let mut found = if want + extra > 0 || drift_frames.is_none() { atlas.nearest(pos[0], pos[1], &ranges, &mut near[..want + 1 + extra]) } else { 0 };
    if let Some((a, b, _)) = drift_frames {
        let mut kept = 0;
        for i in 0..found {
            if near[i].0 != a && near[i].0 != b {
                near[kept] = near[i];
                kept += 1;
            }
        }
        found = kept.min(want + 1);
    }
    let used = found.min(want);
    if used > 0 {
        let h2 = if found > want { near[want].1 } else { near[found - 1].1 * 1.6 } + 1e-9;
        for item in near.iter().take(used) {
            let w = if want == 1 && drift_frames.is_none() { 1.0 } else { (1.0 - item.1 / h2).max(0.0).powi(2) };
            let w = if drift_frames.is_some() { w * 0.7 } else { w };
            v.sel[n_sel] = Sel { pt: item.0, w };
            n_sel += 1;
        }
    }
    v.n_near = n_sel;
    if p.fuse > 0.001 {
        for i in 0..v.n_near {
            let s = v.sel[i];
            for l in 0..NUM_LAYERS {
                let t = atlas.twin[s.pt as usize][l];
                if t != NONE && t >= ranges[l].0 && t < ranges[l].1 && n_sel < MAX_SEL {
                    v.sel[n_sel] = Sel { pt: t, w: s.w * p.fuse };
                    n_sel += 1;
                }
            }
        }
    }
    // The two frames a drifting voice is between are one sound, not two.
    let pair = if drift_frames.is_some() { 2 } else { 0 };
    let start = if pair > 0 { (1f32, 1f32) } else { (0.0, 0.0) };
    let (sum, sum2) = v.sel[pair..n_sel].iter().fold(start, |a, s| (a.0 + s.w, a.1 + s.w * s.w));
    if sum > 1e-9 {
        // Neighbours on the map sound alike, so their partials mostly line up and add like
        // amplitudes; lean that way, with a little allowance for the ones that do not.
        let norm = 1.0 / (sum.powf(0.75) * sum2.powf(0.125));
        for s in v.sel[..n_sel].iter_mut() {
            s.w *= norm;
        }
    }
    if p.even > 0.001 {
        // Lift quiet slices towards the loudest one, so that soft corners of the chart can be
        // played too. `loud` runs from 0 (58 dB down) to 1.
        for s in v.sel[..n_sel].iter_mut() {
            let (l, f) = atlas.frame_of(s.pt);
            if let Some(layer) = atlas.layers[l].as_ref() {
                let down_db = (1.0 - layer.loud[f]) * 58.0;
                s.w *= 10f32.powf(p.even * 0.85 * down_db / 20.0);
            }
        }
    }
    v.n_sel = n_sel;

    // --- and what does that sound like right now ---
    let slide = (v.slide - 0.5) * 2.0 * p.slide_amount;
    let mut tone = Tone {
        ratio: 2f32.powf((v.note as f32 - DEFAULT_ROOT + p.transpose + bend * p.bend_range + v.tuning) / 12.0),
        time: v.time as f32,
        stretch: p.stretch,
        tilt: p.tilt,
        bloom: p.bloom,
        texture: p.texture,
        flutter: p.flutter,
        width: p.width,
        lofi: p.lofi,
        layer_gain: [0.0; NUM_LAYERS],
        layer_root: cfg.root,
    };
    match p.slide_target {
        SlideTarget::Off => {}
        SlideTarget::Tilt => tone.tilt = (tone.tilt + slide).clamp(-1.0, 1.0),
        SlideTarget::Texture => tone.texture = (tone.texture + slide * 0.5).clamp(0.0, 1.0),
        SlideTarget::Stretch => tone.stretch = (tone.stretch + slide).clamp(-1.0, 1.0),
        SlideTarget::Bloom => tone.bloom = (tone.bloom + slide).clamp(-1.0, 1.0),
    }
    for l in 0..NUM_LAYERS {
        if enabled[l] {
            tone.layer_gain[l] = (p.level[l] / 0.8).powi(2);
        }
    }
    let step = hop as f64 / sr as f64;
    let mask = synth.n - 1;
    // A new voice also gets the tail of the frame that would have come before, so it starts
    // close to full strength instead of fading in with the window.
    let first = if v.fresh { 1 } else { 0 };
    for back in (0..=first).rev() {
        let mut t = tone;
        t.time -= (back as f64 * step) as f32;
        synth.render(atlas, &v.sel[..n_sel], &t, &mut v.bank);
        let frame = synth.frame();
        let skip = back * hop;
        for i in skip..synth.n {
            let j = (v.rd + i - skip) & mask;
            v.ring_l[j] += frame[i].re;
            v.ring_r[j] += frame[i].im;
        }
    }
    v.fresh = false;
    v.time += step;
}
