//! Audio feature extraction for one-shot samples.
//!
//! Each sample is summarised by a level-invariant spectro-temporal fingerprint (mel spectra of
//! the attack, body and tail) plus a handful of scalar descriptors. These feed both the 2D map
//! and the similarity search.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};

use super::decode::SampleData;

pub const MEL_BANDS: usize = 24;
pub const SEGMENTS: usize = 3;
pub const MEL_DIM: usize = MEL_BANDS * SEGMENTS;
pub const N_SCALARS: usize = 10;
pub const FEAT_DIM: usize = MEL_DIM + N_SCALARS;

/// Indices into the scalar part of the feature vector.
pub mod scalar {
    pub const LOG_LENGTH: usize = 0;
    pub const LOG_ATTACK: usize = 1;
    pub const TEMPORAL_CENTROID: usize = 2;
    pub const LOG_BRIGHTNESS: usize = 3;
    pub const NOISINESS: usize = 4;
    pub const ZCR: usize = 5;
    pub const LOW_RATIO: usize = 6;
    pub const HIGH_RATIO: usize = 7;
    pub const LOG_MAIN_FREQ: usize = 8;
    pub const DRUMMINESS: usize = 9;
}

#[derive(Clone, Debug)]
pub struct Analysis {
    /// Effective length in seconds (onset to -50 dB).
    pub length: f32,
    /// Dominant frequency in Hz.
    pub main_freq: f32,
    /// Spectral centroid in Hz.
    pub brightness: f32,
    /// Spectral flatness, 0 (tonal) .. 1 (noise).
    pub noisiness: f32,
    /// How much this looks like a percussive one-shot, 0..1.
    pub drumminess: f32,
    /// Attack time in seconds.
    pub attack: f32,
    /// Peak level in dBFS.
    pub peak_db: f32,
    pub feat: Vec<f32>,
}

thread_local! {
    static FFTS: RefCell<(FftPlanner<f32>, HashMap<usize, Arc<dyn Fft<f32>>>)> =
        RefCell::new((FftPlanner::new(), HashMap::new()));
}

fn fft_for(n: usize) -> Arc<dyn Fft<f32>> {
    FFTS.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(f) = c.1.get(&n) {
            return f.clone();
        }
        let f = c.0.plan_fft_forward(n);
        c.1.insert(n, f.clone());
        f
    })
}

fn hz_to_mel(hz: f32) -> f32 {
    2595.0 * (1.0 + hz / 700.0).log10()
}
fn mel_to_hz(mel: f32) -> f32 {
    700.0 * (10f32.powf(mel / 2595.0) - 1.0)
}

/// Triangular mel filterbank as (start_bin, weights) per band.
fn mel_filterbank(sr: f32, n_fft: usize) -> Vec<(usize, Vec<f32>)> {
    let lo = hz_to_mel(40.0);
    let hi = hz_to_mel(16000.0);
    let bins = n_fft / 2 + 1;
    let pts: Vec<f32> = (0..MEL_BANDS + 2)
        .map(|i| mel_to_hz(lo + (hi - lo) * i as f32 / (MEL_BANDS + 1) as f32) * n_fft as f32 / sr)
        .collect();
    (0..MEL_BANDS)
        .map(|b| {
            let (a, c, e) = (pts[b], pts[b + 1], pts[b + 2]);
            let start = (a.floor() as usize).min(bins - 1);
            let end = (e.ceil() as usize).min(bins - 1);
            let mut w = Vec::with_capacity(end - start + 1);
            for k in start..=end {
                let f = k as f32;
                let v = if f <= c { (f - a) / (c - a).max(1e-6) } else { (e - f) / (e - c).max(1e-6) };
                w.push(v.clamp(0.0, 1.0));
            }
            // Very narrow low bands may miss every bin; make sure they see the nearest one.
            if w.iter().all(|&v| v <= 0.0) && c < (bins - 1) as f32 {
                let k = (c.round() as usize).clamp(start, end);
                w[k - start] = 1.0;
            }
            (start, w)
        })
        .collect()
}

pub fn analyze(data: &SampleData) -> Option<Analysis> {
    let sr = data.sample_rate;
    let n = data.frames();
    if n < 32 || sr < 4000.0 {
        return None;
    }
    let mono: Vec<f32> = data.l.iter().zip(&data.r).map(|(a, b)| 0.5 * (a + b)).collect();
    let peak = mono.iter().fold(0f32, |m, v| m.max(v.abs()));
    if peak < 1e-4 {
        return None;
    }

    // --- Onset and envelope -------------------------------------------------------------
    let onset = mono.iter().position(|v| v.abs() > 0.05 * peak).unwrap_or(0);
    let s0 = onset.saturating_sub((0.001 * sr) as usize);
    let hop = ((0.004 * sr) as usize).max(8);
    let env: Vec<f32> = mono[s0..]
        .chunks(hop)
        .map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt())
        .collect();
    let env_peak = env.iter().cloned().fold(0f32, f32::max).max(1e-9);
    let last = env.iter().rposition(|&e| e > env_peak * 0.00316).unwrap_or(0);
    let env = &env[..=last];
    let region_len = ((last + 1) * hop).min(n - s0);
    let length = (region_len as f32 / sr).max(0.002);
    let peak_idx = env.iter().position(|&e| e >= env_peak * 0.999).unwrap_or(0);
    let attack = peak_idx as f32 * hop as f32 / sr;

    let e_total: f32 = env.iter().map(|e| e * e).sum::<f32>().max(1e-12);
    let t_centroid = env.iter().enumerate().map(|(i, e)| i as f32 * e * e).sum::<f32>() / e_total
        / (env.len().max(2) - 1) as f32;

    // Drumminess: fast attack, energy concentrated early, mostly-decaying envelope, not too long.
    let mut rises = 0f32;
    let mut total_var = 1e-9f32;
    for w in env[peak_idx..].windows(2) {
        let d = w[1] - w[0];
        total_var += d.abs();
        if d > 0.0 {
            rises += d;
        }
    }
    let monotone = if env.len() - peak_idx > 2 { 1.0 - (2.0 * rises / total_var).min(1.0) } else { 1.0 };
    let attack_score = 1.0 - ((attack - 0.012) / 0.12).clamp(0.0, 1.0);
    let centroid_score = 1.0 - ((t_centroid - 0.22) / 0.35).clamp(0.0, 1.0);
    let length_score = 1.0 - ((length - 1.5) / 4.0).clamp(0.0, 1.0);
    let drumminess =
        (0.35 * attack_score + 0.25 * centroid_score + 0.25 * monotone + 0.15 * length_score).clamp(0.0, 1.0);

    // --- Long spectrum: main frequency, brightness, noisiness ------------------------------
    let region = &mono[s0..s0 + region_len.min(mono.len() - s0)];
    let big_n = if sr > 50000.0 { 32768 } else { 16384 };
    let mut buf = vec![Complex32::new(0.0, 0.0); big_n];
    let take = region.len().min(big_n);
    for i in 0..take {
        // Fade only the tail so that the attack is preserved.
        let x = i as f32 / take as f32;
        let w = if x > 0.5 { 0.5 + 0.5 * (std::f32::consts::PI * (x - 0.5) * 2.0).cos() } else { 1.0 };
        buf[i].re = region[i] * w;
    }
    fft_for(big_n).process(&mut buf);
    let half = big_n / 2;
    let bin_hz = sr / big_n as f32;
    let power: Vec<f32> = buf[..half].iter().map(|c| c.norm_sqr()).collect();
    let kmin = ((25.0 / bin_hz) as usize).max(1);
    let kmax = ((18000.0 / bin_hz) as usize).min(half - 2);
    let mut best = (kmin, 0f32);
    let mut p_sum = 1e-20f32;
    let mut pf_sum = 0f32;
    let mut low = 0f32;
    let mut high = 0f32;
    for k in kmin..=kmax {
        let p = power[k];
        let smooth = power[k - 1] + 2.0 * p + power[k + 1];
        if smooth > best.1 {
            best = (k, smooth);
        }
        let f = k as f32 * bin_hz;
        p_sum += p;
        pf_sum += p * f;
        if f < 150.0 {
            low += p;
        }
        if f > 5000.0 {
            high += p;
        }
    }
    let main_freq = best.0 as f32 * bin_hz;
    let brightness = (pf_sum / p_sum).clamp(20.0, 20000.0);
    // Flatness over log-spaced bands (more robust than over raw bins).
    let nb = 32;
    let (mut log_sum, mut lin_sum) = (0f32, 0f32);
    for b in 0..nb {
        let f0 = 60.0 * (200f32).powf(b as f32 / nb as f32);
        let f1 = 60.0 * (200f32).powf((b + 1) as f32 / nb as f32);
        let a = ((f0 / bin_hz) as usize).clamp(kmin, kmax);
        let e = ((f1 / bin_hz) as usize).clamp(a + 1, kmax + 1);
        let m = power[a..e].iter().sum::<f32>() / (e - a) as f32 + 1e-20;
        log_sum += m.ln();
        lin_sum += m;
    }
    let noisiness = ((log_sum / nb as f32).exp() / (lin_sum / nb as f32)).clamp(0.0, 1.0);
    let zc = region.windows(2).filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0)).count();
    let zcr = zc as f32 / region.len().max(1) as f32 * sr / 2.0; // ~ mean frequency in Hz

    // --- Segment mel spectra --------------------------------------------------------------
    let n_fft = if sr > 50000.0 { 2048 } else { 1024 };
    let hop_f = n_fft / 4;
    let fb = mel_filterbank(sr, n_fft);
    let window: Vec<f32> = (0..n_fft)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n_fft as f32).cos())
        .collect();
    let fft = fft_for(n_fft);
    let mut seg = [[0f32; MEL_BANDS]; SEGMENTS];
    let mut seg_count = [0u32; SEGMENTS];
    let max_frames = ((6.0 * sr) as usize / hop_f).max(1);
    let n_frames = (region_len / hop_f + 1).min(max_frames);
    let mut fbuf = vec![Complex32::new(0.0, 0.0); n_fft];
    let first = s0 as isize - (n_fft / 4) as isize;
    for fi in 0..n_frames {
        let start = first + (fi * hop_f) as isize;
        for i in 0..n_fft {
            let idx = start + i as isize;
            let v = if idx >= 0 && (idx as usize) < n { mono[idx as usize] } else { 0.0 };
            fbuf[i] = Complex32::new(v * window[i], 0.0);
        }
        fft.process(&mut fbuf);
        // Time of the frame centre relative to the onset.
        let t = (start + (n_fft / 2) as isize - s0 as isize) as f32 / sr;
        let s = if t < 0.025 { 0 } else if t < 0.12 { 1 } else { 2 };
        for (b, (k0, w)) in fb.iter().enumerate() {
            let mut e = 0f32;
            for (j, wv) in w.iter().enumerate() {
                e += wv * fbuf[k0 + j].norm_sqr();
            }
            seg[s][b] += e;
        }
        seg_count[s] += 1;
    }
    let mut mel = [0f32; MEL_DIM];
    let mut max_db = -200f32;
    for s in 0..SEGMENTS {
        for b in 0..MEL_BANDS {
            let v = if seg_count[s] > 0 { seg[s][b] / seg_count[s] as f32 } else { 0.0 };
            let db = 10.0 * (v + 1e-12).log10();
            mel[s * MEL_BANDS + b] = db;
            max_db = max_db.max(db);
        }
    }
    for v in mel.iter_mut() {
        *v = ((*v - max_db + 70.0) / 70.0).clamp(0.0, 1.0);
    }

    let mut feat = Vec::with_capacity(FEAT_DIM);
    feat.extend_from_slice(&mel);
    let mut sc = [0f32; N_SCALARS];
    sc[scalar::LOG_LENGTH] = length.log2();
    sc[scalar::LOG_ATTACK] = (attack + 0.002).log2();
    sc[scalar::TEMPORAL_CENTROID] = t_centroid;
    sc[scalar::LOG_BRIGHTNESS] = brightness.log2();
    sc[scalar::NOISINESS] = noisiness.sqrt();
    sc[scalar::ZCR] = (zcr + 20.0).log2();
    sc[scalar::LOW_RATIO] = (low / p_sum).sqrt();
    sc[scalar::HIGH_RATIO] = (high / p_sum).sqrt();
    sc[scalar::LOG_MAIN_FREQ] = main_freq.max(20.0).log2();
    sc[scalar::DRUMMINESS] = drumminess;
    feat.extend_from_slice(&sc);
    if feat.iter().any(|v| !v.is_finite()) {
        return None;
    }

    Some(Analysis {
        length,
        main_freq,
        brightness,
        noisiness,
        drumminess,
        attack,
        peak_db: 20.0 * peak.log10(),
        feat,
    })
}
