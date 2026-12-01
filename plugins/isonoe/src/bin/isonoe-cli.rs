//! Offline tools: render a file through the chain, make test signals, measure how much of a
//! file's energy sits on the notes of a key, and time the engine.
//!
//!   isonoe-cli gen noise|chord|drums|cluster|voice out.wav
//!   isonoe-cli render in.wav out.wav [key=value ...]
//!   isonoe-cli measure file.wav [root=0 scale=major]
//!   isonoe-cli bench [key=value ...]

use std::f32::consts::TAU;
use std::time::Instant;

use isonoe::dsp::resonator::ResMode;
use isonoe::dsp::spectral::{Residual, ShiftMode};
use isonoe::dsp::{Chain, Settings};
use isonoe::scales::{hz_to_pitch, rotate, NoteMode, Rounding, NOTE_NAMES, SCALES};
use realfft::RealFftPlanner;

const SR: f32 = 48000.0;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
    }
}

fn generate(kind: &str, seconds: f32) -> (Vec<f32>, Vec<f32>) {
    let n = (seconds * SR) as usize;
    let mut rng = Rng(0x9e3779b97f4a7c15);
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    match kind {
        "noise" => {
            for i in 0..n {
                l[i] = rng.next() * 0.2;
                r[i] = rng.next() * 0.2;
            }
        }
        // Three saw notes, each a different way out of tune, with a little vibrato.
        "chord" => {
            for (j, note) in [57.3f32, 60.45, 64.6, 67.25].iter().enumerate() {
                let mut ph = 0.0f32;
                for i in 0..n {
                    let t = i as f32 / SR;
                    let f = 440.0 * ((note + 0.15 * (TAU * (4.5 + j as f32 * 0.4) * t).sin() - 69.0) / 12.0).exp2();
                    ph = (ph + f / SR).fract();
                    let mut v = 0.0;
                    for h in 1..=12 {
                        v += (TAU * ph * h as f32).sin() / h as f32;
                    }
                    let pan = j as f32 / 3.0;
                    l[i] += v * 0.08 * (1.0 - pan * 0.6);
                    r[i] += v * 0.08 * (0.4 + pan * 0.6);
                }
            }
        }
        // Kick, snare and hat at 120 bpm.
        "drums" => {
            let step = (SR * 0.125) as usize;
            for s in 0..n / step {
                let at = s * step;
                let kick = s % 8 == 0 || s % 8 == 5;
                let snare = s % 8 == 4;
                for i in 0..step.min(n - at) {
                    let t = i as f32 / SR;
                    let mut v = rng.next() * 0.08 * (-t * 90.0).exp();
                    if kick {
                        v += (TAU * (48.0 * t + 14.0 * (1.0 - (-t * 40.0).exp()))).sin() * 0.6 * (-t * 9.0).exp();
                    }
                    if snare {
                        v += rng.next() * 0.3 * (-t * 22.0).exp() + (TAU * 187.0 * t).sin() * 0.25 * (-t * 30.0).exp();
                    }
                    l[at + i] = v;
                    r[at + i] = v;
                }
            }
        }
        // Steady sines at arbitrary, unrelated frequencies.
        "cluster" => {
            for f in [173.0f32, 291.0, 367.0, 455.0, 612.0, 803.0, 1117.0, 1490.0, 2230.0] {
                for i in 0..n {
                    let v = (TAU * f * i as f32 / SR).sin() * 0.06;
                    l[i] += v;
                    r[i] += v;
                }
            }
        }
        // One gliding, vibrato-laden harmonic tone with breath noise.
        "voice" => {
            let mut ph = 0.0f32;
            for i in 0..n {
                let t = i as f32 / SR;
                let note = 55.0 + 7.0 * (t * 0.5).fract() + 0.3 * (TAU * 5.5 * t).sin();
                ph = (ph + 440.0 * ((note - 69.0) / 12.0).exp2() / SR).fract();
                let mut v = rng.next() * 0.01;
                for h in 1..=16 {
                    v += (TAU * ph * h as f32).sin() / (h as f32).powf(1.3) * 0.2;
                }
                l[i] = v;
                r[i] = v;
            }
        }
        // A chord with drums over it.
        "band" => {
            let (cl, cr) = generate("chord", seconds);
            let (dl, _) = generate("drums", seconds);
            for i in 0..n {
                l[i] = cl[i] + dl[i] * 0.5;
                r[i] = cr[i] + dl[i] * 0.5;
            }
        }
        // "saws:57.3,60.45" plays steady saw notes; "sines:..." steady sines.
        other => {
            let (shape, notes) = other.split_once(':').unwrap_or_else(|| panic!("unknown signal {other}"));
            for note in notes.split(',').map(|v| v.parse::<f32>().unwrap()) {
                let f = 440.0 * ((note - 69.0) / 12.0).exp2();
                for i in 0..n {
                    let ph = (f * i as f32 / SR).fract();
                    let mut v = 0.0;
                    for h in 1..=if shape == "saws" { 12 } else { 1 } {
                        v += (TAU * ph * h as f32).sin() / h as f32;
                    }
                    l[i] += v * 0.08;
                    r[i] += v * 0.08;
                }
            }
        }
    }
    (l, r)
}

fn read(path: &str) -> (Vec<f32>, Vec<f32>, f32) {
    let mut reader = hound::WavReader::open(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let spec = reader.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().map(|s| s.unwrap()).collect(),
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader.samples::<i32>().map(|s| s.unwrap() as f32 * scale).collect()
        }
    };
    let ch = spec.channels as usize;
    let l = samples.iter().step_by(ch).copied().collect();
    let r = samples.iter().skip(ch.min(2) - 1).step_by(ch).copied().collect();
    (l, r, spec.sample_rate as f32)
}

fn write(path: &str, l: &[f32], r: &[f32], sr: f32) {
    let spec = hound::WavSpec { channels: 2, sample_rate: sr as u32, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..l.len() {
        w.write_sample(l[i]).unwrap();
        w.write_sample(r[i]).unwrap();
    }
    w.finalize().unwrap();
}

fn note_index(s: &str) -> usize {
    s.parse().unwrap_or_else(|_| NOTE_NAMES.iter().position(|n| n.eq_ignore_ascii_case(s)).unwrap_or_else(|| panic!("unknown note {s}")))
}

fn scale_mask(s: &str) -> u16 {
    let wanted = s.replace('_', " ").to_lowercase();
    SCALES.iter().find(|sc| sc.name.to_lowercase() == wanted).unwrap_or_else(|| panic!("unknown scale {s}")).mask
}

fn settings(args: &[String]) -> Settings {
    let mut s = Settings::default();
    let (mut root, mut mask) = (0, SCALES[0].mask);
    let mut timbre = isonoe::scales::Timbre { count: 1, slope: 0.0, even: 1.0, stretch: 1.0, force: 0.0 };
    for a in args {
        let (k, v) = a.split_once('=').unwrap_or_else(|| panic!("expected key=value, got {a}"));
        let f = || v.parse::<f32>().unwrap_or_else(|_| panic!("{k}: not a number: {v}"));
        match k {
            "root" => root = note_index(v),
            "scale" => mask = scale_mask(v),
            "rounding" => s.map.rounding = match v { "up" => Rounding::Up, "down" => Rounding::Down, "smart" => Rounding::Smart, _ => Rounding::Nearest },
            "route" => {
                for pair in v.split(',') {
                    let (from, by) = pair.split_once(':').expect("route=C:2,E:-1");
                    s.map.route[note_index(from)] = by.parse().unwrap();
                }
            }
            "hold" => v.split(',').for_each(|n| s.map.mode[note_index(n)] = NoteMode::Hold),
            "mutes" => v.split(',').for_each(|n| s.map.mode[note_index(n)] = NoteMode::Mute),
            "shift" => s.shift = match v { "off" => None, "notes" => Some(ShiftMode::Notes), _ => Some(ShiftMode::Partials) },
            "quality" => s.quality = f() as usize,
            "transpose" => s.transpose = f(),
            "feel" => s.feel = f(),
            "threshold" => s.threshold_cents = f(),
            "glide" => s.glide_ms = f(),
            "purify" => s.purify = f(),
            "focus" => s.focus = f(),
            "onset" => s.onset_ms = f(),
            "residual" => s.residual = match v { "snap" => Residual::Snap, "mute" => Residual::Mute, _ => Residual::Keep },
            "voices" => s.voices = f() as usize,
            "lo" => s.lo_hz = f(),
            "hi" => s.hi_hz = f(),
            "outside" => s.outside_mute = v == "mute",
            "res" => s.res_mode = if v == "string" { ResMode::String } else { ResMode::Modal },
            "resmix" => s.res_mix = f(),
            "decay" => s.decay = f(),
            "keytrack" => s.keytrack = f(),
            "tone" => s.tone = f(),
            "spread" => s.spread = f(),
            "morph" => s.morph = f(),
            "gate" => s.gate_db = Some(f()),
            "mix" => s.mix = f(),
            "gain" => s.gain = 10f32.powf(f() / 20.0),
            "limiter" => s.limiter = v != "off",
            "ref" => s.ref_hz = f(),
            "tune" => s.tune_cents = f(),
            // notes=48,55 lands on exact notes; harmonics=8 slope=1 even=0.5 stretch=1 shape them.
            "notes" => {
                let mut set = s.map.exact.unwrap_or_default();
                v.split(',').for_each(|n| set.set(n.parse().unwrap(), true));
                s.map.exact = Some(set);
            }
            "harmonics" => timbre.count = f() as u8,
            "slope" => timbre.slope = f(),
            "even" => timbre.even = f(),
            "stretch" => timbre.stretch = f(),
            "force" => timbre.force = f(),
            other => panic!("unknown setting {other}"),
        }
    }
    s.map.allowed = rotate(mask, root);
    s.map.timbre = Some(timbre);
    s
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

/// The share of the energy between 150 Hz and 8 kHz that lies within 20 cents of an allowed note.
fn in_key(x: &[f32], sr: f32, allowed: u16) -> f32 {
    let n = 32768;
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(n);
    let mut power = vec![0.0f64; n / 2 + 1];
    let mut buf = vec![0.0f32; n];
    let mut spec = fft.make_output_vec();
    let mut at = 0;
    while at + n <= x.len() {
        for i in 0..n {
            buf[i] = x[at + i] * (0.5 - 0.5 * (TAU * i as f32 / n as f32).cos());
        }
        fft.process(&mut buf, &mut spec).unwrap();
        for k in 0..=n / 2 {
            power[k] += spec[k].norm_sqr() as f64;
        }
        at += n / 2;
    }
    let (mut inside, mut total) = (0.0, 0.0);
    for k in 1..n / 2 {
        let f = k as f32 * sr / n as f32;
        if !(150.0..8000.0).contains(&f) {
            continue;
        }
        let p = hz_to_pitch(f);
        let near = p.round();
        total += power[k];
        if (p - near).abs() < 0.2 && allowed & (1 << (near as i32).rem_euclid(12)) != 0 {
            inside += power[k];
        }
    }
    (inside / total.max(1e-30)) as f32
}

fn run(l: &mut [f32], r: &mut [f32], sr: f32, s: &Settings, block: usize) {
    let mut chain = Chain::new(sr);
    for (cl, cr) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
        chain.process(cl, cr, s, |_, _| {});
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("gen") => {
            let (l, r) = generate(&args[1], args.get(3).and_then(|s| s.parse().ok()).unwrap_or(6.0));
            write(&args[2], &l, &r, SR);
        }
        Some("render") => {
            let (mut l, mut r, sr) = read(&args[1]);
            let s = settings(&args[3..]);
            let before = (rms(&l), in_key(&l, sr, s.map.allowed));
            let latency = Chain::new(sr).latency(&s) as usize;
            // Play the tail out and drop the latency so input and output line up.
            l.extend(std::iter::repeat(0.0).take(latency));
            r.extend(std::iter::repeat(0.0).take(latency));
            run(&mut l, &mut r, sr, &s, 512);
            l.drain(..latency);
            r.drain(..latency);
            let peak = l.iter().chain(r.iter()).fold(0.0f32, |a, b| a.max(b.abs()));
            if let Some(reference) = std::env::var_os("ISONOE_DIFF") {
                let (rl, _, _) = read(reference.to_str().unwrap());
                let diff: Vec<f32> = l.iter().zip(&rl).map(|(a, b)| a - b).collect();
                println!("difference from {:?}: {:.1} dB rms", reference, db(rms(&diff)));
            }
            println!("in  {:6.1} dB rms, {:5.1} % in key", db(before.0), before.1 * 100.0);
            println!("out {:6.1} dB rms, {:5.1} % in key, peak {:.1} dB, latency {} samples", db(rms(&l)), in_key(&l, sr, s.map.allowed) * 100.0, db(peak), latency);
            write(&args[2], &l, &r, sr);
        }
        Some("measure") => {
            let (l, _, sr) = read(&args[1]);
            let s = settings(&args[2..]);
            println!("{:6.1} dB rms, {:5.1} % in key", db(rms(&l)), in_key(&l, sr, s.map.allowed) * 100.0);
        }
        Some("bench") => {
            let s = settings(&args[1..]);
            for sr in [48000.0f32, 96000.0] {
                let seconds = 30.0;
                let (mut l, mut r) = generate("noise", seconds * sr / SR);
                let (cl, _) = generate("chord", seconds * sr / SR);
                for i in 0..l.len() {
                    l[i] += cl[i];
                    r[i] += cl[i];
                }
                let t = Instant::now();
                run(&mut l, &mut r, sr, &s, 256);
                let took = t.elapsed().as_secs_f32();
                println!("{:.0} Hz: {:.2} % of one core ({:.0}x real time)", sr, took / seconds * 100.0, seconds / took);
            }
        }
        _ => eprintln!("usage: isonoe-cli gen|render|measure|bench ..."),
    }
}
