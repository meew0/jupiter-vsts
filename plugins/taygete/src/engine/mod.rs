//! The realtime audio engine: sample voices, per-slot processing, the step sequencer, send
//! effects and the master chain. It never allocates or locks while processing.

pub mod fx;
pub mod seq;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use crossbeam_channel::{bounded, Receiver, Sender};

use crate::library::SampleData;
use crate::model::*;
use fx::{Crunch, FxProcessor, OnePole, Svf, SvfCoef};

const MAX_VOICES: usize = 48;
const CHUNK: usize = 512;
const PREVIEW_SLOT: u8 = NUM_SLOTS as u8;
const HAAS_LEN: usize = 8192;

/// An immutable picture of everything the engine needs. Built on the GUI thread.
#[derive(Default)]
pub struct Snapshot {
    pub project: Project,
    pub samples: [Option<Arc<SampleData>>; NUM_SLOTS],
    pub wander: [Vec<Arc<SampleData>>; NUM_SLOTS],
}

pub enum Command {
    Preview(Arc<SampleData>, f32),
    StopPreview,
    Trigger { slot: usize, vel: f32 },
    StopAll,
}

/// Things to be dropped away from the audio thread.
pub enum Trash {
    Snapshot(Arc<Snapshot>),
    Sample(Arc<SampleData>),
}

/// State shared between the engine and the rest of the plugin.
pub struct EngineShared {
    /// The latest published snapshot. The audio thread only ever `try_lock`s this, and only
    /// when `snapshot_version` says there is something new.
    snapshot: Mutex<Arc<Snapshot>>,
    snapshot_version: AtomicU64,
    cmd_tx: Sender<Command>,
    cmd_rx: Receiver<Command>,
    trash_tx: Sender<Trash>,
    trash_rx: Receiver<Trash>,
    /// Internal transport (used when the host is not playing).
    pub playing: AtomicBool,
    pub host_playing: AtomicBool,
    /// True when the host supplies a tempo (then the project's own tempo is not used).
    pub host_tempo: AtomicBool,
    /// Current position within the pattern in steps (f32 bits), negative when stopped.
    pub playhead: AtomicU32,
    pub pattern: AtomicU8,
    pub tempo: AtomicU32,
    pub slot_hits: [AtomicU32; NUM_SLOTS],
    /// Counts note-ons received from the host, so the editor can show MIDI activity.
    pub midi_notes: AtomicU32,
    pub peak: [AtomicU32; 2],
}

impl EngineShared {
    pub fn new() -> Arc<Self> {
        let (cmd_tx, cmd_rx) = bounded(256);
        let (trash_tx, trash_rx) = bounded::<Trash>(1024);
        // Whatever the audio thread hands back is freed here, promptly and off the audio thread.
        // The thread ends when the engine state (the last sender) goes away.
        let rx: Receiver<Trash> = trash_rx.clone();
        let _ = std::thread::Builder::new().name("taygete-trash".into()).spawn(move || while rx.recv().is_ok() {});
        Arc::new(Self {
            snapshot: Mutex::new(Arc::new(Snapshot::default())),
            snapshot_version: AtomicU64::new(1),
            cmd_tx,
            cmd_rx,
            trash_tx,
            trash_rx,
            playing: AtomicBool::new(false),
            host_playing: AtomicBool::new(false),
            host_tempo: AtomicBool::new(false),
            playhead: AtomicU32::new((-1f32).to_bits()),
            pattern: AtomicU8::new(0),
            tempo: AtomicU32::new(120f32.to_bits()),
            slot_hits: Default::default(),
            midi_notes: AtomicU32::new(0),
            peak: Default::default(),
        })
    }

    pub fn send(&self, cmd: Command) {
        let _ = self.cmd_tx.try_send(cmd);
    }

    /// Publishes a new snapshot. The previous one is released on the calling thread if the
    /// engine isn't holding on to it, otherwise the engine hands it back through the trash queue.
    pub fn publish(&self, snap: Snapshot) {
        let old = std::mem::replace(&mut *self.snapshot.lock(), Arc::new(snap));
        self.snapshot_version.fetch_add(1, Ordering::Release);
        drop(old);
        self.collect_garbage();
    }

    /// Drops everything the audio thread has discarded. Call from a non-realtime thread.
    pub fn collect_garbage(&self) {
        while self.trash_rx.try_recv().is_ok() {}
    }

    pub fn playhead(&self) -> f32 {
        f32::from_bits(self.playhead.load(Ordering::Relaxed))
    }

    pub fn tempo(&self) -> f32 {
        f32::from_bits(self.tempo.load(Ordering::Relaxed))
    }

    pub fn is_running(&self) -> bool {
        self.playing.load(Ordering::Relaxed) || self.host_playing.load(Ordering::Relaxed)
    }
}

#[derive(Clone, Copy, Default)]
pub struct Transport {
    pub playing: bool,
    pub tempo: Option<f64>,
    /// Position in quarter notes at the start of the block.
    pub pos_beats: Option<f64>,
}

#[derive(Default)]
struct Voice {
    data: Option<Arc<SampleData>>,
    slot: u8,
    pos: [f64; 2],
    inc: [f64; 2],
    lo: f64,
    hi: f64,
    gain: f32,
    env: f32,
    decay_mul: f32,
    hold: u32,
    age: u32,
    trans_env: f32,
    trans_amt: f32,
    trans_coef: f32,
    fade_in: f32,
    fade_out: f32,
    stereo: Option<StereoMode>,
    delay: u32,
    rel: f32,
    rel_step: f32,
    rel_delay: u32,
}

#[derive(Default)]
struct SlotDsp {
    tilt: [OnePole; 2],
    hp: [Svf; 2],
    lp: [Svf; 2],
    haas: Vec<f32>,
    haas_idx: usize,
    gain: f32,
    active: u32,
}

pub struct Engine {
    shared: Arc<EngineShared>,
    sr: f32,
    snap: Arc<Snapshot>,
    snap_version: u64,
    voices: Vec<Voice>,
    slots: Vec<SlotDsp>,
    bus: [Vec<f32>; 2],
    mix: [Vec<f32>; 2],
    send: [[Vec<f32>; 2]; 2],
    preview: [Vec<f32>; 2],
    fx: [FxProcessor; 2],
    crunch: Crunch,
    master_hp: [Svf; 2],
    master_lp: [Svf; 2],
    master_gain: f32,
    master_primed: bool,
    rng: u32,
    /// Internal transport position in steps.
    internal_pos: f64,
    was_internal: bool,
    was_running: bool,
    last_pos: f64,
    pass: u32,
    pending: Vec<(usize, f32, u32)>,
}

#[inline]
fn hermite(buf: &[f32], pos: f64) -> f32 {
    let i = pos as usize;
    let t = (pos - i as f64) as f32;
    let n = buf.len();
    let x0 = buf[i.saturating_sub(1)];
    let x1 = buf[i];
    let x2 = buf[(i + 1).min(n - 1)];
    let x3 = buf[(i + 2).min(n - 1)];
    let c = (x2 - x0) * 0.5;
    let v = x1 - x2;
    let w = c + v;
    let a = w + v + (x3 - x1) * 0.5;
    let b = w + a;
    ((a * t - b) * t + c) * t + x1
}

impl Engine {
    pub fn new(shared: Arc<EngineShared>, sr: f32) -> Self {
        let buf = || vec![0f32; CHUNK];
        let snap_version = shared.snapshot_version.load(Ordering::Acquire);
        let snap = shared.snapshot.lock().clone();
        Self {
            shared,
            sr,
            snap,
            snap_version,
            voices: (0..MAX_VOICES).map(|_| Voice::default()).collect(),
            slots: (0..NUM_SLOTS).map(|_| SlotDsp { haas: vec![0.0; HAAS_LEN], ..Default::default() }).collect(),
            bus: [buf(), buf()],
            mix: [buf(), buf()],
            send: [[buf(), buf()], [buf(), buf()]],
            preview: [buf(), buf()],
            fx: [FxProcessor::new(sr), FxProcessor::new(sr)],
            crunch: Crunch::default(),
            master_hp: Default::default(),
            master_lp: Default::default(),
            master_gain: 0.0,
            master_primed: false,
            rng: 0x9E37_79B9,
            internal_pos: 0.0,
            was_internal: false,
            was_running: false,
            last_pos: 0.0,
            pass: 0,
            pending: Vec::with_capacity(64),
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1u32 << 24) as f32
    }

    fn trash_sample(&self, d: Arc<SampleData>) {
        // If the queue is full the Arc is simply dropped here; other owners normally remain.
        let _ = self.shared.trash_tx.try_send(Trash::Sample(d));
    }

    fn kill_voice(&mut self, i: usize) {
        if let Some(d) = self.voices[i].data.take() {
            self.trash_sample(d);
        }
    }

    fn reset_dsp(&mut self) {
        for d in self.slots.iter_mut() {
            d.tilt = Default::default();
            d.hp = Default::default();
            d.lp = Default::default();
            d.haas.iter_mut().for_each(|v| *v = 0.0);
            d.gain = 0.0;
            d.active = 0;
        }
        self.fx.iter_mut().for_each(|f| f.clear());
        self.master_hp = Default::default();
        self.master_lp = Default::default();
        self.crunch = Crunch::default();
        self.master_gain = 0.0;
        self.master_primed = false;
    }

    pub fn stop_all(&mut self) {
        for i in 0..self.voices.len() {
            self.kill_voice(i);
        }
    }

    /// Fades out every voice of a slot, starting `delay` samples into the next chunk.
    fn release_slot(&mut self, slot: u8, delay: u32) {
        let step = 1.0 / (0.004 * self.sr);
        for v in self.voices.iter_mut() {
            if v.data.is_some() && v.slot == slot && v.rel_step == 0.0 {
                v.rel_step = step;
                v.rel_delay = delay;
            }
        }
    }

    fn free_voice(&mut self) -> usize {
        if let Some(i) = self.voices.iter().position(|v| v.data.is_none()) {
            return i;
        }
        // Steal the oldest voice.
        let i = (0..self.voices.len()).max_by_key(|&i| self.voices[i].age).unwrap_or(0);
        self.kill_voice(i);
        i
    }

    /// Queues a hit on a slot. `vel` is 0..1, `delay` in samples from the start of the next
    /// `process` call.
    pub fn note_on(&mut self, slot: usize, vel: f32, delay: u32) {
        if slot < NUM_SLOTS && self.pending.len() < self.pending.capacity() {
            self.pending.push((slot, vel, delay));
        }
    }

    fn trigger(&mut self, slot: usize, vel: f32, delay: u32) {
        let snap = self.snap.clone();
        let s = &snap.project.slots[slot];
        let pool = &snap.wander[slot];
        let data = if s.wander > 0.0 && !pool.is_empty() && self.rand() < s.wander {
            let k = (self.rand() * pool.len() as f32) as usize;
            Some(pool[k.min(pool.len() - 1)].clone())
        } else {
            snap.samples[slot].clone()
        };
        let Some(data) = data else { return };
        let frames = data.frames() as f64;
        let (a, b) = (s.start.min(s.end) as f64, s.start.max(s.end) as f64);
        let mut lo = (a * frames).floor();
        let hi = (b * frames).ceil().min(frames);
        if hi - lo < 4.0 {
            self.trash_sample(data);
            return;
        }
        if !s.poly {
            self.release_slot(slot as u8, delay);
        }
        if s.mute_group > 0 {
            for other in 0..NUM_SLOTS {
                if other != slot && snap.project.slots[other].mute_group == s.mute_group {
                    self.release_slot(other as u8, delay);
                }
            }
        }
        let vel = vel.clamp(0.0, 1.0);
        let amp = (1.0 - s.vel_volume) + s.vel_volume * vel * vel;
        if !s.reverse && s.vel_start > 0.0 {
            let off = (s.vel_start * (1.0 - vel) * 0.04 * data.sample_rate) as f64;
            lo = (lo + off).min(hi - 4.0);
        }
        let ratio = (data.sample_rate / self.sr) as f64
            * 2f64.powf(((s.pitch + snap.project.kit_pitch) as f64) / 12.0);
        let cents = match s.pitch_spread {
            1 => 8.0,
            2 => 22.0,
            _ => 0.0,
        };
        let spread = 2f64.powf(cents / 1200.0);
        let inc = if s.reverse { [-ratio / spread, -ratio * spread] } else { [ratio / spread, ratio * spread] };
        let start = if s.reverse { hi - 1.001 } else { lo };
        let region = (hi - lo) as f32;
        let sr = self.sr;
        let i = self.free_voice();
        self.voices[i] = Voice {
            data: Some(data),
            slot: slot as u8,
            pos: [start, start],
            inc,
            lo,
            hi,
            gain: amp * if s.invert { -1.0 } else { 1.0 },
            env: 1.0,
            decay_mul: decay_seconds(s.decay).map(|d| 0.001f32.powf(1.0 / (d * sr))).unwrap_or(1.0),
            hold: (hold_seconds(s.hold) * sr) as u32,
            age: 0,
            trans_env: 1.0,
            trans_amt: if s.transient >= 0.0 { s.transient * 2.2 } else { s.transient },
            trans_coef: (-1.0 / ((if s.transient >= 0.0 { 0.012 } else { 0.03 }) * sr)).exp(),
            fade_in: s.fade_in * region,
            fade_out: s.fade_out * region,
            stereo: Some(s.stereo),
            delay,
            rel: 1.0,
            rel_step: 0.0,
            rel_delay: 0,
        };
        self.shared.slot_hits[slot].fetch_add(1, Ordering::Relaxed);
    }

    fn start_preview(&mut self, data: Arc<SampleData>, gain: f32) {
        let step = 1.0 / (0.003 * self.sr);
        for v in self.voices.iter_mut() {
            if v.data.is_some() && v.slot == PREVIEW_SLOT && v.rel_step == 0.0 {
                v.rel_step = step;
            }
        }
        let frames = data.frames() as f64;
        if frames < 4.0 {
            self.trash_sample(data);
            return;
        }
        let ratio = (data.sample_rate / self.sr) as f64;
        let i = self.free_voice();
        self.voices[i] = Voice {
            data: Some(data),
            slot: PREVIEW_SLOT,
            pos: [0.0, 0.0],
            inc: [ratio, ratio],
            lo: 0.0,
            hi: frames,
            gain,
            env: 1.0,
            decay_mul: 1.0,
            hold: 0,
            age: 0,
            trans_env: 0.0,
            trans_amt: 0.0,
            trans_coef: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            stereo: Some(StereoMode::Stereo),
            delay: 0,
            rel: 1.0,
            rel_step: 0.0,
            rel_delay: 0,
        };
    }

    /// Renders all voices of one slot into `self.bus`. Returns true if anything sounded.
    fn render_voices(&mut self, slot: u8, n: usize) -> bool {
        let mut any = false;
        let (bl, br) = {
            let [l, r] = &mut self.bus;
            (&mut l[..n], &mut r[..n])
        };
        bl.fill(0.0);
        br.fill(0.0);
        let mut finished: [usize; MAX_VOICES] = [usize::MAX; MAX_VOICES];
        let mut n_fin = 0;
        for (vi, v) in self.voices.iter_mut().enumerate() {
            if v.slot != slot {
                continue;
            }
            let Some(data) = v.data.as_ref() else { continue };
            any = true;
            let (dl, dr) = (&data.l[..], &data.r[..]);
            let mode = v.stereo.unwrap_or(StereoMode::Stereo);
            let mut done = false;
            for i in 0..n {
                if v.delay > 0 {
                    v.delay -= 1;
                    continue;
                }
                let (p0, p1) = (v.pos[0], v.pos[1]);
                if p0 < v.lo || p0 >= v.hi - 1.0 || p1 < v.lo || p1 >= v.hi - 1.0 {
                    done = true;
                    break;
                }
                let (mut l, mut r) = match mode {
                    StereoMode::Stereo => (hermite(dl, p0), hermite(dr, p1)),
                    StereoMode::Mono => {
                        (0.5 * (hermite(dl, p0) + hermite(dr, p0)), 0.5 * (hermite(dl, p1) + hermite(dr, p1)))
                    }
                    StereoMode::Swap => (hermite(dr, p0), hermite(dl, p1)),
                    StereoMode::Left => (hermite(dl, p0), hermite(dl, p1)),
                    StereoMode::Right => (hermite(dr, p0), hermite(dr, p1)),
                };
                let mut g = v.gain * v.env * v.rel;
                if v.trans_amt != 0.0 {
                    g *= (1.0 + v.trans_amt * v.trans_env).max(0.0);
                    v.trans_env *= v.trans_coef;
                }
                // Fades follow the direction of playback: "in" is where the voice starts.
                let (from_start, to_end) =
                    if v.inc[0] < 0.0 { (v.hi - p0, p0 - v.lo) } else { (p0 - v.lo, v.hi - p0) };
                if v.fade_in > 0.0 {
                    g *= ((from_start as f32) / v.fade_in).min(1.0);
                }
                if v.fade_out > 0.0 {
                    g *= ((to_end as f32) / v.fade_out).min(1.0);
                }
                l *= g;
                r *= g;
                bl[i] += l;
                br[i] += r;
                v.pos[0] += v.inc[0];
                v.pos[1] += v.inc[1];
                v.age += 1;
                if v.age > v.hold {
                    v.env *= v.decay_mul;
                }
                if v.rel_step > 0.0 {
                    if v.rel_delay > 0 {
                        v.rel_delay -= 1;
                    } else {
                        v.rel -= v.rel_step;
                    }
                }
                if v.env < 1e-4 || v.rel <= 0.0 {
                    done = true;
                    break;
                }
            }
            if done {
                finished[n_fin] = vi;
                n_fin += 1;
            }
        }
        for &vi in &finished[..n_fin] {
            self.kill_voice(vi);
        }
        any
    }

    fn process_slot(&mut self, slot: usize, n: usize, any_solo: bool, had_voices: bool) {
        let snap = self.snap.clone();
        let p = &snap.project;
        let s = &p.slots[slot];
        let sr = self.sr;
        let dsp = &mut self.slots[slot];
        let audible = !s.mute && (!any_solo || s.solo);
        let target = if audible { s.volume * s.volume * p.kit_level } else { 0.0 };
        // Keep processing for a little while after the last voice so filter/Haas tails ring out.
        if had_voices {
            if dsp.active == 0 {
                // Waking up: level changes made while the slot was silent apply at once, so a
                // freshly muted slot cannot leak a transient and an unmuted one keeps its attack.
                dsp.gain = target;
            }
            dsp.active = (0.05 * sr) as u32 + CHUNK as u32;
        } else if dsp.active == 0 {
            return;
        } else {
            dsp.active = dsp.active.saturating_sub(n as u32);
        }
        let smooth = OnePole::coef(60.0, sr);
        let (bl, br) = {
            let [l, r] = &mut self.bus;
            (&mut l[..n], &mut r[..n])
        };

        if s.tone.abs() > 0.01 {
            let a = OnePole::coef(800.0, sr);
            let lo_g = 10f32.powf(-s.tone * 7.0 / 20.0);
            let hi_g = 10f32.powf(s.tone * 7.0 / 20.0);
            for i in 0..n {
                let l = dsp.tilt[0].lp(bl[i], a);
                let r = dsp.tilt[1].lp(br[i], a);
                bl[i] = l * lo_g + (bl[i] - l) * hi_g;
                br[i] = r * lo_g + (br[i] - r) * hi_g;
            }
        }
        if s.cut_lo > 0.01 {
            let c = SvfCoef::new(cut_to_hz(s.cut_lo), 0.707, sr);
            for i in 0..n {
                bl[i] = dsp.hp[0].tick(bl[i], &c).1;
                br[i] = dsp.hp[1].tick(br[i], &c).1;
            }
        }
        if s.cut_hi < 0.99 {
            let c = SvfCoef::new(cut_to_hz(s.cut_hi), 0.707, sr);
            for i in 0..n {
                bl[i] = dsp.lp[0].tick(bl[i], &c).0;
                br[i] = dsp.lp[1].tick(br[i], &c).0;
            }
        }
        if s.haas > 0 {
            let d = ((0.014 * sr) as usize).min(HAAS_LEN - 1);
            let buf = if s.haas == 1 { &mut *bl } else { &mut *br };
            for v in buf.iter_mut() {
                dsp.haas[dsp.haas_idx] = *v;
                *v = dsp.haas[(dsp.haas_idx + HAAS_LEN - d) % HAAS_LEN];
                dsp.haas_idx = (dsp.haas_idx + 1) % HAAS_LEN;
            }
        }
        let ang = (s.pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
        let (pl, pr) = (ang.cos() * std::f32::consts::SQRT_2, ang.sin() * std::f32::consts::SQRT_2);
        let sends = [s.send[0] * p.kit_send[0], s.send[1] * p.kit_send[1]];
        let [ml, mr] = &mut self.mix;
        let [[s0l, s0r], [s1l, s1r]] = &mut self.send;
        for i in 0..n {
            dsp.gain += smooth * (target - dsp.gain);
            let l = bl[i] * dsp.gain * pl;
            let r = br[i] * dsp.gain * pr;
            ml[i] += l;
            mr[i] += r;
            s0l[i] += l * sends[0];
            s0r[i] += r * sends[0];
            s1l[i] += l * sends[1];
            s1r[i] += r * sends[1];
        }
    }

    /// Fires the sequencer events that fall within `[s0, s1)` (in steps).
    fn sequence(&mut self, s0: f64, s1: f64, steps_per_sample: f64) {
        let snap = self.snap.clone();
        let beat = &snap.project.beat;
        // A hit can land up to ~2.2 steps after its step (nudge + swing + the last hit of a roll)
        // and up to ~0.75 steps before it (nudge + a pushing groove).
        let len = beat.steps() as i64;
        let k0 = (s0 - 2.3).floor() as i64;
        let k1 = (s1 + 1.0).floor() as i64;
        for lane_i in 0..NUM_SLOTS {
            if snap.samples[lane_i].is_none() {
                continue;
            }
            let lane = &beat.lanes[lane_i];
            let groove = if lane.groove_individual { lane.groove } else { beat.groove };
            for k in k0..=k1 {
                let bar = k.div_euclid(len);
                let si = k.rem_euclid(len) as usize;
                let st = lane.steps[beat.pattern_for_bar(bar)][si];
                if !st.is_on() {
                    continue;
                }
                let (off, gvel) = seq::groove_offset(groove, si);
                let base = k as f64 + lane.nudge as f64 + off as f64;
                let rolls = st.roll.max(1) as usize;
                if base + 1.0 <= s0 || base >= s1 {
                    continue;
                }
                if st.chance < 100 {
                    let h = seq::hash3(k as u32, lane_i as u32, self.pass);
                    if (h % 100) as u8 >= st.chance {
                        continue;
                    }
                }
                let mut vel = st.vel as f32 / 127.0 * gvel;
                if lane.accent {
                    vel *= beat.accent_at(si as f32);
                }
                for j in 0..rolls {
                    let t = base + j as f64 / rolls as f64;
                    if t >= s0 && t < s1 {
                        let delay = ((t - s0) / steps_per_sample).round() as u32;
                        let rv = if rolls > 1 { 0.72 + 0.28 * (j as f32 / (rolls - 1) as f32) } else { 1.0 };
                        self.trigger(lane_i, (vel * rv).clamp(0.02, 1.0), delay);
                    }
                }
            }
        }
    }

    /// Renders one block. Outputs are overwritten.
    pub fn process(&mut self, out_l: &mut [f32], out_r: &mut [f32], transport: Transport) {
        // Pick up a new snapshot if there is one.
        let version = self.shared.snapshot_version.load(Ordering::Acquire);
        if version != self.snap_version {
            // If the GUI happens to hold the lock right now, simply try again next block.
            if let Some(guard) = self.shared.snapshot.try_lock() {
                let old = std::mem::replace(&mut self.snap, Arc::clone(&guard));
                drop(guard);
                self.snap_version = version;
                let _ = self.shared.trash_tx.try_send(Trash::Snapshot(old));
            }
        }
        while let Ok(cmd) = self.shared.cmd_rx.try_recv() {
            match cmd {
                Command::Preview(d, g) => self.start_preview(d, g),
                Command::StopPreview => self.release_slot(PREVIEW_SLOT, 0),
                Command::Trigger { slot, vel } => self.note_on(slot, vel, 0),
                Command::StopAll => self.stop_all(),
            }
        }

        let total = out_l.len().min(out_r.len());
        let tempo = transport.tempo.unwrap_or(self.snap.project.tempo as f64).clamp(20.0, 400.0);
        self.shared.tempo.store((tempo as f32).to_bits(), Ordering::Relaxed);
        self.shared.host_playing.store(transport.playing, Ordering::Relaxed);
        self.shared.host_tempo.store(transport.tempo.is_some(), Ordering::Relaxed);
        let steps_per_sample = tempo / 60.0 * 4.0 / self.sr as f64;
        // In MIDI mode the host transport leaves the sequencer alone.
        let host_seq = transport.playing && !self.snap.project.midi_only;
        let internal = !transport.playing && self.shared.playing.load(Ordering::Relaxed);
        if internal && !self.was_internal {
            self.internal_pos = 0.0;
        }
        self.was_internal = internal;
        let running = host_seq || internal;
        let mut pos = if host_seq {
            match transport.pos_beats {
                Some(b) => b * 4.0,
                None => self.internal_pos,
            }
        } else {
            self.internal_pos
        };
        if running && pos < self.last_pos - 0.5 {
            self.pass = self.pass.wrapping_add(1);
        }
        // The host's position for this block and where the previous block ended agree only up to
        // rounding. Scheduling windows must tile exactly, or a hit on the seam plays twice or not
        // at all: so continue from the previous end whenever this is the same stretch of time,
        // and always finish where the host says this block ends.
        let block_end = pos + total as f64 * steps_per_sample;
        if running && self.was_running && (pos - self.last_pos).abs() < 8.0 * steps_per_sample && block_end > self.last_pos {
            pos = self.last_pos;
        }
        self.was_running = running;
        let block_start = pos;

        let mut done = 0;
        while done < total {
            let n = (total - done).min(CHUNK);
            // MIDI / GUI triggers that start within this chunk.
            let mut i = 0;
            while i < self.pending.len() {
                let (slot, vel, delay) = self.pending[i];
                if (delay as usize) < done + n {
                    self.pending.swap_remove(i);
                    self.trigger(slot, vel, delay.saturating_sub(done as u32));
                } else {
                    i += 1;
                }
            }
            if running {
                let end = if done + n >= total {
                    block_end
                } else {
                    block_start + (block_end - block_start) * (done + n) as f64 / total as f64
                };
                self.sequence(pos, end, (end - pos).max(1e-12) / n as f64);
                pos = end;
            }
            self.render_chunk(&mut out_l[done..done + n], &mut out_r[done..done + n], tempo as f32);
            done += n;
        }
        self.pending.clear();

        if running {
            self.internal_pos = pos;
            self.last_pos = pos;
            let len = self.snap.project.beat.steps() as f64;
            let bar = (pos / len).floor() as i64;
            self.shared.pattern.store(self.snap.project.beat.pattern_for_bar(bar) as u8, Ordering::Relaxed);
            self.shared.playhead.store((pos.rem_euclid(len) as f32).to_bits(), Ordering::Relaxed);
        } else {
            self.shared.playhead.store((-1f32).to_bits(), Ordering::Relaxed);
        }
    }

    fn render_chunk(&mut self, out_l: &mut [f32], out_r: &mut [f32], tempo: f32) {
        let n = out_l.len();
        let snap = self.snap.clone();
        let p = &snap.project;
        for b in self.mix.iter_mut().chain(self.send.iter_mut().flatten()) {
            b[..n].fill(0.0);
        }
        let any_solo = p.slots.iter().any(|s| s.solo);
        for slot in 0..NUM_SLOTS {
            let had = self.render_voices(slot as u8, n);
            self.process_slot(slot, n, any_solo, had);
        }
        // Send effects return into the mix.
        {
            let [ml, mr] = &mut self.mix;
            for (k, fxp) in self.fx.iter_mut().enumerate() {
                let [sl, sr_] = &self.send[k];
                fxp.process(&p.fx[k], tempo, &sl[..n], &sr_[..n], &mut ml[..n], &mut mr[..n]);
            }
        }
        // Master chain.
        let m = &p.master;
        let sr = self.sr;
        let [ml, mr] = &mut self.mix;
        let (ml, mr) = (&mut ml[..n], &mut mr[..n]);
        if m.crunch_on && m.crunch > 0.0 {
            self.crunch.process(m.crunch_kind, m.crunch, ml, mr, sr);
        }
        if m.cut_on {
            if m.cut_lo > 0.01 {
                let c = SvfCoef::new(cut_to_hz(m.cut_lo), 0.707, sr);
                for i in 0..n {
                    ml[i] = self.master_hp[0].tick(ml[i], &c).1;
                    mr[i] = self.master_hp[1].tick(mr[i], &c).1;
                }
            }
            if m.cut_hi < 0.99 {
                let c = SvfCoef::new(cut_to_hz(m.cut_hi), 0.707, sr);
                for i in 0..n {
                    ml[i] = self.master_lp[0].tick(ml[i], &c).0;
                    mr[i] = self.master_lp[1].tick(mr[i], &c).0;
                }
            }
        }
        let target = m.volume * m.volume * 1.5625;
        if !self.master_primed {
            self.master_gain = target;
            self.master_primed = true;
        }
        let smooth = OnePole::coef(60.0, sr);
        // Preview voices bypass the kit processing entirely.
        let has_preview = self.render_voices(PREVIEW_SLOT, n);
        if has_preview {
            let [bl, br] = &self.bus;
            self.preview[0][..n].copy_from_slice(&bl[..n]);
            self.preview[1][..n].copy_from_slice(&br[..n]);
        }
        let [ml, mr] = &mut self.mix;
        let mut peak = [0f32; 2];
        let mut poisoned = false;
        for i in 0..n {
            self.master_gain += smooth * (target - self.master_gain);
            let mut l = ml[i] * self.master_gain;
            let mut r = mr[i] * self.master_gain;
            if has_preview {
                l += self.preview[0][i] * self.master_gain;
                r += self.preview[1][i] * self.master_gain;
            }
            if m.soft_clip {
                l = fx::soft_clip(l);
                r = fx::soft_clip(r);
            }
            if !l.is_finite() || !r.is_finite() {
                l = 0.0;
                r = 0.0;
                poisoned = true;
            }
            peak[0] = peak[0].max(l.abs());
            peak[1] = peak[1].max(r.abs());
            out_l[i] = l;
            out_r[i] = r;
        }
        if poisoned {
            // Something produced NaN or infinity; clear all filter and effect memory so one bad
            // value cannot silence the plugin for good.
            self.stop_all();
            self.reset_dsp();
        }
        for c in 0..2 {
            let old = f32::from_bits(self.shared.peak[c].load(Ordering::Relaxed));
            let decayed = old * 0.5f32.powf(n as f32 / (0.15 * sr));
            self.shared.peak[c].store(peak[c].max(decayed).to_bits(), Ordering::Relaxed);
        }
    }
}

/// Renders `bars` bars of the beat offline. Used for audio export and tests.
pub fn render_offline(mut snapshot: Snapshot, bars: usize, sr: f32, tail_seconds: f32) -> (Vec<f32>, Vec<f32>) {
    // A render is always of the pattern, whatever plays the kit in the host.
    snapshot.project.midi_only = false;
    snapshot.project.sanitize();
    let tempo = snapshot.project.tempo as f64;
    let bar_beats = snapshot.project.beat.steps() as f64 / 4.0;
    let shared = EngineShared::new();
    shared.publish(snapshot);
    let mut engine = Engine::new(shared.clone(), sr);
    let beat_frames = (bars as f64 * bar_beats * 60.0 / tempo * sr as f64).round() as usize;
    let total = beat_frames + (tail_seconds * sr) as usize;
    let mut l = vec![0f32; total];
    let mut r = vec![0f32; total];
    let mut pos = 0usize;
    while pos < total {
        let n = (total - pos).min(256);
        let playing = pos < beat_frames;
        let n = if playing { n.min(beat_frames - pos) } else { n };
        let t = Transport {
            playing,
            tempo: Some(tempo),
            pos_beats: Some(pos as f64 / sr as f64 * tempo / 60.0),
        };
        engine.process(&mut l[pos..pos + n], &mut r[pos..pos + n], t);
        pos += n;
        shared.collect_garbage();
    }
    (l, r)
}

/// Renders the beat as a seamless loop: the pattern chain once through, with everything that
/// rings past the end folded back onto the start.
pub fn render_loop(snapshot: Snapshot, sr: f32) -> (Vec<f32>, Vec<f32>) {
    let bars = snapshot.project.beat.chain_bars();
    let tempo = snapshot.project.tempo as f64;
    let bar_beats = snapshot.project.beat.sig.steps() as f64 / 4.0;
    let len = ((bars as f64 * bar_beats * 60.0 / tempo * sr as f64).round() as usize).max(1);
    let (mut l, mut r) = render_offline(snapshot, bars, sr, 6.0);
    for i in len..l.len() {
        let j = (i - len) % len;
        l[j] += l[i];
        r[j] += r[i];
    }
    l.truncate(len);
    r.truncate(len);
    (l, r)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project with a single click sample on slot 0 and the given steps active.
    fn click_snapshot(steps: &[usize]) -> Snapshot {
        let mut p = Project::default();
        for lane in p.beat.lanes.iter_mut() {
            lane.steps = [[Step::default(); MAX_STEPS]; NUM_PATTERNS];
        }
        for &s in steps {
            p.beat.lanes[0].steps[0][s] = Step::on(127);
        }
        p.tempo = 120.0;
        p.master.soft_clip = false;
        p.slots[0].sample =
            Some(SampleRef { path: "click".into(), name: "click".into(), category: Category::Kick });
        p.slots[0].vel_volume = 0.0;
        let mut click = vec![0f32; 64];
        click[0] = 1.0;
        let data = Arc::new(SampleData { sample_rate: 48000.0, channels: 1, l: click.clone(), r: click });
        let mut snap = Snapshot { project: p, ..Default::default() };
        snap.samples[0] = Some(data);
        snap
    }

    /// Frames at which a click starts (first loud sample after a quiet stretch).
    fn onsets(l: &[f32]) -> Vec<usize> {
        let mut out = Vec::new();
        let mut quiet = 1000;
        for (i, v) in l.iter().enumerate() {
            if v.abs() > 0.2 {
                if quiet > 100 {
                    out.push(i);
                }
                quiet = 0;
            } else {
                quiet += 1;
            }
        }
        out
    }

    fn render_blocks(snap: Snapshot, block: usize, frames: usize) -> Vec<f32> {
        let tempo = snap.project.tempo as f64;
        let shared = EngineShared::new();
        shared.publish(snap);
        let mut e = Engine::new(shared, 48000.0);
        let (mut l, mut r) = (vec![0f32; frames], vec![0f32; frames]);
        let mut pos = 0;
        while pos < frames {
            let n = block.min(frames - pos);
            let t = Transport { playing: true, tempo: Some(tempo), pos_beats: Some(pos as f64 / 48000.0 * tempo / 60.0) };
            e.process(&mut l[pos..pos + n], &mut r[pos..pos + n], t);
            pos += n;
        }
        l
    }

    #[test]
    fn hits_land_on_the_grid() {
        // 120 bpm at 48 kHz: one step is 6000 frames.
        let l = render_blocks(click_snapshot(&[0, 4, 7, 15]), 256, 96000);
        let on = onsets(&l);
        assert_eq!(on.len(), 4, "{on:?}");
        for (got, want) in on.iter().zip([0usize, 24000, 42000, 90000]) {
            assert!((*got as i64 - want as i64).abs() <= 1, "hit at {got}, expected {want}");
        }
    }

    #[test]
    fn first_hit_is_not_faded_in() {
        let l = render_blocks(click_snapshot(&[0]), 256, 4800);
        let peak = l.iter().fold(0f32, |m, v| m.max(v.abs()));
        let expected = 0.8f32 * 0.8 * 0.8 * 0.8 * 1.5625; // slot gain x master gain at their defaults
        assert!((peak - expected).abs() < 0.02, "peak {peak}, expected {expected}");
    }

    #[test]
    fn output_does_not_depend_on_block_size() {
        let a = render_blocks(click_snapshot(&[0, 3, 6, 10, 13]), 64, 96000);
        let b = render_blocks(click_snapshot(&[0, 3, 6, 10, 13]), 1024, 96000);
        let c = render_blocks(click_snapshot(&[0, 3, 6, 10, 13]), 777, 96000);
        // Positions may differ by a sample of rounding, never more.
        for other in [onsets(&b), onsets(&c)] {
            let base = onsets(&a);
            assert_eq!(base.len(), other.len(), "{base:?} vs {other:?}");
            for (x, y) in base.iter().zip(&other) {
                assert!((*x as i64 - *y as i64).abs() <= 1, "{base:?} vs {other:?}");
            }
        }
    }

    #[test]
    fn swing_delays_the_off_steps() {
        let mut snap = click_snapshot(&[0, 1, 2, 3]);
        snap.project.beat.groove = Groove { kind: GrooveKind::Swing16, amount: 1.0 };
        let on = onsets(&render_blocks(snap, 256, 30000));
        assert_eq!(on.len(), 4, "{on:?}");
        assert!((on[1] as i64 - (6000.0 * 1.34) as i64).abs() <= 2, "{on:?}");
        assert!((on[2] as i64 - 12000).abs() <= 1, "{on:?}");
    }

    #[test]
    fn rolls_and_nudge() {
        let mut snap = click_snapshot(&[4]);
        snap.project.beat.lanes[0].steps[0][4].roll = 4;
        snap.project.beat.lanes[0].nudge = -0.5;
        let on = onsets(&render_blocks(snap, 300, 48000));
        // Step 4 starts at 24000; nudged half a step early = 21000; four hits 1500 apart.
        assert_eq!(on.len(), 4, "{on:?}");
        for (i, got) in on.iter().enumerate() {
            assert!((*got as i64 - (21000 + 1500 * i as i64)).abs() <= 1, "{on:?}");
        }
    }

    #[test]
    fn no_doubled_hits_on_block_seams() {
        // At 90 bpm with 256-frame blocks, step boundaries fall exactly on block boundaries,
        // where rounding used to let a hit fire in both blocks.
        let mut snap = click_snapshot(&(0..16).collect::<Vec<_>>());
        snap.project.tempo = 90.0;
        let l = render_blocks(snap, 256, 48000 * 6);
        let on = onsets(&l);
        assert_eq!(on.len(), 36, "{on:?}");
        let first = l[on[0]].abs();
        for &i in &on {
            assert!((l[i].abs() - first).abs() < 0.01, "hit at {i} has level {}, expected {first}", l[i]);
        }
    }

    #[test]
    fn early_hits_are_not_lost() {
        // Nudge and a pushing groove together move a hit more than half a step early.
        let mut snap = click_snapshot(&[2, 6]);
        snap.project.beat.lanes[0].nudge = -0.5;
        snap.project.beat.groove = Groove { kind: GrooveKind::Pushed, amount: 1.0 };
        let on = onsets(&render_blocks(snap, 512, 48000));
        // Steps 2 and 6 at 6000 frames per step, each 0.7 steps early.
        assert_eq!(on.len(), 2, "{on:?}");
        assert!((on[0] as i64 - 7800).abs() <= 2 && (on[1] as i64 - 31800).abs() <= 2, "{on:?}");
    }

    #[test]
    fn bars_follow_the_time_signature() {
        // 7/8 is 14 steps: with step 0 on, hits come every 14 * 6000 frames.
        let mut snap = click_snapshot(&[0, 13]);
        snap.project.beat.sig = TimeSig { num: 7, den: 8 };
        // Steps past the end of the bar are never played.
        snap.project.beat.lanes[0].steps[0][15] = Step::on(127);
        let on = onsets(&render_blocks(snap, 256, 84000 * 2 + 1000));
        assert_eq!(on.len(), 5, "{on:?}");
        for (got, want) in on.iter().zip([0i64, 78000, 84000, 162000, 168000]) {
            assert!((*got as i64 - want).abs() <= 1, "{on:?}");
        }
    }

    #[test]
    fn long_bars_and_pattern_chain() {
        // 5/4 is 20 steps; with the AB chain, pattern B plays in the second bar.
        let mut snap = click_snapshot(&[18]);
        snap.project.beat.sig = TimeSig { num: 5, den: 4 };
        snap.project.beat.chain = Chain::AB;
        snap.project.beat.lanes[0].steps[1][2] = Step::on(127);
        let on = onsets(&render_blocks(snap, 500, 120000 * 2));
        assert_eq!(on.len(), 2, "{on:?}");
        assert!((on[0] as i64 - 108000).abs() <= 1 && (on[1] as i64 - 132000).abs() <= 1, "{on:?}");
    }

    #[test]
    fn midi_mode_plays_notes_but_not_the_pattern() {
        let mut snap = click_snapshot(&[0, 4, 8]);
        snap.project.midi_only = true;
        let shared = EngineShared::new();
        shared.publish(snap);
        let mut e = Engine::new(shared.clone(), 48000.0);
        let (mut l, mut r) = (vec![0f32; 48000], vec![0f32; 48000]);
        let mut pos = 0;
        while pos < l.len() {
            if pos == 1024 {
                e.note_on(0, 1.0, 100);
            }
            let t = Transport { playing: true, tempo: Some(120.0), pos_beats: Some(pos as f64 / 24000.0) };
            e.process(&mut l[pos..pos + 256.min(48000 - pos)], &mut r[pos..pos + 256.min(48000 - pos)], t);
            pos += 256;
        }
        assert_eq!(onsets(&l), vec![1124]);
        assert!(shared.playhead() < 0.0);
        // The plugin's own transport still auditions the pattern while the host is stopped.
        shared.playing.store(true, Ordering::Relaxed);
        let (mut l, mut r) = (vec![0f32; 30000], vec![0f32; 30000]);
        e.process(&mut l, &mut r, Transport { playing: false, tempo: Some(120.0), pos_beats: None });
        assert_eq!(onsets(&l).len(), 2);
    }

    #[test]
    fn old_sixteen_step_state_still_loads() {
        let mut v = serde_json::to_value(Project::default()).unwrap();
        for lane in v["beat"]["lanes"].as_array_mut().unwrap() {
            for pat in lane["steps"].as_array_mut().unwrap() {
                pat.as_array_mut().unwrap().truncate(16);
            }
        }
        v["beat"].as_object_mut().unwrap().remove("sig");
        v.as_object_mut().unwrap().remove("midi_only");
        let p: Project = serde_json::from_value(v).unwrap();
        assert_eq!(p, Project::default());
    }

    #[test]
    fn exports_use_the_bar_length() {
        let mut snap = click_snapshot(&[0, 6]);
        snap.project.beat.sig = TimeSig { num: 6, den: 8 };
        // In MIDI mode an audio export still renders the pattern.
        snap.project.midi_only = true;
        let midi = crate::presets::beat_to_midi(&snap.project);
        assert!(midi.windows(7).any(|w| w == [0xFF, 0x58, 0x04, 6, 3, 24, 8]));
        let (l, _) = render_loop(snap, 48000.0);
        assert_eq!(l.len(), 72000);
        assert_eq!(onsets(&l), vec![0, 36000]);
    }

    #[test]
    fn loop_render_has_exact_length() {
        let (l, r) = render_loop(click_snapshot(&[0, 8]), 48000.0);
        assert_eq!(l.len(), 96000);
        assert_eq!(r.len(), 96000);
    }
}
