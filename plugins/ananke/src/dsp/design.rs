//! From a plan of delays to a kernel, and the thread that does this away from the audio.
//!
//! The response of a line that only delays is all phase: at every frequency the magnitude is 1
//! and the phase is the integral of the delay up to that frequency. Writing that spectrum down
//! and transforming it back gives the impulse response, a chirp that starts when the first
//! frequency arrives and ends with the last.

use std::f64::consts::TAU;
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{bounded, Receiver, Sender};
use realfft::num_complex::Complex32;
use realfft::RealFftPlanner;

use super::conv::{Ffts, Kernel};
use super::LATENCY;
use super::curve::{Kind, KernelSpec, Plan};

pub struct Designer {
    planner: RealFftPlanner<f32>,
    ffts: Ffts,
}

impl Default for Designer {
    fn default() -> Self {
        Self::new()
    }
}

impl Designer {
    pub fn new() -> Self {
        let mut planner = RealFftPlanner::new();
        let ffts = Ffts::new(&mut planner);
        Self { planner, ffts }
    }

    pub fn ffts(&self) -> &Ffts {
        &self.ffts
    }

    /// The impulse response for a spec, no longer than `cap` samples.
    pub fn impulse(&mut self, spec: &KernelSpec, cap: usize) -> Vec<f32> {
        self.impulse_and_peak(spec, cap).0
    }

    /// The impulse response for a spec, and the most it amplifies any frequency. A pure delay
    /// would amplify nothing, but a response cut to a finite length is not quite one, and
    /// whatever feeds its output back has to know by how much.
    pub fn impulse_and_peak(&mut self, spec: &KernelSpec, cap: usize) -> (Vec<f32>, f32) {
        let plan = Plan::new(spec);
        let sr = spec.sr as f64;
        let path = matches!(spec.kind, Kind::Path { .. });
        let lead = if path { LATENCY } else { 0 };
        let longest = plan.longest() * sr + lead as f64;
        // Room after the last arrival for what the steps and fractions of a sample smear out.
        // A loop gets more: what is cut off there detunes it.
        let room = 192 + (longest * if path { 0.03 } else { 0.6 }) as usize;
        let len = ((longest.ceil() as usize) + room).min(cap).max(8);
        // A loop is short, but its tuning hangs on the integral of the delay up to its
        // fundamental, so its spectrum is laid out a good deal finer than its length asks for.
        let n = (len + len / 4 + 1024).max(if path { 0 } else { (0.5 * sr) as usize }).next_power_of_two();
        let mut taus: Vec<f64> = (0..=n / 2).map(|k| plan.tau(k as f64 * sr / n as f64) * sr).collect();
        if path {
            whole_cycles(&mut taus, n);
            // The head start that keeps the response causal (see `LATENCY`).
            for t in &mut taus {
                *t += lead as f64;
            }
        }
        let step = TAU / n as f64;
        end_on_a_half_turn(&mut taus, step);
        let mut spectrum = vec![Complex32::default(); n / 2 + 1];
        let mut phase = 0.0f64;
        spectrum[0] = Complex32::new(1.0, 0.0);
        for k in 1..=n / 2 {
            phase = (phase + 0.5 * (taus[k - 1] + taus[k]) * step) % TAU;
            spectrum[k] = Complex32::new(phase.cos() as f32, -phase.sin() as f32);
        }
        spectrum[n / 2].im = 0.0;
        let mut h = vec![0.0f32; n];
        let _ = self.planner.plan_fft_inverse(n).process(&mut spectrum, &mut h);
        h.truncate(len);
        let scale = 1.0 / n as f32;
        let fade = 64.min(len / 2);
        for (i, v) in h.iter_mut().enumerate() {
            let left = len - i;
            *v *= scale * if left <= fade { left as f32 / fade as f32 } else { 1.0 };
        }
        if !path {
            // A loop feeds its output straight back in, so it must not need the sample it is
            // about to be given.
            h[0] = 0.0;
        }
        // Looked at finely enough that no peak hides between two bins.
        let m = (if path { 2 } else { 8 } * len).next_power_of_two();
        let mut padded = h.clone();
        padded.resize(m, 0.0);
        spectrum.resize(m / 2 + 1, Complex32::default());
        let _ = self.planner.plan_fft_forward(m).process(&mut padded, &mut spectrum);
        let peak = spectrum.iter().map(|c| c.norm_sqr()).fold(0.0, f32::max).sqrt();
        (h, peak)
    }

    pub fn kernel(&mut self, spec: &KernelSpec, cap: usize) -> Kernel {
        let (h, peak) = self.impulse_and_peak(spec, cap);
        Kernel { peak: peak.max(1.0) * 1.002, ..self.ffts.kernel(&h) }
    }
}

/// Makes sure that whatever arrives at once arrives in phase.
///
/// The delays (in samples, one per bin of an `n`-point transform) say when each frequency
/// arrives but not with which phase; that follows from all the delay below it. A band that is not
/// delayed at all comes through as it went in only if the phase it has gathered is a whole number
/// of turns. Otherwise it is turned by a constant angle, which no line can do without knowing the
/// future: half its energy would lie before the start of the response and be lost. So every
/// stretch of delayed frequencies that ends in an undelayed band is scaled, by a hair, to hold a
/// whole number of cycles.
fn whole_cycles(taus: &mut [f64], n: usize) {
    let at_once = |t: f64| t < 0.5;
    let mut start = 0;
    for k in 0..taus.len() {
        if !at_once(taus[k]) {
            continue;
        }
        if k > start {
            let stretch = &mut taus[start..k];
            // The stretch borders on zero at its far end, and at its near end too unless it
            // begins the spectrum.
            let inner: f64 = stretch.iter().sum();
            let cycles = (inner - if start == 0 { 0.5 * stretch[0] } else { 0.0 }) / n as f64;
            let factor = if cycles < 0.5 { 0.0 } else { cycles.round() / cycles };
            for t in stretch {
                *t *= factor;
            }
        }
        taus[k] = 0.0;
        start = k + 1;
    }
}

/// Makes the phase at the top of the spectrum come to a whole number of half turns.
///
/// At half the sample rate a real response can only be in phase or in antiphase. If the delays
/// add up to anything else there, the spectrum has a break at that point, and the response
/// overshoots around it: by a sixth and more, which in a loop that feeds back nearly all of
/// what comes out is enough to make it ring for ever. So the delays in the top fifth of the
/// spectrum are stretched by a few samples, smoothly, until the sum fits.
fn end_on_a_half_turn(taus: &mut [f64], step: f64) {
    use std::f64::consts::PI;
    let last = taus.len() - 1;
    let phase: f64 = (1..=last).map(|k| 0.5 * (taus[k - 1] + taus[k]) * step).sum();
    let missing = (PI - phase % PI) % PI;
    if missing < 1e-6 {
        return;
    }
    let from = last * 4 / 5;
    let bump = |k: usize| 1.0 - (TAU * (k - from) as f64 / (last - from) as f64).cos();
    let area: f64 = (from + 1..=last).map(|k| 0.5 * (bump(k - 1) + bump(k)) * step).sum();
    for k in from..=last {
        taus[k] += missing / area * bump(k);
    }
}

pub struct Request {
    pub slot: usize,
    /// A second slot that takes the same kernel.
    pub also: Option<usize>,
    pub serial: u64,
    pub spec: KernelSpec,
    pub cap: usize,
}

pub struct Reply {
    pub slot: usize,
    pub also: Option<usize>,
    pub serial: u64,
    pub kernel: Arc<Kernel>,
}

/// The audio thread's end of the design thread. Dropping it ends the thread.
pub struct Worker {
    requests: Sender<Request>,
    replies: Receiver<Reply>,
    trash: Sender<Arc<Kernel>>,
}

impl Worker {
    pub fn new() -> Self {
        let (requests, todo) = bounded::<Request>(64);
        let (done, replies) = bounded::<Reply>(64);
        let (trash, bin) = bounded::<Arc<Kernel>>(256);
        let _ = std::thread::Builder::new().name("ananke-design".into()).spawn(move || {
            let mut designer = Designer::new();
            while let Ok(request) = todo.recv() {
                let kernel = Arc::new(designer.kernel(&request.spec, request.cap));
                if done.send(Reply { slot: request.slot, also: request.also, serial: request.serial, kernel }).is_err() {
                    break;
                }
                // Kernels the audio thread is done with are dropped here.
                while bin.try_recv().is_ok() {}
            }
        });
        Self { requests, replies, trash }
    }

    /// Asks for a kernel. False if the queue is full.
    pub fn ask(&self, request: Request) -> bool {
        self.requests.try_send(request).is_ok()
    }

    pub fn poll(&self) -> Option<Reply> {
        self.replies.try_recv().ok()
    }

    /// Waits for a reply; for rendering offline and for starting up, never while playing live.
    pub fn wait(&self) -> Option<Reply> {
        self.replies.recv_timeout(Duration::from_secs(10)).ok()
    }

    /// Hands a kernel over to be dropped. If the bin is full it comes back.
    pub fn discard(&self, kernel: Arc<Kernel>) -> Option<Arc<Kernel>> {
        self.trash.try_send(kernel).err().map(|e| e.into_inner())
    }
}

impl Default for Worker {
    fn default() -> Self {
        Self::new()
    }
}
