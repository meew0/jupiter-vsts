//! Sample analysis: every short slice of a sample is reduced to a set of partials (sine
//! components with a frequency and a stereo amplitude) plus a coarse noise envelope. That is what
//! the synth engine freezes, blends and repitches.

pub mod decode;
pub mod embed;

use std::f32::consts::PI;
use std::path::Path;
use std::sync::Arc;

use rayon::prelude::*;
use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};

pub use decode::SampleData;

/// Partials kept per frame, strongest first.
pub const MAX_PEAKS: usize = 96;
/// Noise envelope bands, log-spaced from `BAND_F0` upwards over nine octaves.
pub const NUM_BANDS: usize = 45;
pub const BAND_F0: f32 = 40.0;
pub const BANDS_PER_OCT: f32 = NUM_BANDS as f32 / 9.0;
const SHAPE_BANDS: usize = 36;
pub const FEAT_DIM: usize = SHAPE_BANDS + 12 + 2;
pub const WAVE_COLS: usize = 512;
pub const MAX_SECONDS: f32 = 120.0;
pub const DEFAULT_ROOT: f32 = 60.0;

/// An analysed sample.
pub struct Layer {
    pub path: String,
    pub name: String,
    pub sr: f32,
    pub hop: usize,
    pub n_frames: usize,
    pub duration: f32,
    pub stereo: bool,
    /// `n_frames * MAX_PEAKS`: partial frequencies in Hz (unused entries are 0).
    pub freq: Vec<f32>,
    pub amp_l: Vec<f32>,
    pub amp_r: Vec<f32>,
    pub n_peaks: Vec<u16>,
    /// `n_frames * NUM_BANDS`: noise level per band (RMS per sample, as if the band were white).
    pub noise_l: Vec<f32>,
    pub noise_r: Vec<f32>,
    /// Per frame loudness 0..1 (relative to the loudest frame, on a dB scale).
    pub loud: Vec<f32>,
    /// Per frame brightness 0..1.
    pub bright: Vec<f32>,
    /// Position of each frame in the file, in seconds (silent frames are dropped).
    pub time: Vec<f32>,
    /// `n_frames * FEAT_DIM` descriptors used to lay out the map.
    pub feat: Vec<f32>,
    /// (min, max) overview of the waveform.
    pub wave: Vec<(f32, f32)>,
    /// The sample itself, for auditioning it as it is.
    pub audio_l: Vec<f32>,
    pub audio_r: Vec<f32>,
    /// Detected pitch as a fractional MIDI note, when the sample is clearly pitched.
    pub detected_root: Option<f32>,
}

struct FrameOut {
    freq: Vec<f32>,
    al: Vec<f32>,
    ar: Vec<f32>,
    noise_l: [f32; NUM_BANDS],
    noise_r: [f32; NUM_BANDS],
    rms: f32,
    bright: f32,
    feat: [f32; FEAT_DIM],
    f0: Option<f32>,
}

struct Scratch {
    fft: Arc<dyn Fft<f32>>,
    ifft: Arc<dyn Fft<f32>>,
    l: Vec<Complex32>,
    r: Vec<Complex32>,
    acf: Vec<Complex32>,
    tmp: Vec<Complex32>,
    s: Vec<f32>,
    mask: Vec<bool>,
    cand: Vec<(f32, f32, usize)>,
}

pub fn load(path: &Path) -> Result<Layer, String> {
    let data = decode::decode_file(path, MAX_SECONDS).map_err(|e| e.to_string())?;
    let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    Ok(analyse(&data, &path.to_string_lossy(), &name))
}

pub fn analyse(data: &SampleData, path: &str, name: &str) -> Layer {
    let sr = data.sample_rate.max(1000.0);
    let n = data.frames();
    let na: usize = if sr > 50_000.0 { 8192 } else { 4096 };
    let hop = (n / 1500).clamp(256, na);
    let total = n / hop + 1;
    let half = na / 2;
    let window: Vec<f32> = (0..na).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / na as f32).cos()).collect();
    let sw: f32 = window.iter().sum();
    let sw2: f32 = window.iter().map(|w| w * w).sum();

    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(na);
    let ifft = planner.plan_fft_inverse(na);
    // Autocorrelation of the window, to undo its taper in the pitch detector.
    let mut wac: Vec<Complex32> = window.iter().map(|&w| Complex32::new(w, 0.0)).collect();
    fft.process(&mut wac);
    for c in wac.iter_mut() {
        *c = Complex32::new(c.norm_sqr(), 0.0);
    }
    ifft.process(&mut wac);
    let wac: Vec<f32> = wac.iter().map(|c| (c.re / wac[0].re).max(1e-3)).collect();

    let frames: Vec<FrameOut> = (0..total)
        .into_par_iter()
        .map_init(
            || Scratch {
                fft: fft.clone(),
                ifft: ifft.clone(),
                l: vec![Complex32::default(); na],
                r: vec![Complex32::default(); na],
                acf: vec![Complex32::default(); na],
                tmp: vec![Complex32::default(); na],
                s: vec![0.0; half + 1],
                mask: vec![false; half + 1],
                cand: Vec::with_capacity(512),
            },
            |sc, fi| {
                let centre = (fi * hop) as isize;
                for i in 0..na {
                    let p = centre + i as isize - half as isize;
                    let (a, b) = if p >= 0 && (p as usize) < n { (data.l[p as usize], data.r[p as usize]) } else { (0.0, 0.0) };
                    sc.l[i] = Complex32::new(a * window[i], 0.0);
                    sc.r[i] = Complex32::new(b * window[i], 0.0);
                }
                analyse_frame(sc, sr, na, sw, sw2, &wac)
            },
        )
        .collect();

    let peak_rms = frames.iter().fold(0f32, |m, f| m.max(f.rms)).max(1e-9);
    let floor = peak_rms * 10f32.powf(-58.0 / 20.0);
    let keep: Vec<usize> = (0..total).filter(|&i| frames[i].rms > floor).collect();
    // A file of pure silence still gets one frame so the rest of the code has something to hold.
    let keep = if keep.is_empty() { vec![0] } else { keep };
    let nf = keep.len();

    let mut layer = Layer {
        path: path.to_string(),
        name: name.to_string(),
        sr,
        hop,
        n_frames: nf,
        duration: n as f32 / sr,
        stereo: data.l.iter().zip(&data.r).any(|(a, b)| (a - b).abs() > 1e-4),
        freq: vec![0.0; nf * MAX_PEAKS],
        amp_l: vec![0.0; nf * MAX_PEAKS],
        amp_r: vec![0.0; nf * MAX_PEAKS],
        n_peaks: vec![0; nf],
        noise_l: vec![0.0; nf * NUM_BANDS],
        noise_r: vec![0.0; nf * NUM_BANDS],
        loud: vec![0.0; nf],
        bright: vec![0.0; nf],
        time: vec![0.0; nf],
        feat: vec![0.0; nf * FEAT_DIM],
        wave: overview(data),
        audio_l: data.l.clone(),
        audio_r: data.r.clone(),
        detected_root: None,
    };
    for (j, &i) in keep.iter().enumerate() {
        let f = &frames[i];
        let np = f.freq.len();
        layer.freq[j * MAX_PEAKS..j * MAX_PEAKS + np].copy_from_slice(&f.freq);
        layer.amp_l[j * MAX_PEAKS..j * MAX_PEAKS + np].copy_from_slice(&f.al);
        layer.amp_r[j * MAX_PEAKS..j * MAX_PEAKS + np].copy_from_slice(&f.ar);
        layer.n_peaks[j] = np as u16;
        layer.noise_l[j * NUM_BANDS..(j + 1) * NUM_BANDS].copy_from_slice(&f.noise_l);
        layer.noise_r[j * NUM_BANDS..(j + 1) * NUM_BANDS].copy_from_slice(&f.noise_r);
        layer.loud[j] = ((20.0 * (f.rms / peak_rms).log10() + 58.0) / 58.0).clamp(0.0, 1.0);
        layer.bright[j] = f.bright;
        layer.time[j] = (i * hop) as f32 / sr;
        layer.feat[j * FEAT_DIM..(j + 1) * FEAT_DIM].copy_from_slice(&f.feat);
        // The last descriptor is loudness, which is only known relative to the whole file.
        layer.feat[j * FEAT_DIM + FEAT_DIM - 1] = layer.loud[j] * 0.8;
    }

    // Root note: loudness-weighted median of the per-frame pitch estimates.
    let mut voiced: Vec<(f32, f32)> = Vec::new();
    let mut total_w = 0.0;
    for &i in &keep {
        let f = &frames[i];
        total_w += f.rms;
        if let Some(f0) = f.f0 {
            voiced.push((69.0 + 12.0 * (f0 / 440.0).log2(), f.rms));
        }
    }
    let voiced_w: f32 = voiced.iter().map(|v| v.1).sum();
    if voiced_w > 0.35 * total_w && !voiced.is_empty() {
        voiced.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut acc = 0.0;
        for v in &voiced {
            acc += v.1;
            if acc >= voiced_w * 0.5 {
                layer.detected_root = Some(v.0.clamp(12.0, 108.0));
                break;
            }
        }
    }
    layer
}

fn analyse_frame(sc: &mut Scratch, sr: f32, na: usize, sw: f32, sw2: f32, wac: &[f32]) -> FrameOut {
    let half = na / 2;
    let bin_hz = sr / na as f32;
    let energy: f32 = sc.l.iter().chain(sc.r.iter()).map(|c| c.re * c.re).sum();
    let rms = (energy / (2.0 * sw2)).sqrt();
    sc.fft.process_with_scratch(&mut sc.l, &mut sc.tmp);
    sc.fft.process_with_scratch(&mut sc.r, &mut sc.tmp);
    let mut smax = 0f32;
    for k in 0..=half {
        let p = sc.l[k].norm_sqr() + sc.r[k].norm_sqr();
        sc.s[k] = p.sqrt();
        smax = smax.max(sc.s[k]);
        sc.mask[k] = false;
    }
    let s = &sc.s;

    // --- partials ---
    sc.cand.clear();
    let thr = (smax * 3e-4).max(1e-7 * sw);
    let kmin = ((25.0 / bin_hz).ceil() as usize).max(2);
    for k in kmin..half.saturating_sub(6) {
        let v = s[k];
        if v < thr || v <= s[k - 1] || v < s[k + 1] || v < s[k - 2] || v < s[k + 2] {
            continue;
        }
        let lo = k.saturating_sub(5);
        let min_l = s[lo..k].iter().fold(f32::MAX, |m, &x| m.min(x));
        let min_r = s[k + 1..k + 6].iter().fold(f32::MAX, |m, &x| m.min(x));
        if v < 3.5 * min_l.max(min_r) {
            continue;
        }
        let (a, b, c) = (s[k - 1].max(1e-20).ln(), v.ln(), s[k + 1].max(1e-20).ln());
        let den = a - 2.0 * b + c;
        let d = if den.abs() > 1e-9 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
        let amp = (b - 0.25 * (a - c) * d).exp() * 2.0 / sw;
        sc.cand.push((amp, (k as f32 + d) * bin_hz, k));
    }
    sc.cand.sort_by(|a, b| b.0.total_cmp(&a.0));
    sc.cand.truncate(MAX_PEAKS);
    let mut out = FrameOut {
        freq: Vec::with_capacity(sc.cand.len()),
        al: Vec::with_capacity(sc.cand.len()),
        ar: Vec::with_capacity(sc.cand.len()),
        noise_l: [0.0; NUM_BANDS],
        noise_r: [0.0; NUM_BANDS],
        rms,
        bright: 0.0,
        feat: [0.0; FEAT_DIM],
        f0: None,
    };
    let mut chroma = [0f32; 12];
    let mut partial_energy = 0.0;
    for &(amp, f, k) in sc.cand.iter() {
        let sl = sc.l[k].norm() / s[k].max(1e-20);
        let sr_ = sc.r[k].norm() / s[k].max(1e-20);
        out.freq.push(f);
        out.al.push(amp * sl);
        out.ar.push(amp * sr_);
        for m in k.saturating_sub(3)..=(k + 3).min(half) {
            sc.mask[m] = true;
        }
        let note = 69.0 + 12.0 * (f / 440.0).log2();
        let pc = note.rem_euclid(12.0);
        let i0 = pc.floor() as usize % 12;
        let fr = pc - pc.floor();
        chroma[i0] += amp * amp * (1.0 - fr);
        chroma[(i0 + 1) % 12] += amp * amp * fr;
        partial_energy += amp * amp * 0.5;
    }

    // --- noise envelope from what is left between the partials ---
    for b in 0..NUM_BANDS {
        let f_lo = BAND_F0 * 2f32.powf(b as f32 / BANDS_PER_OCT);
        let f_hi = BAND_F0 * 2f32.powf((b + 1) as f32 / BANDS_PER_OCT);
        let mut lo = (f_lo / bin_hz).ceil() as usize;
        let mut hi = (f_hi / bin_hz).ceil() as usize;
        if hi <= lo {
            lo = (((f_lo * f_hi).sqrt() / bin_hz).round() as usize).max(1);
            hi = lo + 1;
        }
        if lo > half {
            break;
        }
        hi = hi.min(half + 1);
        let (mut el, mut er, mut cnt) = (0f32, 0f32, 0usize);
        for k in lo..hi {
            if !sc.mask[k] {
                el += sc.l[k].norm_sqr();
                er += sc.r[k].norm_sqr();
                cnt += 1;
            }
        }
        if cnt > 0 {
            out.noise_l[b] = (el / (cnt as f32 * sw2)).sqrt();
            out.noise_r[b] = (er / (cnt as f32 * sw2)).sqrt();
        }
    }

    // --- descriptors for the map ---
    let (mut num, mut den) = (0f32, 0f32);
    for k in 1..=half {
        let p = s[k] * s[k];
        num += p * k as f32 * bin_hz;
        den += p;
    }
    let centroid = if den > 0.0 { num / den } else { 100.0 };
    out.bright = ((centroid.max(1.0) / 120.0).log2() / 6.5).clamp(0.0, 1.0);
    let mut db = [0f32; SHAPE_BANDS];
    let mut db_max = -200f32;
    for b in 0..SHAPE_BANDS {
        let f_lo = BAND_F0 * 2f32.powf(b as f32 / 4.0);
        let f_hi = BAND_F0 * 2f32.powf((b + 1) as f32 / 4.0);
        let lo = ((f_lo / bin_hz).floor() as usize).max(1);
        let hi = ((f_hi / bin_hz).ceil() as usize).max(lo + 1).min(half + 1);
        let mut e = 0f32;
        for k in lo.min(half)..hi {
            e += s[k] * s[k];
        }
        db[b] = 10.0 * (e / sw2 + 1e-14).log10();
        db_max = db_max.max(db[b]);
    }
    for b in 0..SHAPE_BANDS {
        out.feat[b] = ((db[b] - db_max + 50.0) / 50.0).max(0.0);
    }
    let tonal = (partial_energy / (rms * rms + 1e-12)).clamp(0.0, 1.0);
    let cmax = chroma.iter().fold(1e-20f32, |m, &c| m.max(c));
    for i in 0..12 {
        out.feat[SHAPE_BANDS + i] = (chroma[i] / cmax).sqrt() * 0.7 * tonal;
    }
    out.feat[SHAPE_BANDS + 12] = (1.0 - tonal) * 1.2;

    // --- pitch, from the autocorrelation ---
    for k in 0..na {
        let kk = if k <= half { k } else { na - k };
        sc.acf[k] = Complex32::new(s[kk] * s[kk], 0.0);
    }
    sc.ifft.process_with_scratch(&mut sc.acf, &mut sc.tmp);
    let r0 = sc.acf[0].re;
    if r0 > 0.0 && tonal > 0.3 {
        let lag_min = ((sr / 1300.0) as usize).max(2);
        let lag_max = ((sr / 45.0) as usize).min(half * 3 / 4);
        let r = |lag: usize| sc.acf[lag].re / (r0 * wac[lag]);
        let mut start = lag_min;
        while start < lag_max && r(start) > 0.0 && start < lag_min * 4 {
            start += 1;
        }
        let start = if r(lag_min) > 0.0 && start >= lag_min * 4 { lag_min } else { start };
        let mut best = 0f32;
        for lag in start..lag_max {
            best = best.max(r(lag));
        }
        if best > 0.55 {
            for lag in start.max(2)..lag_max {
                let v = r(lag);
                if v >= 0.88 * best && v >= r(lag - 1) && v >= r(lag + 1) {
                    let (a, b, c) = (r(lag - 1), v, r(lag + 1));
                    let den = a - 2.0 * b + c;
                    let d = if den.abs() > 1e-9 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
                    out.f0 = Some(sr / (lag as f32 + d));
                    break;
                }
            }
        }
    }
    out
}

fn overview(data: &SampleData) -> Vec<(f32, f32)> {
    let n = data.frames();
    (0..WAVE_COLS)
        .map(|c| {
            let a = c * n / WAVE_COLS;
            let b = ((c + 1) * n / WAVE_COLS).max(a + 1).min(n);
            let (mut lo, mut hi) = (0f32, 0f32);
            for i in a..b.max(a) {
                let v = 0.5 * (data.l[i] + data.r[i]);
                lo = lo.min(v);
                hi = hi.max(v);
            }
            (lo, hi)
        })
        .collect()
}

/// A small built-in sound, so that a fresh instance has a map to play with: a slowly opening
/// harmonic tone that climbs through a few notes, with breath and a handful of bell strokes.
pub fn first_light() -> Layer {
    let sr = 44100.0f32;
    let n = (sr * 12.0) as usize;
    let mut l = vec![0f32; n];
    let mut r = vec![0f32; n];
    let mut seed = 0x2545f491u32;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32 * 2.0 - 1.0
    };
    let notes = [48.0f32, 55.0, 60.0, 63.0, 67.0, 72.0];
    let seg = n / notes.len();
    let mut lp = 0f32;
    for (ni, note) in notes.iter().enumerate() {
        let f0 = 440.0 * 2f32.powf((note - 69.0) / 12.0);
        for i in 0..seg {
            let t = i as f32 / sr;
            let u = i as f32 / seg as f32;
            let env = (u * 12.0).min(1.0) * ((1.0 - u) * 6.0).min(1.0);
            let open = 0.15 + 0.85 * (u * PI).sin();
            let (mut a, mut b) = (0f32, 0f32);
            for h in 1..=24 {
                let hf = h as f32;
                if f0 * hf > 16000.0 {
                    break;
                }
                let odd = if h % 2 == 1 { 1.0 } else { 0.25 + 0.75 * (ni as f32 / 5.0) };
                let g = odd / hf * (-(hf - 1.0) * (1.0 - open) * 0.5).exp();
                let ph = 2.0 * PI * f0 * hf * t * (1.0 + 0.0004 * hf * (ni as f32 - 2.0));
                let pan = 0.5 + 0.4 * (hf * 1.7 + ni as f32).sin();
                a += g * ph.sin() * (1.0 - pan);
                b += g * (ph + 0.3 * hf).sin() * pan;
            }
            let white = rnd();
            lp += (white - lp) * (0.02 + 0.5 * u * u);
            let breath = lp * 0.25 * u;
            let k = ni * seg + i;
            l[k] = env * (0.5 * a + breath);
            r[k] = env * (0.5 * b + breath * 0.8);
        }
    }
    // Bell strokes with inharmonic partials.
    let bells = [(1.0f32, 79.0f32), (3.2, 84.0), (5.1, 91.0), (7.4, 86.0), (9.3, 96.0), (10.6, 77.0)];
    for (bi, (t0, note)) in bells.iter().enumerate() {
        let f0 = 440.0 * 2f32.powf((note - 69.0) / 12.0);
        let start = (t0 * sr) as usize;
        for i in 0..(sr * 1.4) as usize {
            if start + i >= n {
                break;
            }
            let t = i as f32 / sr;
            let mut v = 0f32;
            for (j, ratio) in [1.0f32, 2.76, 5.4, 8.93].iter().enumerate() {
                v += (2.0 * PI * f0 * ratio * t).sin() * (-t * (3.0 + 2.5 * j as f32)).exp() / (1.0 + j as f32);
            }
            let pan = 0.3 + 0.4 * ((bi * 37 % 10) as f32 / 10.0);
            l[start + i] += 0.22 * v * (1.0 - pan);
            r[start + i] += 0.22 * v * pan;
        }
    }
    let data = SampleData { sample_rate: sr, channels: 2, l, r };
    analyse(&data, "", "first light")
}
