//! The spectral remapper.
//!
//! Each frame the spectrum is cut into regions, one around every peak. A region is moved as a
//! whole to where its peak should sound (Laroche and Dolson's peak shifting): the bins are
//! displaced by a whole number of bins and rotated by a phase that advances from frame to frame
//! at exactly the wanted frequency shift. Phase relations inside a region are untouched, and a
//! region that does not need to move passes through bit for bit, so material that is already in
//! tune, and everything outside the working range, is left alone.
//!
//! Low sounds need long frames to be told apart and high ones short frames to stay crisp, so
//! the finer settings split the spectrum into bands with a frame length each; the bands are
//! analysed around the same moment and share what they learn about the notes being played.
//!
//! Where a peak should sound is decided either peak by peak (`Partials`) or note by note
//! (`Notes`): there, fundamentals are found by harmonic summation and every harmonic follows its
//! fundamental, so a note keeps its timbre while it moves.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

use crate::scales::{landings, NoteSet, PitchMap, Target, Timbre, MAX_LANDINGS};

pub const MAX_PEAKS: usize = 1024;
const MAX_CANDIDATES: usize = 32;
const MAX_HARMONICS: usize = 14;
pub const MAX_VOICES: usize = 16;
/// Bins on either side of a peak that count as the partial itself (the Hann main lobe).
const CORE: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShiftMode {
    Partials,
    Notes,
}

/// What happens in `Notes` mode to peaks that belong to no note.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Residual {
    Keep,
    Snap,
    Mute,
}

#[derive(Clone, Copy, Debug)]
pub struct SpectralParams {
    pub mode: ShiftMode,
    pub map: PitchMap,
    /// The grid's A4 relative to 440 Hz, in semitones.
    pub ref_offset: f32,
    /// Extra offset of everything that is moved, in semitones.
    pub tune: f32,
    /// Shift applied before the map is consulted, in semitones.
    pub transpose: f32,
    /// How much of a sound's distance from its own semitone survives (0..1).
    pub feel: f32,
    /// Sounds closer than this to where they would land are not moved, in semitones.
    pub threshold: f32,
    /// Time constant of the slide from the old pitch to the new, in seconds.
    pub glide: f32,
    /// 0.5 is neutral; above, the noise between partials is removed; below, the partials are.
    pub purify: f32,
    /// 0 keeps every partial; towards 1 only the strongest survive.
    pub focus: f32,
    /// How long a newly appeared partial is left where it is, in seconds.
    pub onset: f32,
    pub residual: Residual,
    pub voices: usize,
    pub lo_hz: f32,
    pub hi_hz: f32,
    /// Remove what lies outside `lo_hz..hi_hz` instead of passing it.
    pub outside_mute: bool,
}

#[derive(Clone, Copy, Default)]
struct Peak {
    bin: usize,
    /// Refined frequency, in bins.
    fbin: f32,
    mag: f32,
    /// The region `lo..hi` of bins that moves with this peak.
    lo: usize,
    hi: usize,
    pitch: f32,
    /// Index of the track in the previous frame this peak continues.
    link: u32,
    desired: f32,
    gain: f32,
    target: f32,
    claimed: bool,
    /// For how many frames this partial has been there.
    age: u32,
    /// The landing partial this peak is sent to, when harmonics are in use.
    land: u16,
    /// A steady partial with the shape of a single sine: the stuff notes are made of. Noise and
    /// attacks are not, and so can never be part of a note.
    tonal: bool,
}

#[derive(Clone, Copy, Default)]
struct Track {
    fbin: f32,
    /// The rotation accumulated so far.
    phase: f32,
    /// The shift in force, in semitones.
    shift: f32,
    /// The note this sound was last sent to (NaN for none).
    target: f32,
    age: u32,
    hold: f32,
    gain: f32,
    used: bool,
}

/// A note found in one band, for the bands above to hang its upper harmonics on.
#[derive(Clone, Copy, Default)]
struct Note {
    hz: f32,
    desired: f32,
    gain: f32,
    target: f32,
    /// Whether it has harmonics, as opposed to being one lone sine.
    harmonic: bool,
}

const NO_LINK: u32 = u32::MAX;
const NO_LAND: u16 = u16::MAX;
/// Peaks are looked for this many bins beyond a band's edges, so that a partial lying across an
/// edge is recognised from both sides.
const GUARD: usize = 3;
const MAX_BANDS: usize = 3;

struct Plan {
    n: usize,
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
    window: Vec<f32>,
}

struct Band {
    plan: usize,
    /// The part of the spectrum this band looks after, in Hz.
    from: f32,
    to: f32,
    count: usize,
    prev: [Vec<Complex32>; 2],
    tracks: Vec<Track>,
    next: Vec<Track>,
    notes: [Note; MAX_VOICES],
    note_count: usize,
}

pub struct Spectral {
    sr: f32,
    plans: Vec<Plan>,
    quality: usize,
    bands: Vec<Band>,
    active: usize,
    /// The longest frame in use, which is also the latency.
    span: usize,
    mask: usize,
    pos: usize,
    input: [Vec<f32>; 2],
    output: [Vec<f32>; 2],
    time: Vec<f32>,
    spec: [Vec<Complex32>; 2],
    out: [Vec<Complex32>; 2],
    mag: Vec<f32>,
    owner: Vec<u16>,
    scratch: Vec<Complex32>,
    peaks: Vec<Peak>,
    order: Vec<(f32, u16)>,
    /// Notes and their harmonics as landing spots, when the map asks for harmonics.
    landing: Vec<(f32, f32)>,
    landing_for: Option<(NoteSet, Timbre)>,
    /// How much sound has lately arrived at each landing partial, and what arrives in the frame
    /// at hand.
    arrived: Vec<f32>,
    arriving: Vec<f32>,
    /// How far the input was open at each moment (0..1); the output is closed to match.
    gate: Vec<f32>,
}

fn rate_factor(sr: f32) -> usize {
    if sr > 100_000.0 {
        4
    } else if sr > 50_000.0 {
        2
    } else {
        1
    }
}

/// The bands of each quality setting: index of the frame length (0 is 1024 samples at 48 kHz,
/// each step doubles it) and the upper edge in Hz.
const PROFILES: [&[(usize, f32)]; 4] = [
    &[(0, f32::MAX)],
    &[(1, f32::MAX)],
    &[(2, 1000.0), (1, 4000.0), (0, f32::MAX)],
    &[(3, 500.0), (2, 2000.0), (1, f32::MAX)],
];

/// The delay of the spectral stage at a quality setting, in samples.
pub fn latency_of(sr: f32, quality: usize) -> usize {
    (1024 << PROFILES[quality.min(3)][0].0) * rate_factor(sr)
}

fn wrap(x: f32) -> f32 {
    x - TAU * (x / TAU).round()
}

impl Spectral {
    pub fn new(sr: f32) -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let plans: Vec<Plan> = (0..4)
            .map(|i| {
                let n = (1024 << i) * rate_factor(sr);
                Plan {
                    n,
                    fwd: planner.plan_fft_forward(n),
                    inv: planner.plan_fft_inverse(n),
                    window: (0..n).map(|i| 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos()).collect(),
                }
            })
            .collect();
        let max = plans.last().unwrap().n;
        let scratch = plans.iter().map(|p| p.fwd.get_scratch_len().max(p.inv.get_scratch_len())).max().unwrap();
        let bins = || vec![Complex32::default(); max / 2 + 1];
        let bands = (0..MAX_BANDS)
            .map(|_| Band {
                plan: 0,
                from: 0.0,
                to: f32::MAX,
                count: 0,
                prev: [bins(), bins()],
                tracks: Vec::with_capacity(MAX_PEAKS),
                next: Vec::with_capacity(MAX_PEAKS),
                notes: [Note::default(); MAX_VOICES],
                note_count: 0,
            })
            .collect();
        let mut s = Self {
            sr,
            plans,
            quality: usize::MAX,
            bands,
            active: 0,
            span: 0,
            mask: max - 1,
            pos: 0,
            input: [vec![0.0; max], vec![0.0; max]],
            output: [vec![0.0; max], vec![0.0; max]],
            time: vec![0.0; max],
            spec: [bins(), bins()],
            out: [bins(), bins()],
            mag: vec![0.0; max / 2 + 1],
            owner: vec![0; max / 2 + 1],
            scratch: vec![Complex32::default(); scratch],
            peaks: Vec::with_capacity(MAX_PEAKS),
            order: Vec::with_capacity(MAX_PEAKS),
            landing: Vec::with_capacity(MAX_LANDINGS),
            landing_for: None,
            arrived: vec![0.0; MAX_LANDINGS],
            arriving: vec![0.0; MAX_LANDINGS],
            gate: vec![1.0; max],
        };
        s.set_quality(2);
        s
    }

    /// Chooses the frame layout and clears everything if it changed.
    pub fn set_quality(&mut self, quality: usize) {
        let quality = quality.min(PROFILES.len() - 1);
        if quality == self.quality {
            return;
        }
        self.quality = quality;
        let profile = PROFILES[quality];
        self.active = profile.len();
        self.span = self.plans[profile[0].0].n;
        // Edges fall on bin centres of every frame length in use.
        let grid = self.sr / self.plans[0].n as f32;
        let mut from = 0.0;
        for (band, &(plan, to)) in self.bands.iter_mut().zip(profile) {
            band.plan = plan;
            band.from = from;
            band.to = if to == f32::MAX { to } else { (to / grid).round() * grid };
            from = band.to;
        }
        self.reset();
    }

    pub fn reset(&mut self) {
        for ch in 0..2 {
            self.input[ch].fill(0.0);
            self.output[ch].fill(0.0);
        }
        for band in self.bands.iter_mut() {
            band.prev[0].fill(Complex32::default());
            band.prev[1].fill(Complex32::default());
            band.tracks.clear();
            band.count = 0;
            band.note_count = 0;
        }
        self.pos = 0;
    }

    /// The delay through `process`, in samples.
    pub fn latency(&self) -> usize {
        self.span
    }

    /// `gate` says for every sample how far the input is open. The signal is analysed as it
    /// is and closed on the way out, in step with its own delay: that is the same as shifting
    /// the gated signal, except that the analysis never has to make sense of an edge.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], gate: &[f32], p: &SpectralParams) {
        let wanted = p.map.harmonic();
        if wanted != self.landing_for {
            self.landing_for = wanted;
            self.landing.clear();
            self.arrived.fill(0.0);
            if let Some((set, timbre)) = wanted {
                let top = 69.0 + 12.0 * (self.sr * 0.45 / 440.0).log2() - p.ref_offset;
                landings(&set, &timbre, top, &mut self.landing);
            }
        }
        for i in 0..l.len() {
            let pos = self.pos;
            self.input[0][pos] = l[i];
            self.input[1][pos] = r[i];
            self.gate[pos] = gate[i];
            l[i] = self.output[0][pos];
            r[i] = self.output[1][pos];
            self.output[0][pos] = 0.0;
            self.output[1][pos] = 0.0;
            self.pos = (pos + 1) & self.mask;
            for b in 0..self.active {
                self.bands[b].count += 1;
                if self.bands[b].count == self.plans[self.bands[b].plan].n / 4 {
                    self.bands[b].count = 0;
                    self.frame(b, p);
                }
            }
        }
    }

    fn frame(&mut self, b: usize, p: &SpectralParams) {
        let plan = &self.plans[self.bands[b].plan];
        let n = plan.n;
        let half = n / 2;
        // Shorter frames sit in the middle of the longest one, so all bands look at the same
        // moment.
        let centre = (self.span - n) / 2;
        let start = self.pos.wrapping_sub(centre + n);
        for ch in 0..2 {
            let (input, w) = (&self.input[ch], &plan.window);
            for i in 0..n {
                self.time[i] = input[start.wrapping_add(i) & self.mask] * w[i];
            }
            let _ = plan.fwd.process_with_scratch(&mut self.time[..n], &mut self.spec[ch][..=half], &mut self.scratch);
        }

        let bin_hz = self.sr / n as f32;
        // The band's own bins, then the part of them inside the working range. The bin on an
        // edge between two bands is shared half and half.
        let band_lo = (self.bands[b].from / bin_hz).round() as usize;
        let band_hi = if self.bands[b].to == f32::MAX { half } else { (self.bands[b].to / bin_hz).round() as usize };
        let klo = ((p.lo_hz / bin_hz).ceil() as usize).clamp(band_lo.max(CORE), band_hi);
        let khi = ((p.hi_hz / bin_hz).floor() as usize + 1).clamp(klo, band_hi + 1).min(half - CORE);
        let share = |k: usize| if (k == band_lo && b > 0) || (k == band_hi && band_hi < half) { 0.5 } else { 1.0 };

        for ch in 0..2 {
            let (spec, out) = (&self.spec[ch], &mut self.out[ch]);
            out[..=half].fill(Complex32::default());
            if !p.outside_mute {
                for k in (band_lo..klo).chain(khi..=band_hi) {
                    out[k] = spec[k] * share(k);
                }
            }
        }

        if klo < khi {
            let (slo, shi) = (klo.saturating_sub(GUARD).max(CORE), (khi + GUARD).min(half - CORE));
            let mut top = 0.0f32;
            for k in slo - CORE..shi + CORE {
                let m = (self.spec[0][k].norm_sqr() + self.spec[1][k].norm_sqr()).sqrt();
                self.mag[k] = m;
                top = top.max(m);
            }
            self.find_peaks(slo, shi, top, n);
            if self.peaks.is_empty() {
                for ch in 0..2 {
                    for k in klo..khi {
                        self.out[ch][k] = self.spec[ch][k] * share(k);
                    }
                }
                self.bands[b].tracks.clear();
                self.bands[b].note_count = 0;
            } else {
                self.measure(b, p, bin_hz);
                self.link(b);
                match p.mode {
                    ShiftMode::Partials => {
                        for i in 0..self.peaks.len() {
                            let pk = self.peaks[i];
                            let prev = self.bands[b].tracks.get(pk.link as usize).map(|t| t.target).filter(|t| !t.is_nan());
                            let (desired, gain, target, land) = plan_one(p, &self.landing, pk.pitch, prev);
                            let pk = &mut self.peaks[i];
                            pk.desired = desired;
                            pk.gain = gain;
                            pk.target = target;
                            pk.land = land;
                        }
                    }
                    ShiftMode::Notes => self.plan_notes(b, p, bin_hz, slo, shi),
                }
                self.impose(p, n, bin_hz, band_lo, band_hi);
                self.apply_focus(p);
                self.render(b, p, n, klo, khi, band_lo, band_hi);
            }
        }

        let plan = &self.plans[self.bands[b].plan];
        // Hann twice at a quarter-frame hop sums to 1.5.
        let norm = 1.0 / (1.5 * n as f32);
        let at = self.pos.wrapping_add(self.span - centre - n);
        for ch in 0..2 {
            self.bands[b].prev[ch][..=half].copy_from_slice(&self.spec[ch][..=half]);
            let out = &mut self.out[ch];
            out[0].im = 0.0;
            out[half].im = 0.0;
            let _ = plan.inv.process_with_scratch(&mut out[..=half], &mut self.time[..n], &mut self.scratch);
            let (output, w, gate) = (&mut self.output[ch], &plan.window, &self.gate);
            for i in 0..n {
                output[at.wrapping_add(i) & self.mask] += self.time[i] * w[i] * norm * gate[start.wrapping_add(i) & self.mask];
            }
        }
    }

    fn find_peaks(&mut self, slo: usize, shi: usize, top: f32, n: usize) {
        self.peaks.clear();
        let m = &self.mag;
        let floor = (top * 1e-4).max(1e-7 * n as f32);
        let mut k = slo;
        while k < shi {
            let v = m[k];
            if v > floor && v > m[k - 1] && v >= m[k + 1] && v >= m[k - 2] && v >= m[k + 2] {
                if self.peaks.len() == MAX_PEAKS {
                    break;
                }
                self.peaks.push(Peak { bin: k, mag: v, link: NO_LINK, land: NO_LAND, ..Default::default() });
                k += CORE;
            } else {
                k += 1;
            }
        }
        // Regions meet at the quietest bin between two peaks.
        let count = self.peaks.len();
        let mut lo = slo;
        for i in 0..count {
            let hi = if i + 1 < count {
                let (a, b) = (self.peaks[i].bin, self.peaks[i + 1].bin);
                let mut best = a + 1;
                for k in a + 1..=b {
                    if m[k] < m[best] {
                        best = k;
                    }
                }
                best
            } else {
                shi
            };
            self.peaks[i].lo = lo;
            self.peaks[i].hi = hi;
            for k in lo..hi {
                self.owner[k] = i as u16;
            }
            lo = hi;
        }
    }

    /// Refines every peak's frequency: from the phase advance since the last frame where the
    /// partial is steady, else from the shape of the peak.
    fn measure(&mut self, b: usize, p: &SpectralParams, bin_hz: f32) {
        let m = &self.mag;
        let prev = &self.bands[b].prev;
        for pk in self.peaks.iter_mut() {
            let k = pk.bin;
            let (a, b, c) = ((m[k - 1] + 1e-20).ln(), (m[k] + 1e-20).ln(), (m[k + 1] + 1e-20).ln());
            let den = a - 2.0 * b + c;
            let delta = if den < -1e-9 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
            let mut fbin = k as f32 + delta;
            let ch = if self.spec[0][k].norm_sqr() >= self.spec[1][k].norm_sqr() { 0 } else { 1 };
            let (now, was) = (self.spec[ch][k], prev[ch][k]);
            if was.norm_sqr() > 0.25 * now.norm_sqr() {
                // The hop is a quarter frame, so bin k advances by k quarter turns per hop.
                let advance = (now * was.conj()).arg() - (k % 4) as f32 * (PI / 2.0);
                let inst = k as f32 + wrap(advance) * (2.0 / PI);
                if (inst - fbin).abs() < 0.6 {
                    fbin = inst;
                }
            }
            pk.fbin = fbin;
            pk.pitch = 69.0 + 12.0 * (fbin * bin_hz / 440.0).log2() - p.ref_offset;
        }
    }

    /// Connects every peak to the peak it continues from the previous frame, if any.
    fn link(&mut self, b: usize) {
        let tracks = &mut self.bands[b].tracks;
        let mut first = 0;
        for pk in self.peaks.iter_mut() {
            let tol = (pk.fbin * 0.03).max(1.2);
            while first < tracks.len() && tracks[first].fbin < pk.fbin - tol {
                first += 1;
            }
            let mut best = NO_LINK;
            let mut dist = tol;
            let mut q = first;
            while q < tracks.len() && tracks[q].fbin <= pk.fbin + tol {
                let d = (tracks[q].fbin - pk.fbin).abs();
                if !tracks[q].used && d <= dist {
                    dist = d;
                    best = q as u32;
                }
                q += 1;
            }
            if best != NO_LINK {
                tracks[best as usize].used = true;
                pk.age = tracks[best as usize].age;
            }
            pk.link = best;
            // A single sine under a Hann window has next to nothing two bins from its peak. One
            // side may be raised by a neighbouring partial.
            let (a, b) = (self.mag[pk.bin - 2], self.mag[pk.bin + 2]);
            pk.tonal = pk.age >= 3 && a.min(b) < 0.2 * pk.mag && a.max(b) < 0.7 * pk.mag;
        }
    }

    /// Finds fundamentals by harmonic summation and makes every harmonic follow its own.
    fn plan_notes(&mut self, b: usize, p: &SpectralParams, bin_hz: f32, slo: usize, shi: usize) {
        for pk in self.peaks.iter_mut() {
            pk.claimed = false;
        }
        // Notes found further down own their harmonics up here as well.
        let mut known = 0;
        for lower in 0..b {
            for v in 0..self.bands[lower].note_count {
                let note = self.bands[lower].notes[v];
                known += 1;
                if !note.harmonic {
                    continue;
                }
                let f0 = note.hz / bin_hz;
                let first = ((slo as f32 / f0).floor() as usize).max(1);
                let last = ((shi as f32 / f0).ceil() as usize).min(64);
                for h in first..=last {
                    if let Some(i) = self.harmonic(f0, h, slo, shi) {
                        let pk = &mut self.peaks[i];
                        pk.claimed = true;
                        pk.desired = note.desired;
                        pk.gain = note.gain;
                        pk.target = note.target;
                        pk.land = NO_LAND;
                    }
                }
            }
        }

        // The strongest free peaks low enough to be a fundamental.
        let limit = 2500.0 / bin_hz;
        self.order.clear();
        for (i, pk) in self.peaks.iter().enumerate() {
            if pk.fbin < limit && !pk.claimed && pk.tonal {
                self.order.push((pk.mag, i as u16));
            }
        }
        if self.order.len() > MAX_CANDIDATES {
            self.order.select_nth_unstable_by(MAX_CANDIDATES, |a, b| b.0.total_cmp(&a.0));
            self.order.truncate(MAX_CANDIDATES);
        }

        let last = self.bands[b].notes;
        let last_count = self.bands[b].note_count;
        let mut notes = [Note::default(); MAX_VOICES];
        let mut found = 0;
        let mut first = 0.0f32;
        let voices = p.voices.clamp(1, MAX_VOICES).saturating_sub(known);
        while found < voices {
            let mut best = (0.0f32, usize::MAX);
            for &(_, ci) in &self.order {
                let c = &self.peaks[ci as usize];
                if c.claimed {
                    continue;
                }
                let mut s = 0.0;
                for h in 1..=MAX_HARMONICS {
                    if let Some(i) = self.harmonic(c.fbin, h, slo, shi) {
                        s += self.peaks[i].mag / (h as f32).sqrt();
                    }
                }
                // A note that was there a moment ago is preferred over a new reading.
                let hz = c.fbin * bin_hz;
                if last[..last_count].iter().any(|n| (12.0 * (hz / n.hz).log2()).abs() < 0.4) {
                    s *= 1.25;
                }
                if s > best.0 {
                    best = (s, ci as usize);
                }
            }
            if best.1 == usize::MAX || best.0 < first * 0.08 {
                break;
            }
            if found == 0 {
                first = best.0;
            }
            let ci = best.1;
            let base = self.peaks[ci].fbin;
            let (mut sum, mut weight) = (0.0, 0.0);
            let mut members = [usize::MAX; MAX_HARMONICS];
            let mut count = 0;
            for h in 1..=MAX_HARMONICS {
                if let Some(i) = self.harmonic(base, h, slo, shi) {
                    members[h - 1] = i;
                    count += 1;
                    let pk = &self.peaks[i];
                    sum += pk.mag * pk.fbin / h as f32;
                    weight += pk.mag;
                }
            }
            // A sine with no or one companion is a note only once it has lasted.
            if count < 3 && self.peaks[ci].age < 6 {
                self.peaks[ci].claimed = true;
                self.peaks[ci].tonal = false;
                continue;
            }
            for &i in members.iter().filter(|&&i| i != usize::MAX) {
                self.peaks[i].claimed = true;
            }
            let f0 = sum / weight;
            let pitch = 69.0 + 12.0 * (f0 * bin_hz / 440.0).log2() - p.ref_offset;
            let prev = self.bands[b].tracks.get(self.peaks[ci].link as usize).map(|t| t.target).filter(|t| !t.is_nan());
            // A whole note goes to a note, not to one of its harmonics.
            let (desired, gain, target, _) = plan_one(p, &[], pitch, prev);
            notes[found] = Note { hz: f0 * bin_hz, desired, gain, target, harmonic: count >= 2 };
            found += 1;
            for &i in members.iter().filter(|&&i| i != usize::MAX) {
                let pk = &mut self.peaks[i];
                pk.desired = desired;
                pk.gain = gain;
                pk.target = target;
                pk.land = NO_LAND;
            }
        }
        self.bands[b].notes = notes;
        self.bands[b].note_count = found;

        for i in 0..self.peaks.len() {
            let pk = self.peaks[i];
            if pk.claimed && pk.tonal {
                continue;
            }
            let (desired, gain, target, land) = match p.residual {
                Residual::Keep => (0.0, 1.0, f32::NAN, NO_LAND),
                Residual::Mute => (0.0, 0.0, f32::NAN, NO_LAND),
                Residual::Snap => {
                    let prev = self.bands[b].tracks.get(pk.link as usize).map(|t| t.target).filter(|t| !t.is_nan());
                    plan_one(p, &self.landing, pk.pitch, prev)
                }
            };
            let pk = &mut self.peaks[i];
            pk.desired = desired;
            pk.gain = gain;
            pk.target = target;
            pk.land = land;
        }
    }

    /// Presses the timbre's levels onto the harmonics. Left alone, a harmonic gets whatever the
    /// sound happens to have near it, which for most sounds is little above the first few. Here
    /// the sound arriving at each harmonic is measured, and its gain moved towards what would
    /// give the harmonic its share of the whole, by as much as the timbre's `force` says.
    fn impose(&mut self, p: &SpectralParams, n: usize, bin_hz: f32, band_lo: usize, band_hi: usize) {
        let force = match p.map.harmonic() {
            Some((_, timbre)) if timbre.force > 0.001 && !self.landing.is_empty() => timbre.force.min(1.0),
            _ => return,
        };
        let count = self.landing.len();
        self.arriving[..count].fill(0.0);
        let scale = 1.0 / (n as f32 * n as f32);
        for pk in &self.peaks {
            if pk.land != NO_LAND && pk.gain > 0.0 {
                self.arriving[pk.land as usize] += pk.mag * pk.mag * scale;
            }
        }
        // Only this band's own harmonics are brought up to date; the others keep what their
        // band last saw.
        let keep = (-(n as f32 / 4.0) / (0.05 * self.sr)).exp();
        let (mut total, mut weights) = (0.0f32, 0.0f32);
        for i in 0..count {
            let bin = 440.0 * ((self.landing[i].0 + p.ref_offset - 69.0) / 12.0).exp2() / bin_hz;
            if bin >= band_lo as f32 && bin < band_hi as f32 {
                self.arrived[i] = (self.arrived[i] * keep + self.arriving[i] * (1.0 - keep)).max(self.arriving[i] * 0.5);
            }
            total += self.arrived[i];
            weights += self.landing[i].1 * self.landing[i].1;
        }
        if total <= 0.0 || weights <= 0.0 {
            return;
        }
        for pk in self.peaks.iter_mut() {
            if pk.land == NO_LAND || pk.gain <= 0.0 {
                continue;
            }
            let (i, weight) = (pk.land as usize, self.landing[pk.land as usize].1);
            // The gain that would give this harmonic its share, within 30 dB either way.
            let share = total * weight * weight / weights;
            let level = (share / self.arrived[i].max(total * 1e-6)).sqrt().clamp(0.03, 30.0);
            pk.gain = weight.powf(1.0 - force) * level.powf(force);
        }
    }

    /// The unclaimed peak sitting at the `h`th harmonic of `f0` (in bins), if there is one.
    fn harmonic(&self, f0: f32, h: usize, slo: usize, shi: usize) -> Option<usize> {
        let t = f0 * h as f32;
        let k = t.round() as usize;
        if k >= shi || k < slo {
            return None;
        }
        let i = self.owner[k] as usize;
        let pk = &self.peaks[i];
        (pk.tonal && !pk.claimed && (pk.fbin - t).abs() <= (t * 0.02).clamp(0.6, (f0 * 0.2).max(0.6))).then_some(i)
    }

    fn apply_focus(&mut self, p: &SpectralParams) {
        let count = self.peaks.len();
        if p.focus < 0.005 || count < 2 {
            return;
        }
        let keep = ((count as f32).powf(1.0 - p.focus).round() as usize).clamp(1, count);
        if keep == count {
            return;
        }
        self.order.clear();
        self.order.extend(self.peaks.iter().map(|pk| (pk.mag, 0)));
        let (_, cut, _) = self.order.select_nth_unstable_by(keep - 1, |a, b| b.0.total_cmp(&a.0));
        let cut = cut.0;
        for pk in self.peaks.iter_mut() {
            if pk.mag < cut {
                pk.gain = 0.0;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render(&mut self, b: usize, p: &SpectralParams, n: usize, klo: usize, khi: usize, band_lo: usize, band_hi: usize) {
        let half = n / 2;
        let hop_s = (n / 4) as f32 / self.sr;
        let glide = if p.glide > 1e-4 { (-hop_s / p.glide).exp() } else { 0.0 };
        let hold = p.onset / hop_s;
        let core_gain = (p.purify * 2.0).min(1.0);
        let skirt_gain = (2.0 - p.purify * 2.0).min(1.0);
        // Above neutral, a partial also has to last a while before it counts as one.
        let settle = 1.0 + ((p.purify - 0.5) * 2.0).max(0.0) * 0.07 / hop_s;
        let fade = 1.0 - (-hop_s / 0.012).exp();

        let band = &mut self.bands[b];
        band.next.clear();
        for pk in &self.peaks {
            let mut t = match band.tracks.get(pk.link as usize) {
                Some(t) => *t,
                // A new sound starts where it is and, if asked to, stays there for a moment.
                None => Track { shift: if glide > 0.0 || hold >= 1.0 { 0.0 } else { pk.desired }, hold, gain: pk.gain, target: f32::NAN, ..Default::default() },
            };
            if t.hold >= 1.0 {
                t.hold -= 1.0;
            } else {
                t.hold = 0.0;
                t.shift = pk.desired + (t.shift - pk.desired) * glide;
            }
            t.gain += (pk.gain - t.gain) * fade;
            t.fbin = pk.fbin;
            t.target = pk.target;
            t.used = false;

            let dbins = pk.fbin * ((t.shift / 12.0).exp2() - 1.0);
            let d = dbins.round();
            // The rotation advances at the exact shift; the displacement is in whole bins, and
            // the half turn per bin of difference centres the correction on the frame.
            t.phase = wrap(t.phase + dbins * (PI / 2.0));
            if dbins == 0.0 {
                // A sound that is where it should be drifts back into phase with the input, so
                // that what is in tune ends up passing exactly and blends cleanly with the dry
                // signal.
                t.phase = if t.phase.abs() < 1e-3 { 0.0 } else { t.phase * 0.8 };
            }
            let theta = t.phase + (dbins - d) * PI;
            let rot = Complex32::from_polar(1.0, theta);
            let stable = ((t.age + 1) as f32 / settle).min(1.0);
            let gain = t.gain * stable;
            t.age += 1;
            band.next.push(t);

            let (lo, hi) = (pk.lo.max(klo), pk.hi.min(khi));
            if gain < 1e-4 || lo >= hi {
                continue;
            }
            let d = d as isize;
            let (core_lo, core_hi) = (pk.bin - CORE, pk.bin + CORE);
            for ch in 0..2 {
                let (spec, out) = (&self.spec[ch], &mut self.out[ch]);
                for k in lo..hi {
                    let to = k as isize + d;
                    if to < 1 || to >= half as isize {
                        continue;
                    }
                    let mut g = gain * if k >= core_lo && k <= core_hi { core_gain } else { skirt_gain };
                    if (k == band_lo && b > 0) || (k == band_hi && band_hi < half) {
                        g *= 0.5;
                    }
                    out[to as usize] += spec[k] * rot * g;
                }
            }
        }
        std::mem::swap(&mut band.tracks, &mut band.next);
    }
}

/// Where one sound at `pitch` should go: the shift in semitones, its gain, and the note it was
/// sent to.
fn plan_one(p: &SpectralParams, landing: &[(f32, f32)], pitch: f32, prev: Option<f32>) -> (f32, f32, f32, u16) {
    let src = pitch + p.transpose;
    let (target, at) = if landing.is_empty() { (p.map.resolve(src, prev), None) } else { p.map.resolve_index(landing, src, prev) };
    let weight = at.map(|i| landing[i].1).unwrap_or(1.0);
    let land = at.map(|i| i as u16).unwrap_or(NO_LAND);
    match target {
        Target::Hold => (0.0, 1.0, f32::NAN, NO_LAND),
        Target::Mute => (0.0, 0.0, f32::NAN, NO_LAND),
        Target::To(dest) => {
            // A few cents are within what can be measured: such a sound counts as in tune, and so
            // passes bit for bit.
            let near = if p.tune == 0.0 { p.threshold.max(0.03) } else { p.threshold };
            if (src - dest).abs() < near {
                (p.transpose, weight, dest, land)
            } else {
                let off = src - src.round();
                (dest + p.feel * off - pitch + p.tune, weight, dest, land)
            }
        }
    }
}
