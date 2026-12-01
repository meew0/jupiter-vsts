//! Turns per-sample feature vectors into a compact similarity space (PCA) and a 2D map
//! (a small UMAP-style neighbour-graph layout).

use rayon::prelude::*;

use super::features::{scalar, FEAT_DIM, MEL_DIM, N_SCALARS};
use crate::model::Category;

pub const SIM_DIM: usize = 16;
const K_NEIGHBORS: usize = 15;
/// How strongly the category pulls samples together on the map (0 = purely acoustic).
const CATEGORY_WEIGHT: f32 = 0.16;

fn scalar_weights() -> [f32; N_SCALARS] {
    let mut w = [0.2f32; N_SCALARS];
    w[scalar::LOG_LENGTH] = 0.45;
    w[scalar::LOG_ATTACK] = 0.2;
    w[scalar::TEMPORAL_CENTROID] = 0.2;
    w[scalar::LOG_BRIGHTNESS] = 0.4;
    w[scalar::NOISINESS] = 0.3;
    w[scalar::ZCR] = 0.2;
    w[scalar::LOW_RATIO] = 0.25;
    w[scalar::HIGH_RATIO] = 0.25;
    w[scalar::LOG_MAIN_FREQ] = 0.3;
    w[scalar::DRUMMINESS] = 0.2;
    w
}

/// Jacobi eigen-decomposition of a symmetric matrix. Returns (eigenvalues, eigenvectors as
/// columns), unsorted.
fn jacobi_eigen(mut a: Vec<f64>, n: usize) -> (Vec<f64>, Vec<f64>) {
    let mut v = vec![0f64; n * n];
    for i in 0..n {
        v[i * n + i] = 1.0;
    }
    for _sweep in 0..60 {
        let mut off = 0f64;
        for i in 0..n {
            for j in i + 1..n {
                off += a[i * n + j] * a[i * n + j];
            }
        }
        if off < 1e-18 {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                let apq = a[p * n + q];
                if apq.abs() < 1e-300 {
                    continue;
                }
                let theta = (a[q * n + q] - a[p * n + p]) / (2.0 * apq);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..n {
                    let akp = a[k * n + p];
                    let akq = a[k * n + q];
                    a[k * n + p] = c * akp - s * akq;
                    a[k * n + q] = s * akp + c * akq;
                }
                for k in 0..n {
                    let apk = a[p * n + k];
                    let aqk = a[q * n + k];
                    a[p * n + k] = c * apk - s * aqk;
                    a[q * n + k] = s * apk + c * aqk;
                }
                for k in 0..n {
                    let vkp = v[k * n + p];
                    let vkq = v[k * n + q];
                    v[k * n + p] = c * vkp - s * vkq;
                    v[k * n + q] = s * vkp + c * vkq;
                }
            }
        }
    }
    ((0..n).map(|i| a[i * n + i]).collect(), v)
}

/// Standardises the features and projects them onto the top principal components.
/// Returns a flat `n * SIM_DIM` array.
pub fn similarity_space(feats: &[&[f32]]) -> Vec<f32> {
    let n = feats.len();
    if n == 0 {
        return Vec::new();
    }
    let d = FEAT_DIM;
    let mut mean = vec![0f64; d];
    for f in feats {
        for (m, v) in mean.iter_mut().zip(f.iter()) {
            *m += *v as f64;
        }
    }
    mean.iter_mut().for_each(|m| *m /= n as f64);
    let mut var = vec![0f64; d];
    for f in feats {
        for j in 0..d {
            let x = f[j] as f64 - mean[j];
            var[j] += x * x;
        }
    }
    var.iter_mut().for_each(|v| *v /= n as f64);
    let mel_total: f64 = var[..MEL_DIM].iter().sum::<f64>().max(1e-9);
    let sw = scalar_weights();
    let scale: Vec<f64> = (0..d)
        .map(|j| {
            if j < MEL_DIM {
                1.0 / mel_total.sqrt()
            } else {
                sw[j - MEL_DIM] as f64 / var[j].sqrt().max(1e-6)
            }
        })
        .collect();

    let x: Vec<f32> = feats
        .par_iter()
        .flat_map_iter(|f| (0..d).map(|j| ((f[j] as f64 - mean[j]) * scale[j]) as f32).collect::<Vec<_>>())
        .collect();

    // Covariance, accumulated in parallel over chunks of rows.
    let cov = x
        .par_chunks(d * 512)
        .map(|rows| {
            let mut c = vec![0f64; d * d];
            for row in rows.chunks_exact(d) {
                for i in 0..d {
                    let ri = row[i] as f64;
                    for j in i..d {
                        c[i * d + j] += ri * row[j] as f64;
                    }
                }
            }
            c
        })
        .reduce(|| vec![0f64; d * d], |mut a, b| {
            a.iter_mut().zip(&b).for_each(|(x, y)| *x += y);
            a
        });
    let mut cov_full = vec![0f64; d * d];
    for i in 0..d {
        for j in i..d {
            let v = cov[i * d + j] / n as f64;
            cov_full[i * d + j] = v;
            cov_full[j * d + i] = v;
        }
    }
    let (vals, vecs) = jacobi_eigen(cov_full, d);
    let mut order: Vec<usize> = (0..d).collect();
    order.sort_by(|&a, &b| vals[b].partial_cmp(&vals[a]).unwrap_or(std::cmp::Ordering::Equal));
    let comps: Vec<Vec<f32>> = order[..SIM_DIM]
        .iter()
        .map(|&c| {
            let mut col: Vec<f32> = (0..d).map(|k| vecs[k * d + c] as f32).collect();
            // Fix the sign so results are deterministic between runs.
            let big = col.iter().cloned().fold(0f32, |m, v| if v.abs() > m.abs() { v } else { m });
            if big < 0.0 {
                col.iter_mut().for_each(|v| *v = -*v);
            }
            col
        })
        .collect();

    x.par_chunks_exact(d)
        .flat_map_iter(|row| {
            comps.iter().map(|c| row.iter().zip(c).map(|(a, b)| a * b).sum::<f32>()).collect::<Vec<_>>()
        })
        .collect()
}

#[inline]
fn dist2(a: &[f32], b: &[f32]) -> f32 {
    let mut s = 0f32;
    for i in 0..a.len() {
        let d = a[i] - b[i];
        s += d * d;
    }
    s
}

/// Exact k-nearest-neighbours by brute force. Returns `n * k` (index, distance) pairs.
fn knn(data: &[f32], dim: usize, k: usize, progress: &(dyn Fn(f32) + Sync)) -> Vec<(u32, f32)> {
    let n = data.len() / dim;
    let done = std::sync::atomic::AtomicUsize::new(0);
    (0..n)
        .into_par_iter()
        .flat_map_iter(|i| {
            let a = &data[i * dim..(i + 1) * dim];
            let mut best: Vec<(u32, f32)> = Vec::with_capacity(k + 1);
            let mut worst = f32::MAX;
            for j in 0..n {
                if j == i {
                    continue;
                }
                let d = dist2(a, &data[j * dim..(j + 1) * dim]);
                if d < worst || best.len() < k {
                    let pos = best.partition_point(|x| x.1 <= d);
                    best.insert(pos, (j as u32, d));
                    if best.len() > k {
                        best.pop();
                    }
                    if best.len() == k {
                        worst = best[k - 1].1;
                    }
                }
            }
            let c = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if c % 512 == 0 {
                progress(c as f32 / n as f32);
            }
            best.iter_mut().for_each(|b| b.1 = b.1.sqrt());
            best
        })
        .collect()
}

/// Lays the samples out in 2D. `sim` is the flat similarity space, `cats` the categories.
/// Returns positions normalised to the unit square.
pub fn layout(sim: &[f32], cats: &[Category], progress: &(dyn Fn(f32) + Sync)) -> Vec<[f32; 2]> {
    let n = cats.len();
    if n == 0 {
        return Vec::new();
    }
    if n < 4 {
        return (0..n).map(|i| [0.3 + 0.2 * i as f32, 0.5]).collect();
    }
    let n_cat = Category::ALL.len();
    let dim = SIM_DIM + n_cat;
    let cat_w = std::env::var("TAYGETE_CATW").ok().and_then(|v| v.parse().ok()).unwrap_or(CATEGORY_WEIGHT);
    let mut aug = vec![0f32; n * dim];
    for i in 0..n {
        aug[i * dim..i * dim + SIM_DIM].copy_from_slice(&sim[i * SIM_DIM..(i + 1) * SIM_DIM]);
        aug[i * dim + SIM_DIM + cats[i].index()] = cat_w;
    }
    let k = K_NEIGHBORS.min(n - 1);
    let nn = knn(&aug, dim, k, &|p| progress(p * 0.6));

    // Fuzzy graph weights (smooth kNN distances), then symmetrise.
    let target = (k as f32).log2();
    let mut edges: Vec<(u32, u32, f32)> = (0..n)
        .into_par_iter()
        .flat_map_iter(|i| {
            let row = &nn[i * k..(i + 1) * k];
            let rho = row[0].1;
            let (mut lo, mut hi, mut sigma) = (0f32, f32::MAX, 1f32);
            for _ in 0..48 {
                let s: f32 = row.iter().map(|&(_, d)| (-((d - rho).max(0.0)) / sigma).exp()).sum();
                if (s - target).abs() < 1e-4 {
                    break;
                }
                if s > target {
                    hi = sigma;
                    sigma = 0.5 * (lo + hi);
                } else {
                    lo = sigma;
                    sigma = if hi == f32::MAX { sigma * 2.0 } else { 0.5 * (lo + hi) };
                }
            }
            row.iter()
                .map(|&(j, d)| {
                    let w = (-((d - rho).max(0.0)) / sigma.max(1e-6)).exp();
                    let (a, b) = if (i as u32) < j { (i as u32, j) } else { (j, i as u32) };
                    (a, b, w)
                })
                .collect::<Vec<_>>()
        })
        .collect();
    edges.par_sort_unstable_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    let mut merged: Vec<(u32, u32, f32)> = Vec::with_capacity(edges.len());
    for e in edges {
        match merged.last_mut() {
            Some(l) if l.0 == e.0 && l.1 == e.1 => l.2 = l.2 + e.2 - l.2 * e.2,
            _ => merged.push(e),
        }
    }
    let max_w = merged.iter().map(|e| e.2).fold(0f32, f32::max).max(1e-6);

    // Initialise from the two strongest principal components.
    let mut rng = fastrand::Rng::with_seed(0x7A79_6765);
    let init_scale = {
        let m = (0..n).map(|i| sim[i * SIM_DIM].abs().max(sim[i * SIM_DIM + 1].abs())).fold(0f32, f32::max);
        10.0 / m.max(1e-6)
    };
    let mut y: Vec<[f32; 2]> = (0..n)
        .map(|i| {
            [
                sim[i * SIM_DIM] * init_scale + (rng.f32() - 0.5) * 0.01,
                sim[i * SIM_DIM + 1] * init_scale + (rng.f32() - 0.5) * 0.01,
            ]
        })
        .collect();

    let n_epochs = if n > 20000 { 200 } else if n > 2000 { 300 } else { 500 };
    let (a, b) = (1.577f32, 0.895f32);
    let neg = 5;
    let eps: Vec<f32> = merged.iter().map(|e| max_w / e.2.max(1e-6)).collect();
    let mut next: Vec<f32> = eps.clone();
    let clip = |v: f32| v.clamp(-4.0, 4.0);
    for epoch in 1..=n_epochs {
        let alpha = 1.0 - (epoch - 1) as f32 / n_epochs as f32;
        for (ei, e) in merged.iter().enumerate() {
            if next[ei] > epoch as f32 {
                continue;
            }
            next[ei] += eps[ei];
            let (i, j) = (e.0 as usize, e.1 as usize);
            let dx = y[i][0] - y[j][0];
            let dy = y[i][1] - y[j][1];
            let d2 = dx * dx + dy * dy;
            if d2 > 0.0 {
                let g = -2.0 * a * b * d2.powf(b - 1.0) / (1.0 + a * d2.powf(b));
                let (gx, gy) = (clip(g * dx) * alpha, clip(g * dy) * alpha);
                y[i][0] += gx;
                y[i][1] += gy;
                y[j][0] -= gx;
                y[j][1] -= gy;
            }
            for end in [i, j] {
                for _ in 0..neg {
                    let o = rng.usize(0..n);
                    if o == end {
                        continue;
                    }
                    let dx = y[end][0] - y[o][0];
                    let dy = y[end][1] - y[o][1];
                    let d2 = dx * dx + dy * dy;
                    let g = 2.0 * b / ((0.001 + d2) * (1.0 + a * d2.powf(b)));
                    y[end][0] += clip(g * dx) * alpha;
                    y[end][1] += clip(g * dy) * alpha;
                }
            }
        }
        if epoch % 10 == 0 {
            progress(0.6 + 0.4 * epoch as f32 / n_epochs as f32);
        }
    }

    normalize(&mut y);
    y
}

/// Fits positions into the unit square, ignoring extreme outliers when choosing the scale.
fn normalize(y: &mut [[f32; 2]]) {
    let n = y.len();
    let mut lo = [0f32; 2];
    let mut hi = [1f32; 2];
    for ax in 0..2 {
        let mut v: Vec<f32> = y.iter().map(|p| p[ax]).collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        lo[ax] = v[(n as f32 * 0.002) as usize];
        hi[ax] = v[((n as f32 * 0.998) as usize).min(n - 1)];
    }
    let span = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1e-6);
    let margin = 0.04;
    for p in y.iter_mut() {
        for ax in 0..2 {
            let c = 0.5 * (lo[ax] + hi[ax]);
            let v = 0.5 + (p[ax] - c) / span * (1.0 - 2.0 * margin);
            p[ax] = v.clamp(0.005, 0.995);
        }
    }
}

/// Labels unlabelled samples by majority vote of their nearest labelled neighbours.
/// `labels[i]` is `Some` for name-labelled samples. Returns the vote for every `None`.
pub fn propagate_labels(sim: &[f32], labels: &[Option<Category>]) -> Vec<Option<Category>> {
    let labelled: Vec<usize> = (0..labels.len()).filter(|&i| labels[i].is_some()).collect();
    if labelled.len() < 20 {
        return vec![None; labels.len()];
    }
    (0..labels.len())
        .into_par_iter()
        .map(|i| {
            if labels[i].is_some() {
                return None;
            }
            let a = &sim[i * SIM_DIM..(i + 1) * SIM_DIM];
            let k = 9;
            let mut best: Vec<(f32, Category)> = Vec::with_capacity(k + 1);
            for &j in &labelled {
                let d = dist2(a, &sim[j * SIM_DIM..(j + 1) * SIM_DIM]);
                if best.len() < k || d < best[best.len() - 1].0 {
                    let pos = best.partition_point(|x| x.0 <= d);
                    best.insert(pos, (d, labels[j].unwrap()));
                    best.truncate(k);
                }
            }
            let mut votes = [0f32; 9];
            for (d, c) in &best {
                votes[c.index()] += 1.0 / (0.05 + d.sqrt());
            }
            let top = (0..9).max_by(|&x, &y| votes[x].partial_cmp(&votes[y]).unwrap()).unwrap();
            Some(Category::ALL[top])
        })
        .collect()
}
