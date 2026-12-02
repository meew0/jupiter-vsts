//! Renders through the engine without a host, or times it.
//!
//!   cargo run --release -p ananke --example render -- out.wav [in.wav] [key=value ...]
//!   cargo run --release -p ananke --example render -- bench
//!
//! Without an input file the input is a click every half second. Keys: mode (path, resonator),
//! law (whistler, nose, pulsar, pipe, spring, swell, even), shape, reverse, lo, hi, steps (off,
//! semi, scale, oct), turn (steps in turn: 0 or 1), wrap, root, distance (seconds), anchor (Hz),
//! echo (seconds), feedback, damping, stereo, stiffness, note, mix, secs.

use std::time::Instant;

use ananke::dsp::curve::{Law, Spacing, Steps};
use ananke::dsp::{Engine, Mode, Settings};

const SR: f32 = 48000.0;

fn bench() {
    for (name, s) in [
        ("path, half a second", Settings { distance: 0.5, ..Settings::default() }),
        ("path, four seconds, echo, two distances", Settings { distance: 4.0, feedback: 0.6, stereo: 0.5, ..Settings::default() }),
        ("resonator, six notes", Settings { mode: Mode::Resonator, notes: [36, 43, 48, 52, 55, 60], count: 6, feedback: 0.7, ..Settings::default() }),
    ] {
        let mut engine = Engine::new(SR);
        engine.offline = true;
        let mut seed = 1u32;
        let mut l: Vec<f32> = (0..SR as usize * 10)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed >> 8) as f32 / (1u32 << 23) as f32 * 0.2 - 0.1
            })
            .collect();
        let mut r = l.clone();
        engine.process(&mut l[..4800], &mut r[..4800], &s, |_, _| {});
        let start = Instant::now();
        for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
            engine.process(a, b, &s, |_, _| {});
        }
        println!("{name}: {:.2} % of one core", start.elapsed().as_secs_f64() / 10.0 * 100.0);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("bench") {
        return bench();
    }
    let Some(out) = args.first() else {
        eprintln!("usage: render out.wav [in.wav] [key=value ...] | render bench");
        std::process::exit(2);
    };
    let mut s = Settings::default();
    let (mut secs, mut input) = (4.0f32, None);
    for arg in &args[1..] {
        let Some((key, value)) = arg.split_once('=') else {
            input = Some(arg.clone());
            continue;
        };
        let number = value.parse::<f32>().unwrap_or(0.0);
        match key {
            "mode" => s.mode = if value.starts_with('r') { Mode::Resonator } else { Mode::Path },
            "law" => {
                s.curve.law = match value {
                    "nose" => Law::Nose,
                    "pulsar" => Law::Pulsar,
                    "pipe" => Law::Pipe,
                    "spring" => Law::Spring,
                    "swell" => Law::Swell,
                    "even" => Law::Even,
                    _ => Law::Whistler,
                }
            }
            "shape" => s.curve.shape = number,
            "reverse" => s.curve.reverse = number != 0.0,
            "lo" => s.curve.lo = number,
            "hi" => s.curve.hi = number,
            "steps" => {
                s.curve.steps = match value {
                    "semi" => Steps::Semitones,
                    "scale" => Steps::Scale,
                    "oct" => Steps::Octaves,
                    _ => Steps::Off,
                }
            }
            "turn" => s.curve.spacing = if number != 0.0 { Spacing::Even } else { Spacing::Curve },
            "wrap" => s.curve.wrap = number != 0.0,
            "root" => s.curve.root = number as u8 % 12,
            "distance" => s.distance = number,
            "anchor" => s.anchor = Some(number),
            "echo" => s.echo = number,
            "feedback" => s.feedback = number,
            "damping" => s.damping = number,
            "stereo" => s.stereo = number,
            "stiffness" => s.stiffness = number,
            "note" => s.notes[0] = number as u8,
            "mix" => s.mix = number,
            "secs" => secs = number,
            _ => eprintln!("unknown key {key}"),
        }
    }
    let (mut l, mut r) = match input {
        Some(path) => {
            let mut reader = hound::WavReader::open(&path).expect("cannot open the input");
            let spec = reader.spec();
            let scale = if spec.sample_format == hound::SampleFormat::Float { 1.0 } else { 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32 };
            let samples: Vec<f32> = if spec.sample_format == hound::SampleFormat::Float { reader.samples::<f32>().map(|v| v.unwrap()).collect() } else { reader.samples::<i32>().map(|v| v.unwrap() as f32 * scale).collect() };
            let channels = spec.channels as usize;
            let mut l: Vec<f32> = samples.iter().step_by(channels).copied().collect();
            let mut r: Vec<f32> = samples.iter().skip(channels - 1).step_by(channels).copied().collect();
            // Room for the tail.
            l.resize(l.len() + (secs * SR) as usize, 0.0);
            r.resize(l.len(), 0.0);
            (l, r)
        }
        None => {
            let l: Vec<f32> = (0..(secs * SR) as usize).map(|i| if i % (SR as usize / 2) == 0 { 0.9 } else { 0.0 }).collect();
            (l.clone(), l)
        }
    };
    let mut engine = Engine::new(SR);
    engine.offline = true;
    for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
        engine.process(a, b, &s, |_, _| {});
    }
    let mut writer = hound::WavWriter::create(out, hound::WavSpec { channels: 2, sample_rate: SR as u32, bits_per_sample: 32, sample_format: hound::SampleFormat::Float }).expect("cannot create the output");
    for (a, b) in l.iter().zip(&r) {
        writer.write_sample(*a).unwrap();
        writer.write_sample(*b).unwrap();
    }
    writer.finalize().unwrap();
}
