//! Convolution without latency. A kernel is an impulse response cut up for it: the first samples
//! are applied directly, sample by sample, and the rest in three stages of ever larger blocks,
//! each stage starting as far into the response as its blocks are long, so that what it works
//! out at the end of a block is needed from the very next sample on and no sooner.
//!
//! A convolver can change kernels while running: the head fades over, and every stage fades
//! over the next block it finishes.

use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

/// Samples applied directly.
pub const HEAD: usize = 64;
/// Block sizes of the stages. Stage `i` covers the response from `BLOCKS[i]` up to
/// `BLOCKS[i + 1]`, and the last one all the rest.
pub const BLOCKS: [usize; 3] = [64, 512, 4096];

/// How many blocks of stage `i` a response of `len` samples needs at most.
pub fn parts_for(stage: usize, len: usize) -> usize {
    let start = BLOCKS[stage];
    let end = if stage + 1 < BLOCKS.len() { BLOCKS[stage + 1].min(len) } else { len };
    end.saturating_sub(start).div_ceil(BLOCKS[stage])
}

pub struct StageKernel {
    pub parts: usize,
    /// `parts` spectra of `BLOCKS[i] + 1` bins each.
    pub spectra: Vec<Complex32>,
}

pub struct Kernel {
    /// The response at sample 0.
    pub h0: f32,
    /// Samples 1 to `HEAD - 1`, last first, for a dot product with the input history.
    pub head: [f32; HEAD],
    pub stages: [StageKernel; 3],
    pub len: usize,
    /// The most the response amplifies any frequency: 1 for a perfect delay, a little more for
    /// a real one.
    pub peak: f32,
}

/// The transforms of the three stages, shared by all convolvers.
#[derive(Clone)]
pub struct Ffts {
    forward: [Arc<dyn RealToComplex<f32>>; 3],
    inverse: [Arc<dyn ComplexToReal<f32>>; 3],
}

impl Ffts {
    pub fn new(planner: &mut RealFftPlanner<f32>) -> Self {
        Self { forward: std::array::from_fn(|i| planner.plan_fft_forward(2 * BLOCKS[i])), inverse: std::array::from_fn(|i| planner.plan_fft_inverse(2 * BLOCKS[i])) }
    }

    /// Cuts an impulse response into a kernel.
    pub fn kernel(&self, h: &[f32]) -> Kernel {
        let at = |i: usize| h.get(i).copied().unwrap_or(0.0);
        let mut head = [0.0; HEAD];
        for j in 1..HEAD {
            head[j] = at(HEAD - j);
        }
        let stages = std::array::from_fn(|s| {
            let b = BLOCKS[s];
            let parts = parts_for(s, h.len());
            let mut spectra = vec![Complex32::default(); parts * (b + 1)];
            let mut time = vec![0.0f32; 2 * b];
            for p in 0..parts {
                for i in 0..b {
                    time[i] = at(b + p * b + i);
                }
                time[b..].fill(0.0);
                let _ = self.forward[s].process(&mut time, &mut spectra[p * (b + 1)..(p + 1) * (b + 1)]);
            }
            StageKernel { parts, spectra }
        });
        Kernel { h0: at(0), head, stages, len: h.len(), peak: 1.0 }
    }
}

struct Stage {
    b: usize,
    slots: usize,
    /// The block before and the block being filled.
    input: Vec<f32>,
    fill: usize,
    /// The spectra of the last `slots` double blocks, as a ring.
    line: Vec<Complex32>,
    at: usize,
    /// What this stage adds to the output over the block being filled.
    out: Vec<f32>,
    alt: Vec<f32>,
    acc: Vec<Complex32>,
    time: Vec<f32>,
    scratch_f: Vec<Complex32>,
    scratch_i: Vec<Complex32>,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    /// During a change of kernels: this stage has faded over already.
    on_next: bool,
}

impl Stage {
    fn new(index: usize, ffts: &Ffts, max_len: usize) -> Self {
        let b = BLOCKS[index];
        let slots = parts_for(index, max_len).max(1);
        let forward = ffts.forward[index].clone();
        let inverse = ffts.inverse[index].clone();
        Self {
            b,
            slots,
            input: vec![0.0; 2 * b],
            fill: 0,
            line: vec![Complex32::default(); slots * (b + 1)],
            at: 0,
            out: vec![0.0; b],
            alt: vec![0.0; b],
            acc: vec![Complex32::default(); b + 1],
            time: vec![0.0; 2 * b],
            scratch_f: forward.make_scratch_vec(),
            scratch_i: inverse.make_scratch_vec(),
            forward,
            inverse,
            on_next: false,
        }
    }

    fn reset(&mut self) {
        self.input.fill(0.0);
        self.fill = 0;
        self.line.fill(Complex32::default());
        self.out.fill(0.0);
    }

    /// Takes in the block just filled.
    fn analyse(&mut self) {
        let bins = self.b + 1;
        self.time.copy_from_slice(&self.input);
        self.at = (self.at + 1) % self.slots;
        let _ = self.forward.process_with_scratch(&mut self.time, &mut self.line[self.at * bins..(self.at + 1) * bins], &mut self.scratch_f);
        self.input.copy_within(self.b.., 0);
        self.fill = 0;
    }

    /// Works out what `kernel` gives over the next block, into `out` or `alt`.
    fn render(&mut self, kernel: &StageKernel, alt: bool) {
        let (b, bins) = (self.b, self.b + 1);
        let out = if alt { &mut self.alt } else { &mut self.out };
        let parts = kernel.parts.min(self.slots);
        if parts == 0 {
            out.fill(0.0);
            return;
        }
        self.acc.fill(Complex32::default());
        for p in 0..parts {
            let slot = (self.at + self.slots - p) % self.slots;
            let x = &self.line[slot * bins..(slot + 1) * bins];
            let h = &kernel.spectra[p * bins..(p + 1) * bins];
            for ((a, x), h) in self.acc.iter_mut().zip(x).zip(h) {
                *a += x * h;
            }
        }
        self.acc[0].im = 0.0;
        self.acc[b].im = 0.0;
        let _ = self.inverse.process_with_scratch(&mut self.acc, &mut self.time, &mut self.scratch_i);
        let scale = 1.0 / (2 * b) as f32;
        for (o, t) in out.iter_mut().zip(&self.time[b..]) {
            *o = t * scale;
        }
    }
}

fn dot(a: &[f32], b: &[f32; HEAD]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

pub struct Convolver {
    /// The last `HEAD` inputs, written twice so that they are always one unbroken slice.
    history: [f32; 2 * HEAD],
    write: usize,
    stages: [Stage; 3],
    current: Option<Arc<Kernel>>,
    next: Option<Arc<Kernel>>,
    queued: Option<Arc<Kernel>>,
    retired: Option<Arc<Kernel>>,
    fade: usize,
}

impl Convolver {
    /// A convolver for responses of up to `max_len` samples.
    pub fn new(ffts: &Ffts, max_len: usize) -> Self {
        Self { history: [0.0; 2 * HEAD], write: 0, stages: std::array::from_fn(|i| Stage::new(i, ffts, max_len)), current: None, next: None, queued: None, retired: None, fade: 0 }
    }

    /// Forgets everything that went in. The kernel stays.
    pub fn reset(&mut self) {
        self.history = [0.0; 2 * HEAD];
        for stage in &mut self.stages {
            stage.reset();
        }
    }

    /// The most the convolver amplifies any frequency right now, a change of kernels included.
    pub fn peak(&self) -> f32 {
        let of = |k: &Option<Arc<Kernel>>| k.as_ref().map(|k| k.peak).unwrap_or(1.0);
        of(&self.current).max(of(&self.next))
    }

    pub fn has_kernel(&self) -> bool {
        self.current.is_some()
    }

    fn begin(&mut self, kernel: Arc<Kernel>) {
        let current = self.current.as_ref().unwrap();
        for (i, stage) in self.stages.iter_mut().enumerate() {
            // A stage neither kernel reaches has nothing to fade.
            stage.on_next = current.stages[i].parts == 0 && kernel.stages[i].parts == 0;
        }
        self.fade = 0;
        self.next = Some(kernel);
    }

    /// Changes to another kernel, fading over. If a change is still under way this one waits
    /// for it; the kernel it pushes out of the queue, if any, is handed back.
    pub fn set(&mut self, kernel: Arc<Kernel>) -> Option<Arc<Kernel>> {
        if self.current.is_none() {
            self.current = Some(kernel);
            None
        } else if self.next.is_none() {
            self.begin(kernel);
            None
        } else {
            self.queued.replace(kernel)
        }
    }

    /// Starts afresh with another kernel, at once and without a fade. Hands back the kernels
    /// this lets go of.
    pub fn replace(&mut self, kernel: Arc<Kernel>) -> [Option<Arc<Kernel>>; 3] {
        self.reset();
        [self.current.replace(kernel), self.next.take(), self.queued.take()]
    }

    /// A kernel that is no longer in use, to be dropped somewhere other than the audio thread.
    pub fn take_retired(&mut self) -> Option<Arc<Kernel>> {
        self.retired.take()
    }

    /// The output at the coming sample for everything but that sample's own input.
    #[inline]
    pub fn tail(&self) -> f32 {
        let Some(current) = &self.current else { return 0.0 };
        let window = &self.history[self.write..self.write + HEAD];
        let mut t = dot(window, &current.head);
        if let Some(next) = &self.next {
            t += (dot(window, &next.head) - t) * (self.fade as f32 / HEAD as f32);
        }
        for stage in &self.stages {
            t += stage.out[stage.fill];
        }
        t
    }

    /// Takes in the sample `u` and gives the output at this sample; `tail` is what
    /// [`Convolver::tail`] gave just before.
    #[inline]
    pub fn push(&mut self, u: f32, tail: f32) -> f32 {
        let Some(current) = &self.current else { return 0.0 };
        let mut h0 = current.h0;
        if let Some(next) = &self.next {
            h0 += (next.h0 - h0) * (self.fade as f32 / HEAD as f32);
            self.fade = (self.fade + 1).min(HEAD);
        }
        self.history[self.write] = u;
        self.history[self.write + HEAD] = u;
        self.write = (self.write + 1) % HEAD;
        for i in 0..3 {
            let stage = &mut self.stages[i];
            stage.input[stage.b + stage.fill] = u;
            stage.fill += 1;
            if stage.fill == stage.b {
                self.block(i);
            }
        }
        tail + h0 * u
    }

    #[cold]
    fn block(&mut self, i: usize) {
        let stage = &mut self.stages[i];
        stage.analyse();
        let current = &self.current.as_ref().unwrap().stages[i];
        match &self.next {
            None => stage.render(current, false),
            Some(next) if stage.on_next => stage.render(&next.stages[i], false),
            Some(next) => {
                stage.render(current, false);
                stage.render(&next.stages[i], true);
                let b = stage.b as f32;
                for (j, (o, a)) in stage.out.iter_mut().zip(&stage.alt).enumerate() {
                    *o += (a - *o) * ((j as f32 + 0.5) / b);
                }
                stage.on_next = true;
            }
        }
        if self.next.is_some() && self.fade == HEAD && self.retired.is_none() && self.stages.iter().all(|s| s.on_next) {
            self.retired = self.current.replace(self.next.take().unwrap());
            if let Some(queued) = self.queued.take() {
                self.begin(queued);
            }
        }
    }
}
