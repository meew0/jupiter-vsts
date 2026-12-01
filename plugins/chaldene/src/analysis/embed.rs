//! The atlas: all frames of all loaded samples laid out on one 2D map where neighbours sound
//! alike. Descriptors are reduced with PCA and arranged with t-SNE; two layout controls then
//! decide how evenly the result fills the chart and how much the samples keep to themselves. Everything here is deterministic, so a saved cursor position or
//! path means the same thing the next time the same samples are loaded.

use std::sync::Arc;

use rayon::prelude::*;

use super::{Layer, FEAT_DIM};

pub const NUM_LAYERS: usize = 4;
/// Width of the map; its height is 1.
pub const ASPECT: f32 = 1.5;
const GY: usize = 48;
const GX: usize = 72;
const PCA_DIM: usize = 10;
const MAX_LANDMARKS: usize = 2000;
pub const NONE: u32 = u32::MAX;

/// One (point range) per layer: the points of that layer a voice may use. Empty means none.
pub type Ranges = [(u32, u32); NUM_LAYERS];

pub struct Atlas {
    /// Changes with every new arrangement.
    pub id: u64,
    /// Changes only when the samples do: point indices keep their meaning while this is the same.
    pub base_id: u64,
    pub layers: [Option<Arc<Layer>>; NUM_LAYERS],
    /// Point index of the first frame of each layer (and the total at the end).
    pub start: [usize; NUM_LAYERS + 1],
    pub x: Vec<f32>,
    pub y: Vec<f32>,
    pub layer_of: Arc<Vec<u8>>,
    /// For every point, the most similar frame in each of the other layers.
    pub twin: Arc<Vec<[u32; NUM_LAYERS]>>,
    grid_start: Vec<u32>,
    grid_items: Vec<u32>,
}

/// Everything about a set of samples that does not depend on the layout controls.
pub struct Base {
    pub id: u64,
    pub layers: [Option<Arc<Layer>>; NUM_LAYERS],
    pub start: [usize; NUM_LAYERS + 1],
    pub layer_of: Arc<Vec<u8>>,
    pub twin: Arc<Vec<[u32; NUM_LAYERS]>>,
    /// Arrangement by timbre as it is: each sample tends to keep to itself.
    plain: (Vec<f32>, Vec<f32>),
    /// Every sample spread over the whole chart along shared axes of relative character, so
    /// that samples interleave.
    /// Only there when more than one sample is loaded.
    mingled: Option<(Vec<f32>, Vec<f32>)>,
    /// Evenly spread positions the scatter control pulls towards.
    targets: (Vec<f32>, Vec<f32>),
}

impl Atlas {
    pub fn empty() -> Self {
        Self {
            id: 0,
            base_id: 0,
            layers: Default::default(),
            start: [0; NUM_LAYERS + 1],
            x: Vec::new(),
            y: Vec::new(),
            layer_of: Arc::new(Vec::new()),
            twin: Arc::new(Vec::new()),
            grid_start: vec![0; GX * GY + 1],
            grid_items: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.x.len()
    }

    pub fn is_empty(&self) -> bool {
        self.x.is_empty()
    }

    #[inline]
    pub fn frame_of(&self, idx: u32) -> (usize, usize) {
        let l = self.layer_of[idx as usize] as usize;
        (l, idx as usize - self.start[l])
    }

    #[inline]
    pub fn point(&self, layer: usize, frame: usize) -> u32 {
        (self.start[layer] + frame) as u32
    }

    /// Ranges that admit every point.
    pub fn all(&self) -> Ranges {
        std::array::from_fn(|l| (self.start[l] as u32, self.start[l + 1] as u32))
    }

    /// The points of a layer that lie within a section of its sample, given as fractions of its
    /// length. Never empty for a loaded layer.
    pub fn section(&self, layer: usize, region: [f32; 2]) -> (u32, u32) {
        let Some(l) = self.layers[layer].as_ref() else { return (0, 0) };
        let (a, b) = (region[0].clamp(0.0, 1.0) * l.duration, region[1].clamp(0.0, 1.0) * l.duration);
        let lo = l.time.partition_point(|&t| t < a).min(l.n_frames - 1);
        let hi = l.time.partition_point(|&t| t <= b).max(lo + 1).min(l.n_frames);
        ((self.start[layer] + lo) as u32, (self.start[layer] + hi) as u32)
    }

    /// The `out.len()` nearest points to a position, closest first, among the points the ranges
    /// admit. Returns how many were found. Does not allocate.
    pub fn nearest(&self, x: f32, y: f32, ranges: &Ranges, out: &mut [(u32, f32)]) -> usize {
        let k = out.len();
        if k == 0 || self.is_empty() {
            return 0;
        }
        let cs = 1.0 / GY as f32;
        let cx = ((x / cs).floor() as isize).clamp(0, GX as isize - 1);
        let cy = ((y / cs).floor() as isize).clamp(0, GY as isize - 1);
        let mut n = 0usize;
        let max_r = GX.max(GY) as isize;
        for r in 0..=max_r {
            if n == k {
                let reach = (r - 1).max(0) as f32 * cs;
                if out[n - 1].1 <= reach * reach {
                    break;
                }
            }
            for gy in (cy - r)..=(cy + r) {
                if gy < 0 || gy >= GY as isize {
                    continue;
                }
                let edge = gy == cy - r || gy == cy + r;
                let step = if edge { 1 } else { (2 * r).max(1) };
                let mut gx = cx - r;
                while gx <= cx + r {
                    if gx >= 0 && gx < GX as isize {
                        let c = gy as usize * GX + gx as usize;
                        for &i in &self.grid_items[self.grid_start[c] as usize..self.grid_start[c + 1] as usize] {
                            let (lo, hi) = ranges[self.layer_of[i as usize] as usize];
                            if i < lo || i >= hi {
                                continue;
                            }
                            let dx = self.x[i as usize] - x;
                            let dy = self.y[i as usize] - y;
                            let d = dx * dx + dy * dy;
                            if n < k || d < out[n - 1].1 {
                                let mut j = if n < k { n } else { k - 1 };
                                while j > 0 && out[j - 1].1 > d {
                                    out[j] = out[j - 1];
                                    j -= 1;
                                }
                                out[j] = (i, d);
                                if n < k {
                                    n += 1;
                                }
                            }
                        }
                    }
                    gx += step;
                }
            }
        }
        n
    }
}

pub const DEFAULT_SCATTER: f32 = 0.35;

/// Analyses and arranges in one go, with the layout controls at their defaults.
pub fn build(layers: [Option<Arc<Layer>>; NUM_LAYERS], id: u64, progress: &(dyn Fn(f32) + Sync)) -> Atlas {
    arrange(&prepare(layers, id, progress), DEFAULT_SCATTER, 0.0, id)
}

/// Arranges landmarks with t-SNE and places every other row between its nearest landmarks.
fn embed(rows: &[f32], n: usize, progress: &(dyn Fn(f32) + Sync)) -> (Vec<f32>, Vec<f32>) {
    let step = n.div_ceil(MAX_LANDMARKS).max(1);
    let marks: Vec<usize> = (0..n).step_by(step).collect();
    let m = marks.len();
    let mx: Vec<f32> = marks.iter().flat_map(|&i| rows[i * PCA_DIM..(i + 1) * PCA_DIM].iter().copied()).collect();
    let start: Vec<f32> = (0..m).flat_map(|j| [mx[j * PCA_DIM] * 1e-2, mx[j * PCA_DIM + 1] * 1e-2]).collect();
    let my = tsne(&mx, m, PCA_DIM, start, progress);
    let (mut x, mut y) = (vec![0f32; n], vec![0f32; n]);
    for (j, &i) in marks.iter().enumerate() {
        x[i] = my[j * 2];
        y[i] = my[j * 2 + 1];
    }
    if step > 1 {
        let placed: Vec<(usize, f32, f32)> = (0..n)
            .into_par_iter()
            .filter(|i| i % step != 0)
            .map(|i| {
                let a = &rows[i * PCA_DIM..(i + 1) * PCA_DIM];
                let mut best = [(f32::MAX, 0usize); 3];
                for j in 0..m {
                    let b = &mx[j * PCA_DIM..(j + 1) * PCA_DIM];
                    let d: f32 = a.iter().zip(b).map(|(p, q)| (p - q) * (p - q)).sum();
                    if d < best[2].0 {
                        best[2] = (d, j);
                        if best[2].0 < best[1].0 {
                            best.swap(1, 2);
                        }
                        if best[1].0 < best[0].0 {
                            best.swap(0, 1);
                        }
                    }
                }
                let (mut sx, mut sy, mut sw) = (0f32, 0f32, 0f32);
                for &(d, j) in &best {
                    if d < f32::MAX {
                        let w = 1.0 / (d + 1e-6);
                        sx += w * my[j * 2];
                        sy += w * my[j * 2 + 1];
                        sw += w;
                    }
                }
                (i, sx / sw, sy / sw)
            })
            .collect();
        for (i, px, py) in placed {
            x[i] = px;
            y[i] = py;
        }
    }
    fit_axis(&mut x, ASPECT);
    fit_axis(&mut y, 1.0);
    (x, y)
}

/// The slow part: descriptors, both arrangements and the counterparts between layers.
/// `progress` is called with 0..1 now and then.
pub fn prepare(layers: [Option<Arc<Layer>>; NUM_LAYERS], id: u64, progress: &(dyn Fn(f32) + Sync)) -> Base {
    let mut start = [0usize; NUM_LAYERS + 1];
    let mut layer_of = Vec::new();
    let mut n = 0;
    for l in 0..NUM_LAYERS {
        start[l] = n;
        if let Some(layer) = &layers[l] {
            n += layer.n_frames;
            layer_of.extend(std::iter::repeat(l as u8).take(layer.n_frames));
        }
    }
    start[NUM_LAYERS] = n;
    let count = layers.iter().flatten().count();
    let mut base = Base {
        id,
        layers,
        start,
        layer_of: Arc::new(layer_of),
        twin: Arc::new(Vec::new()),
        plain: (Vec::new(), Vec::new()),
        mingled: None,
        targets: (Vec::new(), Vec::new()),
    };
    if n == 0 {
        return base;
    }
    let mut feat: Vec<f32> = Vec::with_capacity(n * FEAT_DIM);
    for l in base.layers.iter().flatten() {
        feat.extend_from_slice(&l.feat);
    }
    let rows = pca(&feat, n, FEAT_DIM, PCA_DIM);
    progress(0.05);
    base.plain = embed(&rows, n, &|f| progress(0.05 + 0.85 * f));

    if count > 1 {
        // The same descriptors with each sample's own average taken out and its overall spread
        // evened: what is left is how a slice differs from the rest of its sample.
        let mut rel = feat;
        for l in 0..NUM_LAYERS {
            let (a, b) = (start[l], start[l + 1]);
            if b == a {
                continue;
            }
            let rows_l = &mut rel[a * FEAT_DIM..b * FEAT_DIM];
            let mut mean = [0f64; FEAT_DIM];
            for r in rows_l.chunks_exact(FEAT_DIM) {
                for (m, v) in mean.iter_mut().zip(r) {
                    *m += *v as f64;
                }
            }
            let cnt = (b - a) as f64;
            let mut var = 0f64;
            for r in rows_l.chunks_exact_mut(FEAT_DIM) {
                for (m, v) in mean.iter().zip(r.iter_mut()) {
                    *v -= (*m / cnt) as f32;
                    var += (*v as f64) * (*v as f64);
                }
            }
            let scale = 1.0 / ((var / cnt).sqrt().max(1e-6) as f32);
            for v in rows_l.iter_mut() {
                *v *= scale;
            }
        }
        // Arranging these by similarity would still keep the samples apart: the slices most like
        // any slice are always its own neighbours in time. So the far end of the control is
        // built directly. On the two axes along which slices differ most, each sample is spread
        // over the whole chart by rank: its lowest slice on an axis at one edge, its highest at
        // the other. Every region of the chart then holds slices of every sample, and those that
        // meet there stand in the same relation to the rest of their own sample.
        let rel_rows = pca(&rel, n, FEAT_DIM, 2);
        let (mut mx, mut my) = (vec![0f32; n], vec![0f32; n]);
        let margin = 0.05;
        let mut order: Vec<usize> = Vec::new();
        for l in 0..NUM_LAYERS {
            let (a, b) = (start[l], start[l + 1]);
            if b == a {
                continue;
            }
            for c in 0..2 {
                order.clear();
                order.extend(a..b);
                order.sort_unstable_by(|&i, &j| rel_rows[i * 2 + c].total_cmp(&rel_rows[j * 2 + c]).then(i.cmp(&j)));
                for (rank, &i) in order.iter().enumerate() {
                    let u = margin + (1.0 - 2.0 * margin) * (rank as f32 + 0.5) / (b - a) as f32;
                    if c == 0 {
                        mx[i] = u * ASPECT;
                    } else {
                        my[i] = u;
                    }
                }
            }
        }
        progress(0.9);
        // Of the eight ways up the result can be, take the one closest to the plain arrangement,
        // so that moving the control slides points rather than turning the chart over.
        let mut best = (f32::MAX, 0usize);
        let variant = |k: usize, x: f32, y: f32| -> (f32, f32) {
            let (u, v) = (x / ASPECT, y);
            let (u, v) = if k & 4 != 0 { (v, u) } else { (u, v) };
            let u = if k & 1 != 0 { 1.0 - u } else { u };
            let v = if k & 2 != 0 { 1.0 - v } else { v };
            (u * ASPECT, v)
        };
        for k in 0..8 {
            let mut d = 0f32;
            for i in 0..n {
                let (x, y) = variant(k, mx[i], my[i]);
                d += (x - base.plain.0[i]).powi(2) + (y - base.plain.1[i]).powi(2);
            }
            if d < best.0 {
                best = (d, k);
            }
        }
        for i in 0..n {
            (mx[i], my[i]) = variant(best.1, mx[i], my[i]);
        }
        base.mingled = Some((mx, my));
    }
    progress(0.92);

    // Evenly spread target positions (a low-discrepancy sequence, so any number of points fills
    // the chart without clumps or rows).
    let margin = 0.035;
    base.targets = (
        (0..n).map(|k| margin + (ASPECT - 2.0 * margin) * (0.5 + k as f64 * 0.754_877_666_246_693).fract() as f32).collect(),
        (0..n).map(|k| margin + (1.0 - 2.0 * margin) * (0.5 + k as f64 * 0.569_840_290_998_053).fract() as f32).collect(),
    );

    // --- counterparts in the other layers ---
    let layer_of = base.layer_of.clone();
    let present: Vec<bool> = base.layers.iter().map(|l| l.is_some()).collect();
    base.twin = Arc::new(
        (0..n)
            .into_par_iter()
            .map(|i| {
                let mut t = [NONE; NUM_LAYERS];
                let a = &rows[i * PCA_DIM..(i + 1) * PCA_DIM];
                for l in 0..NUM_LAYERS {
                    if !present[l] || l == layer_of[i] as usize {
                        continue;
                    }
                    let mut best = (f32::MAX, NONE);
                    for j in start[l]..start[l + 1] {
                        let b = &rows[j * PCA_DIM..(j + 1) * PCA_DIM];
                        let d: f32 = a.iter().zip(b).map(|(p, q)| (p - q) * (p - q)).sum();
                        if d < best.0 {
                            best = (d, j as u32);
                        }
                    }
                    t[l] = best.1;
                }
                t
            })
            .collect(),
    );
    progress(1.0);
    base
}

/// The quick part: positions for the given layout controls, and the index to search them.
/// `scatter` runs from clusters as they fall (0) to an even fill of the chart (1); `mingle` from
/// each sample to itself (0) to samples interleaved by relative character (1).
pub fn arrange(base: &Base, scatter: f32, mingle: f32, id: u64) -> Atlas {
    let mut atlas = Atlas::empty();
    atlas.id = id;
    atlas.base_id = base.id;
    atlas.layers = base.layers.clone();
    atlas.start = base.start;
    atlas.layer_of = base.layer_of.clone();
    atlas.twin = base.twin.clone();
    let n = base.layer_of.len();
    if n == 0 {
        return atlas;
    }
    let (mut x, mut y) = (base.plain.0.clone(), base.plain.1.clone());
    if let (Some((mx, my)), true) = (&base.mingled, mingle > 0.0) {
        // Ease in and out, so the ends of the control are restful.
        let t = mingle.clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        for i in 0..n {
            x[i] += (mx[i] - x[i]) * t;
            y[i] += (my[i] - y[i]) * t;
        }
    }
    if scatter > 0.0 && n > 2 {
        even_out(&mut x, &mut y, &base.targets, scatter.clamp(0.0, 1.0));
    }
    for i in 0..n {
        // A little deterministic scatter keeps coincident frames apart.
        let h = hash(i as u32);
        x[i] = (x[i] + ((h & 0xffff) as f32 / 65535.0 - 0.5) * 0.006).clamp(0.01, ASPECT - 0.01);
        y[i] = (y[i] + ((h >> 16) as f32 / 65535.0 - 0.5) * 0.006).clamp(0.01, 0.99);
    }

    // --- spatial index ---
    let cell = |i: usize| {
        let cx = ((x[i] * GY as f32) as usize).min(GX - 1);
        let cy = ((y[i] * GY as f32) as usize).min(GY - 1);
        cy * GX + cx
    };
    let mut counts = vec![0u32; GX * GY + 1];
    for i in 0..n {
        counts[cell(i) + 1] += 1;
    }
    for c in 0..GX * GY {
        counts[c + 1] += counts[c];
    }
    let mut fill = counts.clone();
    let mut items = vec![0u32; n];
    for i in 0..n {
        let c = cell(i);
        items[fill[c] as usize] = i as u32;
        fill[c] += 1;
    }
    atlas.grid_start = counts;
    atlas.grid_items = items;
    atlas.x = x;
    atlas.y = y;
    atlas
}

/// Moves points towards an even fill of the chart while keeping neighbours neighbours. Along
/// one direction after another the points are matched, in order, to the evenly spread targets
/// seen from that direction; after a few dozen directions the two sets coincide.
fn even_out(x: &mut [f32], y: &mut [f32], targets: &(Vec<f32>, Vec<f32>), amount: f32) {
    let n = x.len();
    let (mut px, mut py) = (x.to_vec(), y.to_vec());
    let mut order: Vec<u32> = (0..n as u32).collect();
    let mut proj = vec![0f32; n];
    let mut want = vec![0f32; n];
    for it in 0..36 {
        let theta = it as f32 * 2.399_963;
        let (s, c) = theta.sin_cos();
        for i in 0..n {
            proj[i] = px[i] * c + py[i] * s;
            want[i] = targets.0[i] * c + targets.1[i] * s;
        }
        order.sort_unstable_by(|&a, &b| proj[a as usize].total_cmp(&proj[b as usize]).then(a.cmp(&b)));
        want.sort_unstable_by(|a, b| a.total_cmp(b));
        for (rank, &i) in order.iter().enumerate() {
            let d = want[rank] - proj[i as usize];
            px[i as usize] += d * c;
            py[i as usize] += d * s;
        }
    }
    for i in 0..n {
        x[i] += (px[i] - x[i]) * amount;
        y[i] += (py[i] - y[i]) * amount;
    }
}

fn hash(mut v: u32) -> u32 {
    v = v.wrapping_mul(0x9E3779B1) ^ 0x85EBCA6B;
    v ^= v >> 15;
    v = v.wrapping_mul(0x2C1B3C6D);
    v ^= v >> 12;
    v = v.wrapping_mul(0x297A2D39);
    v ^ (v >> 15)
}

/// Scales one axis to the chart, ignoring the outermost hundredth on either side.
fn fit_axis(v: &mut [f32], size: f32) {
    let n = v.len();
    if n == 1 {
        v[0] = size * 0.5;
        return;
    }
    let mut sorted = v.to_vec();
    sorted.sort_unstable_by(|a, b| a.total_cmp(b));
    let lo = sorted[n / 100];
    let hi = sorted[n - 1 - n / 100];
    let span = (hi - lo).max(1e-9);
    let margin = 0.06;
    for p in v.iter_mut() {
        let lin = ((*p - lo) / span).clamp(-0.04, 1.04);
        *p = (margin + lin * (1.0 - 2.0 * margin)) * size;
    }
}

/// Projects `n` rows of `d` values onto their `k` principal axes (each scaled to the spread of
/// the first one).
fn pca(data: &[f32], n: usize, d: usize, k: usize) -> Vec<f32> {
    let mut mean = vec![0f64; d];
    for r in data.chunks_exact(d) {
        for j in 0..d {
            mean[j] += r[j] as f64;
        }
    }
    for m in mean.iter_mut() {
        *m /= n as f64;
    }
    let mut cov = vec![0f64; d * d];
    for r in data.chunks_exact(d) {
        for a in 0..d {
            let va = r[a] as f64 - mean[a];
            for b in a..d {
                cov[a * d + b] += va * (r[b] as f64 - mean[b]);
            }
        }
    }
    for a in 0..d {
        for b in a..d {
            cov[a * d + b] /= n.max(2) as f64 - 1.0;
            cov[b * d + a] = cov[a * d + b];
        }
    }
    // Jacobi eigenvalue iteration.
    let mut v = vec![0f64; d * d];
    for i in 0..d {
        v[i * d + i] = 1.0;
    }
    for _sweep in 0..60 {
        let mut off = 0.0;
        for p in 0..d {
            for q in p + 1..d {
                off += cov[p * d + q] * cov[p * d + q];
            }
        }
        if off < 1e-18 {
            break;
        }
        for p in 0..d {
            for q in p + 1..d {
                let apq = cov[p * d + q];
                if apq.abs() < 1e-300 {
                    continue;
                }
                let theta = (cov[q * d + q] - cov[p * d + p]) / (2.0 * apq);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let t = if theta == 0.0 { 1.0 } else { t };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for i in 0..d {
                    let (aip, aiq) = (cov[i * d + p], cov[i * d + q]);
                    cov[i * d + p] = c * aip - s * aiq;
                    cov[i * d + q] = s * aip + c * aiq;
                }
                for i in 0..d {
                    let (api, aqi) = (cov[p * d + i], cov[q * d + i]);
                    cov[p * d + i] = c * api - s * aqi;
                    cov[q * d + i] = s * api + c * aqi;
                }
                for i in 0..d {
                    let (vip, viq) = (v[i * d + p], v[i * d + q]);
                    v[i * d + p] = c * vip - s * viq;
                    v[i * d + q] = s * vip + c * viq;
                }
            }
        }
    }
    let mut order: Vec<usize> = (0..d).collect();
    order.sort_by(|&a, &b| cov[b * d + b].total_cmp(&cov[a * d + a]).then(a.cmp(&b)));
    let k = k.min(d);
    let mut axes = vec![0f64; k * d];
    for (c, &e) in order.iter().take(k).enumerate() {
        // Fix the sign so the layout does not flip between runs.
        let mut big = 0usize;
        for i in 0..d {
            if v[i * d + e].abs() > v[big * d + e].abs() {
                big = i;
            }
        }
        let sign = if v[big * d + e] < 0.0 { -1.0 } else { 1.0 };
        for i in 0..d {
            axes[c * d + i] = v[i * d + e] * sign;
        }
    }
    let scale = 1.0 / cov[order[0] * d + order[0]].max(1e-12).sqrt();
    let mut out = vec![0f32; n * k];
    for (i, r) in data.chunks_exact(d).enumerate() {
        for c in 0..k {
            let mut s = 0f64;
            for j in 0..d {
                s += (r[j] as f64 - mean[j]) * axes[c * d + j];
            }
            out[i * k + c] = (s * scale) as f32;
        }
    }
    out
}

/// Exact t-SNE from the given starting positions.
fn tsne(x: &[f32], n: usize, d: usize, start: Vec<f32>, progress: &(dyn Fn(f32) + Sync)) -> Vec<f32> {
    let mut y = start;
    if n < 12 {
        return y;
    }
    let perplexity = 30f32.min((n - 1) as f32 / 3.0);
    let target = perplexity.ln();
    // Conditional affinities, one row at a time.
    let mut p: Vec<f32> = vec![0.0; n * n];
    p.par_chunks_mut(n).enumerate().for_each(|(i, row)| {
        let a = &x[i * d..(i + 1) * d];
        for j in 0..n {
            let b = &x[j * d..(j + 1) * d];
            row[j] = a.iter().zip(b).map(|(p, q)| (p - q) * (p - q)).sum();
        }
        let (mut beta, mut lo, mut hi) = (1f32, 0f32, f32::MAX);
        let dist: Vec<f32> = row.to_vec();
        for _ in 0..50 {
            let mut sum = 0f32;
            let mut dsum = 0f32;
            for j in 0..n {
                if j != i {
                    let v = (-beta * dist[j]).exp();
                    row[j] = v;
                    sum += v;
                    dsum += v * dist[j];
                }
            }
            row[i] = 0.0;
            let sum = sum.max(1e-30);
            let h = sum.ln() + beta * dsum / sum;
            if (h - target).abs() < 1e-4 {
                break;
            }
            if h > target {
                lo = beta;
                beta = if hi == f32::MAX { beta * 2.0 } else { (beta + hi) * 0.5 };
            } else {
                hi = beta;
                beta = (beta + lo) * 0.5;
            }
        }
        let sum: f32 = row.iter().sum::<f32>().max(1e-30);
        for v in row.iter_mut() {
            *v /= sum;
        }
    });
    // Symmetrise.
    for i in 0..n {
        for j in i + 1..n {
            let v = (p[i * n + j] + p[j * n + i]) / (2.0 * n as f32);
            p[i * n + j] = v;
            p[j * n + i] = v;
        }
    }
    progress(0.2);

    let iters = 380;
    let exag_iters = 100;
    let lr = (n as f32 / 12.0).max(120.0);
    let mut vel = vec![0f32; n * 2];
    let mut gain = vec![1f32; n * 2];
    for it in 0..iters {
        let exag = if it < exag_iters { 12.0 } else { 1.0 };
        let rows: Vec<(f32, f32, f32, f32, f32)> = (0..n)
            .into_par_iter()
            .map(|i| {
                let (xi, yi) = (y[i * 2], y[i * 2 + 1]);
                let prow = &p[i * n..(i + 1) * n];
                let (mut ax, mut ay, mut rx, mut ry, mut z) = (0f32, 0f32, 0f32, 0f32, 0f32);
                for j in 0..n {
                    let dx = xi - y[j * 2];
                    let dy = yi - y[j * 2 + 1];
                    let q = 1.0 / (1.0 + dx * dx + dy * dy);
                    let pq = prow[j] * q;
                    ax += pq * dx;
                    ay += pq * dy;
                    let qq = q * q;
                    rx += qq * dx;
                    ry += qq * dy;
                    z += q;
                }
                (ax, ay, rx, ry, z - 1.0)
            })
            .collect();
        let z: f32 = rows.iter().map(|r| r.4).sum::<f32>().max(1e-12);
        let momentum = if it < exag_iters { 0.5 } else { 0.8 };
        let (mut cx, mut cy) = (0f32, 0f32);
        for i in 0..n {
            let r = rows[i];
            let g = [4.0 * (exag * r.0 - r.2 / z), 4.0 * (exag * r.1 - r.3 / z)];
            for c in 0..2 {
                let k = i * 2 + c;
                gain[k] = if (g[c] > 0.0) != (vel[k] > 0.0) { gain[k] + 0.2 } else { (gain[k] * 0.8).max(0.01) };
                vel[k] = momentum * vel[k] - lr * gain[k] * g[c];
                y[k] += vel[k];
            }
            cx += y[i * 2];
            cy += y[i * 2 + 1];
        }
        cx /= n as f32;
        cy /= n as f32;
        for i in 0..n {
            y[i * 2] -= cx;
            y[i * 2 + 1] -= cy;
        }
        if it % 20 == 0 {
            progress(0.2 + 0.7 * it as f32 / iters as f32);
        }
    }
    y
}
