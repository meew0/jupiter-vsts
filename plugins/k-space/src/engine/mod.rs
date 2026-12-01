//! The synthesis engine. It has no dependencies, doesn't allocate after construction, and
//! knows nothing about plugins: notes and plain parameters go in, stereo audio comes out.

pub mod body;
pub mod coldhead;
pub mod room;
pub mod seq;

use body::{Body, BodyParams};
use coldhead::{ColdCtl, ColdHead};
use room::Room;
use seq::{Ctx, Emit, EventList, Kind, Seq, SeqState, N_LAYERS};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

pub const N_VOICES: usize = 8;

/// Where a new note starts in the scan.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Resume {
    /// At the scan position, every time.
    Off,
    /// Where the last note left the scan. Starting the host transport goes back to the scan
    /// position, so that a song sounds the same every time it is played from the same place.
    #[default]
    Notes,
    /// Where the song is: the scan runs with the song time, whether notes play or not. Without
    /// a running transport this is the same as `Notes`.
    Song,
}

/// Plain parameter values, read once per processing block.
#[derive(Clone, Debug)]
pub struct Params {
    pub seq: Seq,
    /// 0 axial, 1 sagittal, 2 coronal.
    pub plane: usize,
    pub tilt: f32,
    pub rotate: f32,

    /// Tesla.
    pub field: f32,
    pub bore: usize,
    pub size: f32,
    pub damping: f32,
    pub rattle: f32,
    /// Gradient amplitude, 0..1 of the maximum.
    pub gradient: f32,
    /// T/m/s.
    pub slew: f32,

    /// Fast period from the played note instead of from the protocol.
    pub keytrack: bool,
    pub octave: i32,
    pub tune: f32,
    pub tr_mult: f32,
    /// Shot period from the host tempo: `sync_beats` quarter notes.
    pub sync: bool,
    pub sync_beats: f32,
    pub train: f32,
    pub bandwidth: f32,
    pub prep: f32,
    pub position: f32,
    pub evolve: f32,
    /// Play a single shot per note and ignore the note off.
    pub one_shot: bool,
    pub resume: Resume,
    /// Inversion recovery sequences: 0 everything, 1 only the inversion, 2 only the readout.
    pub ir_part: u8,
    /// Slices per FLAIR pass.
    pub group: u32,

    /// Slice, phase, read, spoil, prep.
    pub layers: [f32; N_LAYERS],
    /// X, Y, Z.
    pub coils: [f32; 3],

    pub listen: f32,
    pub room: f32,
    pub width: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    /// How much the note velocity sets the gradient amplitude, 0..1.
    pub vel_sens: f32,
    /// Linear output gain.
    pub gain: f32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            seq: Seq::Tse,
            plane: 0,
            tilt: 0.0,
            rotate: 0.0,
            field: 3.0,
            bore: 0,
            size: 1.0,
            damping: 0.5,
            rattle: 0.0,
            gradient: 0.7,
            slew: 150.0,
            keytrack: false,
            octave: 0,
            tune: 0.0,
            tr_mult: 1.0,
            sync: false,
            sync_beats: 1.0,
            train: 0.5,
            bandwidth: 0.5,
            prep: 0.5,
            position: 0.0,
            evolve: 1.0,
            one_shot: false,
            resume: Resume::Notes,
            ir_part: 0,
            group: 6,
            layers: [1.0; N_LAYERS],
            coils: [1.0; 3],
            listen: 0.3,
            room: 0.3,
            width: 0.7,
            attack_ms: 0.0,
            release_ms: 30.0,
            vel_sens: 0.7,
            gain: 1.0,
        }
    }
}

/// Maps the train control to a fill fraction: the middle is the protocol default.
pub fn train_fraction(seq: Seq, x: f32) -> f32 {
    let d = seq.info().train;
    if x < 0.5 {
        d * 2.0 * x
    } else {
        d + (1.0 - d) * (2.0 * x - 1.0)
    }
}

/// What the audio thread tells the GUI.
pub struct Shared {
    pub scope: [Vec<AtomicU32>; 3],
    /// Total number of scope samples written so far: the write index is this modulo
    /// `SCOPE_LEN`. It keeps counting so the display can align itself to it.
    pub scope_pos: AtomicUsize,
    /// Scope samples per second.
    pub scope_rate: AtomicU32,
    pub tf_us: AtomicU32,
    pub ts_ms: AtomicU32,
    pub train_n: AtomicU32,
    /// Scan progress of the most recent voice, 0..65535. u32::MAX when idle.
    pub progress: AtomicU32,
    pub voices: AtomicU32,
    pub peak: AtomicU32,
    /// The GUI's own scan button.
    pub gui_gate: AtomicBool,
    /// The scan position slider is being held: the scan stays where the slider is.
    pub scrub: AtomicBool,
}

pub const SCOPE_LEN: usize = 1 << 15;

impl Default for Shared {
    fn default() -> Self {
        let mk = || (0..SCOPE_LEN).map(|_| AtomicU32::new(0)).collect::<Vec<_>>();
        Self {
            scope: [mk(), mk(), mk()],
            scope_pos: AtomicUsize::new(0),
            scope_rate: AtomicU32::new(12000),
            tf_us: AtomicU32::new(0),
            ts_ms: AtomicU32::new(0),
            train_n: AtomicU32::new(0),
            progress: AtomicU32::new(u32::MAX),
            voices: AtomicU32::new(0),
            peak: AtomicU32::new(0),
            // KSPACE_AUTOPLAY=1 starts scanning right away, for testing without a keyboard.
            gui_gate: AtomicBool::new(std::env::var_os("KSPACE_AUTOPLAY").is_some()),
            scrub: AtomicBool::new(false),
        }
    }
}

#[derive(Default)]
struct Voice {
    active: bool,
    gate: bool,
    note: u8,
    vel: f32,
    env: f32,
    /// Samples since note on.
    t: f64,
    block_end: f64,
    seq: Seq,
    st: SeqState,
    /// Scan progress accumulated while playing.
    p_run: f64,
    age: u64,
    /// A one-shot voice that has scheduled everything it is going to play.
    done: bool,
    /// Envelope times velocity, for the cold head.
    level: f32,
    events: EventList,
}

/// Everything the voices need that is the same for all of them during a block.
struct Common {
    sr: f64,
    seq: Seq,
    tf_base: f64,
    keytrack: bool,
    pitch_ratio: f64,
    ts: f64,
    frac: f32,
    bw: f32,
    prep: f32,
    position: f32,
    evolve: f64,
    scan_s: f64,
    plane: usize,
    rots: [seq::Rot; 3],
    ramp_unit: f32,
    attack: f32,
    release: f32,
    one_shot: bool,
    ir_part: u8,
    group: u32,
    t1: f64,
}

impl Voice {
    fn start(&mut self, note: u8, vel: f32, age: u64, p_run: f64) {
        self.active = true;
        self.gate = true;
        self.note = note;
        self.vel = vel;
        self.env = 0.0;
        self.t = 0.0;
        self.block_end = 0.0;
        self.st = SeqState::default();
        self.p_run = p_run;
        self.age = age;
        self.done = false;
        self.level = 0.0;
        self.events.len = 0;
    }

    fn fast_period(&self, c: &Common) -> f64 {
        let tf = if c.keytrack {
            let hz = 440.0 * 2f64.powf((self.note as f64 - 69.0) / 12.0);
            1.0 / (hz * c.pitch_ratio)
        } else {
            c.tf_base / c.pitch_ratio
        };
        tf.clamp(1.0e-4, 0.25)
    }

    fn progress(&self, c: &Common) -> f32 {
        ((c.position as f64 + self.p_run).fract()) as f32
    }

    #[inline]
    fn tick(&mut self, c: &Common, layer_gain: &[f32; N_LAYERS], out: &mut [f32; 3]) {
        if self.seq != c.seq {
            self.seq = c.seq;
            self.st = SeqState::default();
        }
        // Schedule blocks a sample ahead, so every lobe is known before its first sample. A voice
        // that has been let go keeps scanning while it fades: the release is a fade of the
        // sequence, and with nothing scheduled there would be nothing left to fade.
        let mut guard = 0;
        while !self.done && self.block_end <= self.t + 1.0 && guard < 16 {
            let tf = self.fast_period(c);
            let ctx = Ctx {
                tf,
                ts: c.ts.max(tf),
                frac: c.frac,
                bw: c.bw,
                prep: c.prep,
                p: self.progress(c),
                shots: (c.scan_s / c.ts.max(1e-3)) as f32,
                plane: c.plane,
                rots: c.rots,
                one_shot: c.one_shot,
                ir_part: c.ir_part,
                group: c.group,
                t1: c.t1,
            };
            let mut em = Emit {
                list: &mut self.events,
                t_base: self.block_end,
                sr: c.sr,
                ramp_unit: c.ramp_unit,
                rot: c.rots[c.plane],
                cos: 1.0,
                sin: 0.0,
            };
            let d = seq::next_block(c.seq, &mut self.st, &ctx, &mut em);
            self.block_end += (d * c.sr).max(1.0);
            self.p_run = (self.p_run + c.evolve * d / c.scan_s).fract();
            guard += 1;
            if c.one_shot && self.st.shots_done > 0 {
                self.done = true;
            }
        }
        // A one-shot voice lets go by itself once its last lobe has played.
        if self.done && self.events.len == 0 && self.t >= self.block_end - 2.0 {
            self.gate = false;
        }

        if self.gate {
            self.env = (self.env + c.attack).min(1.0);
        } else {
            self.env -= c.release;
            if self.env <= 0.0 {
                self.active = false;
                self.level = 0.0;
                self.events.len = 0;
                return;
            }
        }
        let gain = self.env * self.vel;
        self.level = gain;

        let mut acc = [0.0f32; 3];
        let mut i = 0;
        while i < self.events.len {
            let e = &mut self.events.ev[i];
            let u = (self.t - e.t0) as f32;
            let lg = layer_gain[e.layer as usize];
            match e.kind {
                Kind::Trap => {
                    let v = e.eval(u) * lg;
                    acc[0] += v * e.dir[0];
                    acc[1] += v * e.dir[1];
                    acc[2] += v * e.dir[2];
                }
                Kind::Spiral => {
                    let (a, b) = e.eval_spiral(u);
                    for k in 0..3 {
                        acc[k] += lg * (a * e.dir[k] + b * e.dir2[k]);
                    }
                }
            }
            if u - 0.5 >= e.dur {
                self.events.len -= 1;
                self.events.ev[i] = self.events.ev[self.events.len];
            } else {
                i += 1;
            }
        }
        out[0] += acc[0] * gain;
        out[1] += acc[1] * gain;
        out[2] += acc[2] * gain;
        self.t += 1.0;
    }
}

pub struct Engine {
    sr: f32,
    voices: [Voice; N_VOICES],
    counter: u64,
    bend: f32,
    body: Body,
    room: Room,
    coldhead: ColdHead,
    /// Smoothed gains.
    layer_gain: [f32; N_LAYERS],
    coil_gain: [f32; 3],
    out_gain: f32,
    drive: f32,
    rattle: f32,
    cold_gain: f32,
    one_shot: bool,
    resume: Resume,
    /// How far the scan has got beyond the scan position: where the next note starts when notes
    /// resume the scan.
    p_keep: f64,
    /// The host transport: whether it runs, and the song time in seconds.
    playing: bool,
    song_s: f64,
    vel_sens: f32,
    seq: Seq,
    last_position: f32,
    size: f32,
    damping: f32,
    field: f32,
    dc: [[f32; 2]; 2],
    scope_acc: [f32; 3],
    scope_n: u32,
    scope_div: u32,
    peak: f32,
    pub shared: Arc<Shared>,
}

impl Engine {
    pub fn new(sr: f32) -> Self {
        let shared = Arc::new(Shared::default());
        let mut e = Self {
            sr,
            voices: Default::default(),
            counter: 0,
            bend: 0.0,
            body: Body::new(sr),
            room: Room::new(sr),
            coldhead: ColdHead::new(sr),
            layer_gain: [1.0; N_LAYERS],
            coil_gain: [1.0; 3],
            out_gain: 0.0,
            drive: 1.0,
            rattle: 0.0,
            cold_gain: 0.0,
            one_shot: false,
            resume: Resume::Notes,
            p_keep: 0.0,
            playing: false,
            song_s: 0.0,
            vel_sens: 0.7,
            seq: Seq::Tse,
            last_position: 0.0,
            size: 1.0,
            damping: 0.5,
            field: 3.0,
            dc: [[0.0; 2]; 2],
            scope_acc: [0.0; 3],
            scope_n: 0,
            scope_div: 4,
            peak: 0.0,
            shared,
        };
        e.set_sample_rate(sr);
        e
    }

    /// Allocates: call this outside of the audio callback.
    pub fn set_sample_rate(&mut self, sr: f32) {
        self.sr = sr;
        self.body = Body::new(sr);
        self.room = Room::new(sr);
        self.coldhead = ColdHead::new(sr);
        self.scope_div = (sr / 12000.0).round().max(1.0) as u32;
        self.shared.scope_rate.store((sr / self.scope_div as f32) as u32, Ordering::Relaxed);
        self.reset();
    }

    pub fn reset(&mut self) {
        for v in &mut self.voices {
            v.active = false;
            v.events.len = 0;
        }
        self.body.reset();
        self.room.reset();
        self.coldhead.reset();
        self.dc = [[0.0; 2]; 2];
        self.bend = 0.0;
        self.cold_gain = 0.0;
        self.p_keep = 0.0;
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        self.counter += 1;
        let idx = self
            .voices
            .iter()
            .position(|v| !v.active)
            .or_else(|| {
                // Steal a released voice first, the oldest one otherwise.
                self.voices
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, v)| (v.gate, v.age))
                    .map(|(i, _)| i)
            })
            .unwrap_or(0);
        let level = 1.0 - self.vel_sens + self.vel_sens * velocity.clamp(0.0, 1.0);
        let from = if self.resume != Resume::Off { self.p_keep } else { 0.0 };
        self.voices[idx].start(note, level, self.counter, from);
        if self.seq == Seq::ColdHead {
            self.coldhead.retrigger();
        }
    }

    pub fn note_off(&mut self, note: u8) {
        // One-shot voices always play their shot to the end.
        if self.one_shot {
            return;
        }
        for v in &mut self.voices {
            if v.active && v.gate && v.note == note {
                v.gate = false;
            }
        }
    }

    pub fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.gate = false;
        }
    }

    /// Tells the engine about the host transport, before the blocks of one buffer are rendered:
    /// whether it is running, and the song time in seconds at the start of the buffer. The
    /// resumed scan goes back to the scan position whenever the transport starts.
    pub fn set_transport(&mut self, playing: bool, seconds: f64) {
        if playing && !self.playing {
            self.p_keep = 0.0;
        }
        self.playing = playing;
        self.song_s = seconds;
    }

    /// Pitch bend in semitones.
    pub fn set_pitch_bend(&mut self, semitones: f32) {
        self.bend = semitones;
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    /// Renders one block. `tempo` is in beats per minute.
    pub fn process(&mut self, p: &Params, tempo: f64, out_l: &mut [f32], out_r: &mut [f32]) {
        let sr = self.sr as f64;
        let info = p.seq.info();
        self.one_shot = p.one_shot;
        self.resume = p.resume;
        self.vel_sens = p.vel_sens.clamp(0.0, 1.0);
        self.seq = p.seq;
        // Moving the scan position moves the scan, and holding the slider holds it.
        let scrub = self.shared.scrub.load(Ordering::Relaxed);
        if scrub || p.position != self.last_position {
            self.last_position = p.position;
            for v in &mut self.voices {
                v.p_run = 0.0;
            }
            self.p_keep = 0.0;
        }
        // Without it the scan position is where every note starts.
        if p.resume == Resume::Off {
            self.p_keep = 0.0;
        }
        // Locked to the song, the scan is wherever the song time puts it, for every voice.
        if p.resume == Resume::Song && self.playing {
            if !scrub {
                let at = (p.evolve as f64 * self.song_s / info.scan_s).rem_euclid(1.0);
                self.p_keep = at;
                for v in &mut self.voices {
                    v.p_run = at;
                }
            }
            self.song_s += out_l.len() as f64 / sr;
        }
        let semis = p.octave as f64 * 12.0 + p.tune as f64 + self.bend as f64;
        let ts = if p.sync {
            p.sync_beats as f64 * 60.0 / tempo.clamp(20.0, 999.0)
        } else {
            info.ts_s * p.tr_mult as f64
        }
        .clamp(2.0e-3, 60.0);
        let common = Common {
            sr,
            seq: p.seq,
            tf_base: p.seq.tf_default(p.field),
            keytrack: p.keytrack,
            pitch_ratio: 2f64.powf(semis / 12.0),
            ts,
            frac: train_fraction(p.seq, p.train).clamp(0.0, 1.0),
            bw: p.bandwidth,
            prep: p.prep,
            position: p.position,
            evolve: if scrub { 0.0 } else { p.evolve as f64 },
            scan_s: info.scan_s,
            plane: p.plane.min(2),
            rots: [0, 1, 2].map(|pl| seq::orientation(pl, p.tilt, p.rotate)),
            // Time to ramp to the full gradient amplitude: G / slew rate.
            ramp_unit: (0.040 * p.gradient.max(0.05) / p.slew.max(1.0)) * self.sr,
            attack: 1.0 / (p.attack_ms * 1e-3 * self.sr).max(1.0),
            release: 1.0 / (p.release_ms * 1e-3 * self.sr).max(1.0),
            one_shot: p.one_shot,
            ir_part: p.ir_part,
            group: p.group,
            // T1 of most tissue goes roughly with the cube root of the field.
            t1: ((p.field as f64 / 3.0).clamp(0.05, 4.0)).powf(0.33),
        };

        let is_cold = p.seq == Seq::ColdHead;
        let frac = common.frac;
        let chirp_period = self
            .voices
            .iter()
            .filter(|v| v.active)
            .max_by_key(|v| v.age)
            .map_or(common.tf_base / common.pitch_ratio, |v| v.fast_period(&common));
        let mut cold = ColdCtl {
            period: ts as f32,
            chirp_hz: (1.0 / chirp_period) as f32,
            // The stroke length is a fraction of the half cycle between the valves.
            tau: (frac * ts as f32 * 0.34).max(0.004),
            bright_hz: 3200.0 * 4.5f32.powf(p.bandwidth),
            exhaust: p.prep.powf(1.2),
            layers: self.layer_gain,
            width: p.width,
        };

        // The Lorentz force is the field times the current. 3.1 puts the peaks of most sequences
        // at 3 T just where the panels begin to saturate; the body turns part of the force into
        // level and all of it into how hard the structure is driven.
        let b = (p.field / 3.0).max(0.02);
        let drive_t = 3.1 * b * (0.4 + 0.9 * p.gradient);
        let gain_t = p.gain * info.gain;

        let k = 1.0 - (-1.0 / (0.005 * self.sr)).exp();

        for (n, (l, r)) in out_l.iter_mut().zip(out_r.iter_mut()).enumerate() {
            // The resonators follow the body controls in small steps.
            if n % 32 == 0 {
                self.size += 0.25 * (p.size - self.size);
                self.damping += 0.25 * (p.damping - self.damping);
                self.field += 0.25 * (p.field - self.field);
                self.body.configure(BodyParams {
                    bore: p.bore,
                    size: (self.size * 400.0).round() / 400.0,
                    damping: (self.damping * 200.0).round() / 200.0,
                    width: p.width,
                    field: (self.field * 25.0).round() / 25.0,
                });
            }
            for i in 0..N_LAYERS {
                self.layer_gain[i] += k * (p.layers[i] - self.layer_gain[i]);
            }
            for i in 0..3 {
                self.coil_gain[i] += k * (p.coils[i] - self.coil_gain[i]);
            }
            self.out_gain += k * (gain_t - self.out_gain);
            self.drive += k * (drive_t - self.drive);
            self.rattle += k * (p.rattle - self.rattle);

            let mut g = [0.0f32; 3];
            for v in self.voices.iter_mut() {
                if v.active {
                    v.tick(&common, &self.layer_gain, &mut g);
                }
            }
            for i in 0..3 {
                g[i] *= self.coil_gain[i];
                self.scope_acc[i] += g[i];
            }
            self.scope_n += 1;
            if self.scope_n >= self.scope_div {
                let pos = self.shared.scope_pos.load(Ordering::Relaxed);
                let inv = 1.0 / self.scope_n as f32;
                for i in 0..3 {
                    self.shared.scope[i][pos % SCOPE_LEN].store((self.scope_acc[i] * inv).to_bits(), Ordering::Relaxed);
                }
                self.shared.scope_pos.store(pos.wrapping_add(1), Ordering::Relaxed);
                self.scope_acc = [0.0; 3];
                self.scope_n = 0;
            }

            let (mut yl, mut yr) = self.body.tick(g, self.drive, self.rattle);

            // The cold head is not part of the gradient system: it goes straight to the room.
            if is_cold {
                let level = self.voices.iter().fold(0.0f32, |a, v| if v.active { a.max(v.level) } else { a });
                self.cold_gain += k * (level - self.cold_gain);
                if self.cold_gain > 1e-4 {
                    cold.layers = self.layer_gain;
                    let (cl, cr) = self.coldhead.tick(&cold);
                    yl += cl * self.cold_gain;
                    yr += cr * self.cold_gain;
                }
            } else {
                self.cold_gain = 0.0;
            }

            let (yl, yr) = self.room.tick(yl, yr, p.listen, p.room);

            // DC blocker and a safety clipper that only acts on overs.
            let mut y = [yl * self.out_gain, yr * self.out_gain];
            for ch in 0..2 {
                let [x1, y1] = self.dc[ch];
                let hp = y[ch] - x1 + 0.9985 * y1;
                self.dc[ch] = [y[ch], hp];
                let a = hp.abs();
                y[ch] = if a > 0.8 { hp.signum() * (0.8 + 0.2 * body::soft((a - 0.8) * 5.0)) } else { hp };
                self.peak = self.peak.max(a);
            }
            *l = y[0];
            *r = y[1];
        }

        // Tell the GUI what is going on.
        let sh = &self.shared;
        let newest = self.voices.iter().filter(|v| v.active).max_by_key(|v| v.age);
        match newest {
            Some(v) => {
                sh.tf_us.store((v.fast_period(&common) * 1e6) as u32, Ordering::Relaxed);
                sh.train_n.store(v.st.n, Ordering::Relaxed);
                sh.progress.store((v.progress(&common) * 65535.0) as u32, Ordering::Relaxed);
                if p.resume != Resume::Off {
                    self.p_keep = v.p_run;
                }
            }
            None => {
                sh.tf_us.store((common.tf_base / common.pitch_ratio * 1e6) as u32, Ordering::Relaxed);
                // A scan that will be resumed is shown where it stopped.
                let at = if p.resume != Resume::Off && self.p_keep > 0.0 {
                    ((p.position as f64 + self.p_keep).fract() * 65535.0) as u32
                } else {
                    u32::MAX
                };
                sh.progress.store(at, Ordering::Relaxed);
            }
        }
        sh.ts_ms.store((ts * 1e3) as u32, Ordering::Relaxed);
        sh.voices.store(self.active_voices() as u32, Ordering::Relaxed);
        sh.peak.store(self.peak.to_bits(), Ordering::Relaxed);
        self.peak *= 0.9f32.powf(out_l.len() as f32 / 512.0);
    }
}
