//! Command line helper: scan folders into the Taygete library and inspect the result.

use std::io::Write;
use std::time::Instant;

use taygete::library;
use taygete::model::Category;

const COLORS: [[u8; 3]; 9] = [
    [255, 77, 94], [255, 159, 67], [255, 214, 92], [92, 220, 140], [64, 200, 224],
    [86, 140, 255], [168, 120, 255], [240, 120, 210], [150, 160, 180],
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let h = library::global();
    match args.first().map(|s| s.as_str()) {
        Some("scan") => {
            let force = args.iter().any(|a| a == "--force");
            {
                let mut c = h.config.lock();
                for a in args[1..].iter().filter(|a| !a.starts_with("--")) {
                    let p = std::fs::canonicalize(a).expect("folder not found").to_string_lossy().to_string();
                    if !c.roots.contains(&p) {
                        c.roots.push(p);
                    }
                }
            }
            h.save_config();
            let t = Instant::now();
            let hh = h.clone();
            let th = std::thread::spawn(move || hh.scan_blocking(force));
            while !th.is_finished() {
                std::thread::sleep(std::time::Duration::from_millis(1000));
                let s = h.scan_status();
                eprint!("\r{} {}/{}        ", s.phase, s.done, s.total);
            }
            eprintln!("\n{} [{:.1}s]", th.join().unwrap(), t.elapsed().as_secs_f32());
        }
        #[cfg(target_os = "linux")]
        Some("dragtest") => {
            // Simulate dragging a file to a root position: dragtest <file> <x> <y> (X11 only)
            let path = std::fs::canonicalize(&args[1]).expect("file not found");
            let (x, y): (i16, i16) = (args[2].parse().unwrap(), args[3].parse().unwrap());
            let script = (0..=10).map(|i| (x - 50 + i * 5, y - 30 + i * 3)).collect();
            println!("{:?}", taygete::dragout::drag_file(&path, Some(script)));
        }
        Some("bwpreset") => {
            // Write a Bitwig Drum Machine preset from a random kit: bwpreset <out> [seed]
            use taygete::model::*;
            use taygete::presets;
            let lib = h.get();
            let seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
            let mut rng = fastrand::Rng::with_seed(seed);
            let all: Vec<u32> = (0..lib.len() as u32).collect();
            let mut p = Project::default();
            p.name = format!("Taygete Test Kit {seed}");
            for i in 0..NUM_SLOTS {
                if seed % 2 == 0 && i == 5 {
                    continue; // leave a gap to exercise pad removal
                }
                if let Some(idx) = presets::random_of_category(&lib, &all, SLOT_ROLES[i], &mut rng) {
                    p.slots[i].sample = Some(presets::sample_ref(&lib, idx));
                }
            }
            p.slots[0].pitch = -3.0;
            p.slots[1].pan = 0.5;
            p.slots[1].decay = 0.6;
            p.slots[2].start = 0.1;
            p.slots[2].end = 0.7;
            p.slots[3].volume = 0.5;
            p.slots[4].reverse = true;
            p.slots[6].mute = true;
            p.slots[7].poly = false;
            p.slots[3].mute_group = 1;
            p.slots[4].mute_group = 1;
            p.slots[3].cut_lo = 0.4;
            p.slots[0].cut_hi = 0.7;
            p.slots[1].cut_lo = 0.2;
            p.slots[1].cut_hi = 0.8;
            let bytes = taygete::bitwig::kit_preset(&p, &|path| h.store.get(path)).expect("preset generation failed");
            std::fs::write(&args[1], &bytes).unwrap();
            println!("wrote {} ({} bytes)", args[1], bytes.len());
        }
        Some("relayout") => {
            let t = Instant::now();
            println!("{} [{:.1}s]", h.scan_with(false, true), t.elapsed().as_secs_f32());
        }
        Some("render") => {
            // Build a random kit, play a factory beat and write the result to a WAV file.
            use taygete::engine::{render_offline, Snapshot};
            use taygete::model::*;
            use taygete::presets;
            let lib = h.get();
            let which: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
            let mut rng = fastrand::Rng::with_seed(7 + which as u64);
            let mut p = Project::default();
            presets::apply_factory(&mut p, &presets::FACTORY[which % presets::FACTORY.len()]);
            let all: Vec<u32> = (0..lib.len() as u32).collect();
            let mut snap = Snapshot::default();
            for i in 0..NUM_SLOTS {
                if let Some(idx) = presets::random_of_category(&lib, &all, SLOT_ROLES[i], &mut rng) {
                    let r = presets::sample_ref(&lib, idx);
                    println!("  slot {} {:7} {}", i + 1, r.category.label(), r.name);
                    snap.samples[i] = h.store.get(&r.path);
                    p.slots[i].sample = Some(r);
                }
            }
            p.slots[1].send = [0.4, 0.0];
            p.slots[3].send = [0.0, 0.3];
            p.slots[3].wander = 0.5;
            p.master.crunch_on = true;
            snap.project = p.clone();
            let t = Instant::now();
            let (l, r) = render_offline(snap, 4, 48000.0, 2.0);
            let secs = l.len() as f32 / 48000.0;
            let peak = l.iter().chain(&r).fold(0f32, |m, v| m.max(v.abs()));
            let rms = (l.iter().map(|v| v * v).sum::<f32>() / l.len() as f32).sqrt();
            println!("{} @ {} bpm: {:.1}s rendered in {:.0} ms ({:.0}x realtime), peak {:.3}, rms {:.4}, finite {}",
                p.name, p.tempo, secs, t.elapsed().as_secs_f32() * 1000.0, secs / t.elapsed().as_secs_f32(), peak, rms,
                l.iter().chain(&r).all(|v| v.is_finite()));
            let out = args.get(1).cloned().unwrap_or_else(|| "beat.wav".into());
            let spec = hound::WavSpec { channels: 2, sample_rate: 48000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
            let mut w = hound::WavWriter::create(&out, spec).unwrap();
            for (a, b) in l.iter().zip(&r) {
                w.write_sample((a.clamp(-1.0, 1.0) * 32767.0) as i16).unwrap();
                w.write_sample((b.clamp(-1.0, 1.0) * 32767.0) as i16).unwrap();
            }
            w.finalize().unwrap();
            std::fs::write(format!("{out}.mid"), presets::beat_to_midi(&p)).unwrap();
        }
        Some("map") => {
            let lib = h.get();
            let size = 1000usize;
            let mut img = vec![12u8; size * size * 3];
            for s in &lib.samples {
                let x = (s.pos[0] * (size - 1) as f32) as usize;
                let y = (s.pos[1] * (size - 1) as f32) as usize;
                let c = COLORS[s.category.index()];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (px, py) = ((x + dx).min(size - 1), (y + dy).min(size - 1));
                    img[(py * size + px) * 3..(py * size + px) * 3 + 3].copy_from_slice(&c);
                }
            }
            let out = args.get(1).cloned().unwrap_or_else(|| "map.ppm".into());
            let mut f = std::fs::File::create(&out).unwrap();
            write!(f, "P6\n{size} {size}\n255\n").unwrap();
            f.write_all(&img).unwrap();
            println!("wrote {out}");
        }
        Some("stats") => {
            let lib = h.get();
            println!("{} samples, {} skipped", lib.len(), lib.skipped.len());
            for c in Category::ALL {
                let n = lib.samples.iter().filter(|s| s.category == c).count();
                let named = lib.samples.iter().filter(|s| s.category == c && s.named).count();
                println!("  {:8} {:6}  ({} by name)", c.label(), n, named);
            }
        }
        Some("similar") => {
            let lib = h.get();
            let q = args.get(1).expect("need a name fragment").to_lowercase();
            let Some(i) = lib.samples.iter().position(|s| s.path.to_lowercase().contains(&q)) else {
                println!("no match");
                return;
            };
            let all: Vec<u32> = (0..lib.len() as u32).collect();
            let s = &lib.samples[i];
            println!("{} [{}] len {:.2}s freq {:.0}Hz bright {:.0}Hz noise {:.2} drum {:.2}",
                s.path, s.category.label(), s.length, s.main_freq, s.brightness, s.noisiness, s.drumminess);
            for j in lib.nearest(i, &all, 12) {
                let s = &lib.samples[j as usize];
                println!("   {:.3}  [{}] {}  ({:.2}s {:.0}Hz)", lib.distance(i, j as usize), s.category.label(), s.name, s.length, s.main_freq);
            }
        }
        _ => eprintln!("usage: taygete-cli scan <folders..> [--force] | map [out.ppm] | stats | similar <name>"),
    }
}
