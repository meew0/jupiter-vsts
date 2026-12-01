//! Offline renderer for the engine, for listening tests and benchmarks.
//!
//!     cargo run --release --no-default-features --example render -- out.wav seq=dwi secs=8 field=3
//!
//! Any `key=value` pair sets a parameter. `bench=1` only measures the speed.

use kspace::engine::seq::Seq;
use kspace::engine::{Engine, Params, Resume};
use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut path = String::from("out.wav");
    let mut p = Params::default();
    let (mut secs, mut sr, mut tempo, mut bench) = (6.0f32, 48000.0f32, 120.0f64, false);
    let mut notes: Vec<u8> = vec![45];
    let mut hold = 0.0f32;
    for a in &args {
        let Some((k, v)) = a.split_once('=') else {
            path = a.clone();
            continue;
        };
        let f = || v.parse::<f32>().unwrap_or_else(|_| panic!("bad value for {k}"));
        match k {
            "seq" => {
                p.seq = *Seq::ALL
                    .iter()
                    .find(|s| s.info().short.to_lowercase().replace(['-', ' '], "") == v.to_lowercase())
                    .unwrap_or_else(|| panic!("unknown sequence {v}"))
            }
            "secs" => secs = f(),
            "sr" => sr = f(),
            "tempo" => tempo = f() as f64,
            "bench" => bench = f() > 0.0,
            "note" => notes = v.split(',').map(|n| n.parse().unwrap()).collect(),
            "hold" => hold = f(),
            "plane" => p.plane = f() as usize,
            "tilt" => p.tilt = f(),
            "rotate" => p.rotate = f(),
            "field" => p.field = f(),
            "bore" => p.bore = f() as usize,
            "size" => p.size = f(),
            "damping" => p.damping = f(),
            "rattle" => p.rattle = f(),
            "gradient" => p.gradient = f(),
            "slew" => p.slew = f(),
            "keytrack" => p.keytrack = f() > 0.0,
            "octave" => p.octave = f() as i32,
            "tune" => p.tune = f(),
            "tr" => p.tr_mult = f(),
            "sync" => {
                p.sync = true;
                p.sync_beats = f()
            }
            "train" => p.train = f(),
            "bw" => p.bandwidth = f(),
            "prep" => p.prep = f(),
            "pos" => p.position = f(),
            "evolve" => p.evolve = f(),
            "oneshot" => p.one_shot = f() > 0.0,
            "resume" => p.resume = [Resume::Off, Resume::Notes, Resume::Song][(f() as usize).min(2)],
            "irpart" => p.ir_part = f() as u8,
            "group" => p.group = f() as u32,
            "listen" => p.listen = f(),
            "room" => p.room = f(),
            "width" => p.width = f(),
            "gain" => p.gain = f(),
            "velsens" => p.vel_sens = f(),
            "layers" => {
                for (i, x) in v.split(',').enumerate() {
                    p.layers[i] = x.parse().unwrap()
                }
            }
            "coils" => {
                for (i, x) in v.split(',').enumerate() {
                    p.coils[i] = x.parse().unwrap()
                }
            }
            _ => panic!("unknown parameter {k}"),
        }
    }
    if hold <= 0.0 {
        hold = secs - 0.5;
    }

    let mut eng = Engine::new(sr);
    let total = (secs * sr) as usize;
    let off_at = (hold * sr) as usize;
    let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
    for &n in &notes {
        eng.note_on(n, 0.8);
    }
    let block = 256;
    let start = std::time::Instant::now();
    let mut pos = 0;
    while pos < total {
        let end = (pos + block).min(total);
        if pos <= off_at && off_at < end {
            for &n in &notes {
                eng.note_off(n);
            }
        }
        eng.process(&p, tempo, &mut l[pos..end], &mut r[pos..end]);
        pos = end;
    }
    let el = start.elapsed().as_secs_f64();
    let peak = l.iter().chain(r.iter()).fold(0.0f32, |a, &b| a.max(b.abs()));
    let rms = (l.iter().map(|x| x * x).sum::<f32>() / total as f32).sqrt();
    println!(
        "{:<10} {} voice(s): {:.1}x realtime ({:.2}% of one core), peak {:.1} dBFS, rms {:.1} dBFS",
        p.seq.info().short,
        notes.len(),
        secs as f64 / el,
        100.0 * el / secs as f64,
        20.0 * peak.max(1e-9).log10(),
        20.0 * rms.max(1e-9).log10()
    );
    if bench {
        return;
    }

    let mut f = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
    let data = (total * 4) as u32;
    f.write_all(b"RIFF").unwrap();
    f.write_all(&(36 + data).to_le_bytes()).unwrap();
    f.write_all(b"WAVEfmt ").unwrap();
    f.write_all(&16u32.to_le_bytes()).unwrap();
    f.write_all(&1u16.to_le_bytes()).unwrap();
    f.write_all(&2u16.to_le_bytes()).unwrap();
    f.write_all(&(sr as u32).to_le_bytes()).unwrap();
    f.write_all(&(sr as u32 * 4).to_le_bytes()).unwrap();
    f.write_all(&4u16.to_le_bytes()).unwrap();
    f.write_all(&16u16.to_le_bytes()).unwrap();
    f.write_all(b"data").unwrap();
    f.write_all(&data.to_le_bytes()).unwrap();
    for i in 0..total {
        for x in [l[i], r[i]] {
            f.write_all(&((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).unwrap();
        }
    }
}
