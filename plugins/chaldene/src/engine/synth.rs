//! Frame synthesis. A voice is a sum of sine partials and shaped noise, rendered one overlapping
//! frame at a time by writing each partial's window transform straight into a spectrum and
//! running a single inverse FFT for both channels. Sines come out exact at any pitch, which is
//! what makes the repitching clean.

use std::f32::consts::TAU;
use std::sync::Arc;

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};

use crate::analysis::embed::{Atlas, NUM_LAYERS};
use crate::analysis::{BANDS_PER_OCT, BAND_F0, MAX_PEAKS, NUM_BANDS};

/// Blackman-Harris coefficients; with a hop of a quarter frame the windows sum to a constant.
const BH: [f32; 4] = [0.35875, 0.48829, 0.14128, 0.01168];
const LOBE: usize = 9;
const LOBE_ROWS: usize = 129;
const GUARD: usize = 3;
/// Upper bound on frames blended by one voice (neighbours plus their twins in other layers).
pub const MAX_SEL: usize = 96;
/// Rough budget of partials rendered per voice and frame.
const PARTIAL_BUDGET: usize = 560;

#[derive(Clone, Copy, Default)]
pub struct Sel {
    pub pt: u32,
    pub w: f32,
}

/// Everything about the sound that is the same for all partials of one frame.
#[derive(Clone, Copy)]
pub struct Tone {
    /// Pitch ratio relative to playing the sample at its root.
    pub ratio: f32,
    /// Voice time at the centre of the frame, in seconds.
    pub time: f32,
    pub stretch: f32,
    pub tilt: f32,
    pub bloom: f32,
    pub texture: f32,
    pub flutter: f32,
    pub width: f32,
    pub lofi: bool,
    /// Per layer: gain (0 = off) and root note.
    pub layer_gain: [f32; NUM_LAYERS],
    pub layer_root: [f32; NUM_LAYERS],
}

/// Lofi plays the sample as if it had been recorded at 12 kHz and is being read back without
/// smoothing: nothing above 6 kHz survives except as aliasing, and every partial drags a mirror
/// image along that follows the pitch.
const LOFI_NYQUIST: f32 = 6000.0;
const BUCKETS: usize = 4096;
const BUCKET_HZ: f32 = 6.0;

/// Running phases of a voice's partials. Partials are not tracked individually: each one looks
/// up its phase by frequency (as it would sound at middle C), so the same partial found in the
/// next frame, or in a neighbouring frame of the blend, carries on in phase. A partial that
/// has wandered into a new slot picks up the phase of the slot it most likely came from.
pub struct PhaseBank {
    phase: Vec<f32>,
    freq: Vec<f32>,
    fref: Vec<f32>,
    stamp: Vec<u32>,
    hop: u32,
    seed: u32,
}

impl PhaseBank {
    pub fn new() -> Self {
        Self { phase: vec![0.0; BUCKETS], freq: vec![0.0; BUCKETS], fref: vec![0.0; BUCKETS], stamp: vec![0; BUCKETS], hop: 2, seed: 1 }
    }

    pub fn reset(&mut self, seed: u32) {
        self.stamp.fill(0);
        self.hop = 2;
        self.seed = seed;
    }

    /// Phase (in cycles) of a partial for the current frame.
    #[inline]
    fn advance(&mut self, f_ref: f32, f_out: f32, cycles_per_hz: f32, track: bool) -> f32 {
        let b = ((f_ref / BUCKET_HZ) as usize).min(BUCKETS - 1);
        let now = self.hop;
        if self.stamp[b] == now && (self.fref[b] - f_ref).abs() < BUCKET_HZ {
            return self.phase[b];
        }
        // Either the same partial already placed by another frame of this blend (then the two
        // must stay in phase), or the partial as it was one frame ago (then it carries on).
        let tol_same = (f_ref * 0.004).max(3.0);
        let tol_track = (f_ref * 0.02).max(8.0);
        let reach = if track { ((tol_track / BUCKET_HZ) as usize + 1).min(16) } else { 0 };
        let (mut same, mut same_d) = (usize::MAX, tol_same);
        let (mut prev, mut prev_d) = (usize::MAX, tol_track);
        for nb in b.saturating_sub(reach)..=(b + reach).min(BUCKETS - 1) {
            let d = (self.fref[nb] - f_ref).abs();
            if self.stamp[nb] == now {
                if d < same_d {
                    same = nb;
                    same_d = d;
                }
            } else if self.stamp[nb] == now - 1 && d < prev_d {
                prev = nb;
                prev_d = d;
            }
        }
        let ph = if same != usize::MAX {
            self.phase[same]
        } else if prev != usize::MAX {
            let x = self.phase[prev] + 0.5 * (self.freq[prev] + f_out) * cycles_per_hz;
            x - x.floor()
        } else {
            (hash(b as u32 ^ self.seed) & 0xffff) as f32 / 65536.0
        };
        if self.stamp[b] != now {
            self.phase[b] = ph;
            self.freq[b] = f_out;
            self.fref[b] = f_ref;
            self.stamp[b] = now;
        }
        ph
    }
}

impl Default for PhaseBank {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Synth {
    pub n: usize,
    pub hop: usize,
    sr: f32,
    ifft: Arc<dyn Fft<f32>>,
    lobes: Vec<[f32; LOBE]>,
    noise_norm: f32,
    log2_bin: Vec<f32>,
    unit: Vec<Complex32>,
    xl: Vec<Complex32>,
    xr: Vec<Complex32>,
    nl: Vec<Complex32>,
    nr: Vec<Complex32>,
    mag_l: Vec<f32>,
    mag_r: Vec<f32>,
    z: Vec<Complex32>,
    scratch: Vec<Complex32>,
    band_l: [[f32; NUM_BANDS]; NUM_LAYERS],
    band_r: [[f32; NUM_BANDS]; NUM_LAYERS],
    rng: u32,
}

/// A sine for slow modulation, argument in cycles. Good to a tenth of a percent.
#[inline]
fn lfo_sin(x: f32) -> f32 {
    let p = x - x.floor() - 0.5;
    let y = -16.0 * p * (0.5 - p.abs());
    0.225 * (y * y.abs() - y) + y
}

#[inline]
fn hash(mut v: u32) -> u32 {
    v = v.wrapping_mul(0x9E3779B1) ^ 0x85EBCA6B;
    v ^= v >> 15;
    v = v.wrapping_mul(0x2C1B3C6D);
    v ^= v >> 12;
    v
}

impl Synth {
    pub fn new(sr: f32) -> Self {
        let n: usize = if sr > 60_000.0 { 4096 } else { 2048 };
        let hop = n / 4;
        let half = n / 2;
        // Transform of the (centred, overlap-normalised) window at fractional bin offsets.
        let dirichlet = |x: f64| -> f64 {
            let den = (std::f64::consts::PI * x / n as f64).sin();
            if den.abs() < 1e-12 {
                n as f64
            } else {
                (std::f64::consts::PI * x).sin() / den
            }
        };
        let wt = |x: f64| -> f64 {
            let mut s = BH[0] as f64 * dirichlet(x);
            for m in 1..4 {
                s += 0.5 * BH[m] as f64 * (dirichlet(x - m as f64) + dirichlet(x + m as f64));
            }
            s / (4.0 * BH[0] as f64) / (2.0 * n as f64)
        };
        let mut lobes = vec![[0f32; LOBE]; LOBE_ROWS];
        for (r, row) in lobes.iter_mut().enumerate() {
            let d = r as f64 / (LOBE_ROWS - 1) as f64 - 0.5;
            for (m, v) in row.iter_mut().enumerate() {
                *v = wt(m as f64 - 4.0 - d) as f32;
            }
        }
        let mut sum_w2 = 0f64;
        for i in 0..n {
            let mut w = 0f64;
            for m in 0..4 {
                let sign = if m % 2 == 0 { 1.0 } else { -1.0 };
                w += sign * BH[m] as f64 * (std::f64::consts::TAU * m as f64 * i as f64 / n as f64).cos();
            }
            w /= 4.0 * BH[0] as f64;
            sum_w2 += w * w;
        }
        let noise_norm = 1.0 / ((n as f64 * sum_w2 / hop as f64).sqrt() as f32);
        let bin_hz = sr / n as f32;
        let mut seed = 0x1234_5677u32;
        let unit = (0..4096)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let a = seed as f32 / u32::MAX as f32 * TAU;
                Complex32::new(a.cos(), a.sin())
            })
            .collect();
        Self {
            n,
            hop,
            sr,
            ifft: FftPlanner::<f32>::new().plan_fft_inverse(n),
            lobes,
            noise_norm,
            log2_bin: (0..=half).map(|j| (j.max(1) as f32 * bin_hz).log2()).collect(),
            unit,
            xl: vec![Complex32::default(); half + 1],
            xr: vec![Complex32::default(); half + 1],
            nl: vec![Complex32::default(); half + 1 + 2 * GUARD],
            nr: vec![Complex32::default(); half + 1 + 2 * GUARD],
            mag_l: vec![0.0; half + 1],
            mag_r: vec![0.0; half + 1],
            z: vec![Complex32::default(); n],
            scratch: vec![Complex32::default(); n],
            band_l: [[0.0; NUM_BANDS]; NUM_LAYERS],
            band_r: [[0.0; NUM_BANDS]; NUM_LAYERS],
            rng: 0x9E37_79B9,
        }
    }

    #[inline]
    fn next_rand(&mut self) -> u32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng
    }

    /// Renders one windowed frame of `n` samples for both channels. The result is in
    /// `self.frame()`: left in the real part, right in the imaginary part.
    pub fn render(&mut self, atlas: &Atlas, sel: &[Sel], tone: &Tone, bank: &mut PhaseBank) {
        bank.hop = bank.hop.wrapping_add(1).max(2);
        let cycles_per_hz = self.hop as f32 / self.sr;
        let n = self.n;
        let half = n / 2;
        let bins_per_hz = n as f32 / self.sr;
        for c in self.xl.iter_mut().chain(self.xr.iter_mut()) {
            *c = Complex32::default();
        }
        for l in 0..NUM_LAYERS {
            self.band_l[l] = [0.0; NUM_BANDS];
            self.band_r[l] = [0.0; NUM_BANDS];
        }
        let per_frame = (PARTIAL_BUDGET / sel.len().max(1)).clamp(8, MAX_PEAKS);
        let t = tone.texture.clamp(0.0, 1.0);
        let partial_gain = if t <= 0.5 { 1.0 } else { ((t - 0.5) * std::f32::consts::PI).cos() };
        let noise_gain = if t <= 0.5 { (2.0 * t) * (2.0 * t) } else { 1.0 + (t - 0.5) * 3.0 };
        let dev = tone.flutter * tone.flutter * 0.0175;
        let tilt_oct = tone.tilt; // 6 dB per octave at full scale
        // Brightening lifts a lot of energy; take some of it back overall.
        let tilt_trim = if tilt_oct > 0.0 { 2f32.powf(-1.3 * tilt_oct) } else { 1.0 };
        let mut layer_ratio = [0f32; NUM_LAYERS];
        let mut layer_c = [0f32; NUM_LAYERS];
        let mut layer_root_hz = [1f32; NUM_LAYERS];
        for l in 0..NUM_LAYERS {
            layer_c[l] = 2f32.powf((60.0 - tone.layer_root[l]) / 12.0);
            layer_ratio[l] = tone.ratio * layer_c[l];
            layer_root_hz[l] = 440.0 * 2f32.powf((tone.layer_root[l] - 69.0) / 12.0);
        }
        let nyq_bin = half as f32 - 1.0;

        for s in sel {
            let (li, fi) = atlas.frame_of(s.pt);
            let Some(layer) = atlas.layers[li].as_ref() else { continue };
            let g = s.w * tone.layer_gain[li];
            if g <= 1e-6 {
                continue;
            }
            // Noise: accumulate band powers per layer, they are shaped per bin further down.
            let nb = fi * NUM_BANDS;
            let bands = if tone.lofi { ((LOFI_NYQUIST / BAND_F0).log2() * BANDS_PER_OCT) as usize } else { NUM_BANDS };
            for b in 0..bands.min(NUM_BANDS) {
                let (a, c) = (layer.noise_l[nb + b] * g, layer.noise_r[nb + b] * g);
                self.band_l[li][b] += a * a;
                self.band_r[li][b] += c * c;
            }
            if partial_gain <= 1e-4 {
                continue;
            }
            let base = fi * MAX_PEAKS;
            let np = (layer.n_peaks[fi] as usize).min(per_frame);
            if np == 0 {
                continue;
            }
            let a_max = (layer.amp_l[base].powi(2) + layer.amp_r[base].powi(2)).sqrt().max(1e-12);
            let root_hz = layer_root_hz[li];
            let ratio = layer_ratio[li];
            let c_l = layer_c[li];
            for p in 0..np {
                let mut f = layer.freq[base + p];
                if tone.lofi {
                    if f > 2.0 * LOFI_NYQUIST {
                        continue;
                    }
                    if f > LOFI_NYQUIST {
                        f = 2.0 * LOFI_NYQUIST - f;
                    }
                }
                let (mut al, mut ar) = (layer.amp_l[base + p], layer.amp_r[base + p]);
                let mut f_out = ratio * f;
                if tone.stretch != 0.0 {
                    // Partials move apart (or together) the further they are from the root.
                    f_out *= 2f32.powf(tone.stretch * 0.17 * (f / root_hz).log2().clamp(-2.0, 6.0));
                }
                let f_ref = f * c_l;
                let mut r_shift = 0f32;
                if dev > 0.0 {
                    // Every partial wavers at its own pace; keyed by frequency so that it stays
                    // the same partial from frame to frame.
                    let hk = hash((f_ref / BUCKET_HZ) as u32 ^ 0x5bd1e995);
                    let rate = 0.4 + 2.6 * (hk & 0xffff) as f32 / 65535.0;
                    let ph = (hk >> 16) as f32 / 65535.0;
                    f_out += f_out * dev * lfo_sin(rate * tone.time + ph);
                    r_shift = tone.flutter * 0.22 * lfo_sin(rate * 0.37 * tone.time + ph * 3.0);
                }
                let bin = f_out * bins_per_hz;
                if !(bin > 0.6 && bin < nyq_bin) {
                    continue;
                }
                let mut gain = g * partial_gain;
                if tilt_oct != 0.0 {
                    gain *= tilt_trim * 2f32.powf((tilt_oct * (f_out / 640.0).log2()).clamp(-8.0, 4.0));
                }
                if tone.bloom != 0.0 {
                    let a = (al * al + ar * ar).sqrt().max(1e-12);
                    if tone.bloom > 0.0 {
                        let target = a_max * (root_hz / f).min(1.0);
                        gain *= (target / a).powf(0.6 * tone.bloom).min(8.0) * (1.0 - 0.4 * tone.bloom);
                    } else {
                        let b = -tone.bloom;
                        let even = 0.5 + 0.5 * (std::f32::consts::PI * f / root_hz).cos();
                        gain *= (a / a_max).powf(0.8 * b) * (1.0 - 0.85 * b * even);
                    }
                }
                if tone.width != 1.0 {
                    let m = 0.5 * (al + ar);
                    let sd = 0.5 * (al - ar) * tone.width;
                    al = (m + sd).max(0.0);
                    ar = (m - sd).max(0.0);
                }
                al *= gain;
                ar *= gain;
                // In lofi the strongest partials also sound at their mirror image above the
                // (transposed) half sample rate, as loud as an unsmoothed read-out would make it.
                let images = if tone.lofi && p < 14 { 2 } else { 1 };
                for image in 0..images {
                    let (bin, f_ref, f_out, level) = if image == 0 {
                        (bin, f_ref, f_out, 1.0)
                    } else {
                        let k = (2.0 * LOFI_NYQUIST - f) / f;
                        (bin * k, f_ref * k + 2.0, f_out * k, 1.0 / k)
                    };
                    if !(bin > 0.6 && bin < nyq_bin) {
                        continue;
                    }
                    let j0 = bin.round();
                    let row = (((bin - j0) + 0.5) * (LOBE_ROWS - 1) as f32) as usize;
                    let lobe = &self.lobes[row.min(LOBE_ROWS - 1)];
                    let frac = bank.advance(f_ref, f_out, cycles_per_hz, !tone.lofi);
                    let (sn, cs) = (TAU * frac).sin_cos();
                    let (snr, csr) = if r_shift != 0.0 { (TAU * (frac + r_shift)).sin_cos() } else { (sn, cs) };
                    let (al, ar) = (al * level, ar * level);
                    let j0 = j0 as isize - 4;
                    for m in 0..LOBE {
                        let j = j0 + m as isize;
                        let v = lobe[m];
                        let (jj, conj) = if j < 0 {
                            ((-j) as usize, -1.0)
                        } else if j as usize > half {
                            (n - j as usize, -1.0)
                        } else {
                            (j as usize, 1.0)
                        };
                        self.xl[jj].re += v * al * cs;
                        self.xl[jj].im += conj * v * al * sn;
                        self.xr[jj].re += v * ar * csr;
                        self.xr[jj].im += conj * v * ar * snr;
                    }
                }
            }
        }

        // --- noise ---
        let mut any_noise = false;
        if noise_gain > 1e-4 {
            for j in 0..=half {
                self.mag_l[j] = 0.0;
                self.mag_r[j] = 0.0;
            }
            for li in 0..NUM_LAYERS {
                if tone.layer_gain[li] <= 1e-6 || atlas.layers[li].is_none() {
                    continue;
                }
                let total: f32 = self.band_l[li].iter().chain(self.band_r[li].iter()).sum();
                if total <= 1e-18 {
                    continue;
                }
                any_noise = true;
                let shift = layer_ratio[li].max(1e-6).log2();
                if tilt_oct != 0.0 {
                    for b in 0..NUM_BANDS {
                        let fc = BAND_F0 * 2f32.powf((b as f32 + 0.5) / BANDS_PER_OCT) * layer_ratio[li];
                        let tg = tilt_trim * 2f32.powf((tilt_oct * (fc / 640.0).log2()).clamp(-8.0, 4.0));
                        self.band_l[li][b] *= tg * tg;
                        self.band_r[li][b] *= tg * tg;
                    }
                }
                let off = shift + BAND_F0.log2();
                for j in 1..half {
                    let pos = (self.log2_bin[j] - off) * BANDS_PER_OCT - 0.5;
                    if pos <= -1.0 || pos >= NUM_BANDS as f32 {
                        continue;
                    }
                    let i0 = pos.floor();
                    let fr = pos - i0;
                    let a = (i0 as isize).clamp(0, NUM_BANDS as isize - 1) as usize;
                    let b = (i0 as isize + 1).clamp(0, NUM_BANDS as isize - 1) as usize;
                    let edge = if pos < 0.0 { fr } else if pos > NUM_BANDS as f32 - 1.0 { 1.0 - fr } else { 1.0 };
                    self.mag_l[j] += (self.band_l[li][a] * (1.0 - fr) + self.band_l[li][b] * fr) * edge;
                    self.mag_r[j] += (self.band_r[li][a] * (1.0 - fr) + self.band_r[li][b] * fr) * edge;
                }
            }
        }
        if any_noise {
            let k = self.noise_norm * noise_gain;
            // Stereo samples get independent noise per side, scaled by the width control.
            let stereo = atlas.layers.iter().flatten().any(|l| l.stereo);
            let decor = if stereo { (tone.width * 0.8).min(1.0) } else { (tone.flutter * 0.6).min(1.0) };
            let (dc, ds) = ((decor * std::f32::consts::FRAC_PI_2).cos(), (decor * std::f32::consts::FRAC_PI_2).sin());
            for j in 0..=half {
                let r = self.next_rand();
                let u = self.unit[(r & 4095) as usize];
                let v = self.unit[((r >> 12) & 4095) as usize];
                self.nl[j + GUARD] = u * (self.mag_l[j].sqrt() * k);
                self.nr[j + GUARD] = (u * dc + v * ds) * (self.mag_r[j].sqrt() * k);
            }
            for g in 1..=GUARD {
                self.nl[GUARD - g] = self.nl[GUARD + g].conj();
                self.nr[GUARD - g] = self.nr[GUARD + g].conj();
                self.nl[GUARD + half + g] = self.nl[GUARD + half - g].conj();
                self.nr[GUARD + half + g] = self.nr[GUARD + half - g].conj();
            }
            // Windowing is a short convolution on this side of the transform.
            let c = [BH[0] / (4.0 * BH[0]), 0.5 * BH[1] / (4.0 * BH[0]), 0.5 * BH[2] / (4.0 * BH[0]), 0.5 * BH[3] / (4.0 * BH[0])];
            for j in 0..=half {
                let q = j + GUARD;
                // The two end bins are doubled when the spectrum is packed (right for partials,
                // whose mirror image lands there too); the noise is already complete.
                let e = if j == 0 || j == half { 0.5 } else { 1.0 };
                self.xl[j] += (self.nl[q] * c[0]
                    + (self.nl[q - 1] + self.nl[q + 1]) * c[1]
                    + (self.nl[q - 2] + self.nl[q + 2]) * c[2]
                    + (self.nl[q - 3] + self.nl[q + 3]) * c[3])
                    * e;
                self.xr[j] += (self.nr[q] * c[0]
                    + (self.nr[q - 1] + self.nr[q + 1]) * c[1]
                    + (self.nr[q - 2] + self.nr[q + 2]) * c[2]
                    + (self.nr[q - 3] + self.nr[q + 3]) * c[3])
                    * e;
            }
        }

        // --- both channels through one complex transform ---
        self.z[0] = Complex32::new(2.0 * self.xl[0].re, 2.0 * self.xr[0].re);
        self.z[half] = Complex32::new(2.0 * self.xl[half].re, 2.0 * self.xr[half].re);
        if half % 2 == 1 {
            self.z[half] = -self.z[half];
        }
        for k in 1..half {
            let s = if k % 2 == 0 { 1.0 } else { -1.0 };
            let (a, b) = (self.xl[k], self.xr[k]);
            self.z[k] = Complex32::new(s * (a.re - b.im), s * (a.im + b.re));
            self.z[n - k] = Complex32::new(s * (a.re + b.im), s * (b.re - a.im));
        }
        self.ifft.process_with_scratch(&mut self.z, &mut self.scratch);
    }

    #[inline]
    pub fn frame(&self) -> &[Complex32] {
        &self.z
    }
}
