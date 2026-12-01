//! Command line helper for trying the engine without a host.
//!
//!   chaldene-cli info <sample>...
//!   chaldene-cli layout <sample> <sample>...
//!   chaldene-cli render <out.wav> [sample...] [key=value...]
//!
//! Keys for `render`: secs, note (one or more, comma separated), sr, block, x, y, mode
//! (static|orbit|path|drift), and any of spread wander fuse force rate texture tilt flutter
//! stretch bloom width lofi verb satmix drive glue even release attack transpose root.

use std::sync::Arc;
use std::time::Instant;

use chaldene::analysis::embed::NUM_LAYERS;
use chaldene::engine::fx::Fx;
use chaldene::engine::Engine;
use chaldene::params::{ChaldeneParams, Mode};
use chaldene::shared::Shared;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("info") => {
            for a in &args[1..] {
                let t = Instant::now();
                match chaldene::analysis::load(std::path::Path::new(a)) {
                    Ok(l) => {
                        let peaks: usize = l.n_peaks.iter().map(|&n| n as usize).sum();
                        println!(
                            "{}: {:.2}s sr={} hop={} frames={} stereo={} avg-peaks={:.1} root={:?} [{:.0} ms]",
                            l.name,
                            l.duration,
                            l.sr,
                            l.hop,
                            l.n_frames,
                            l.stereo,
                            peaks as f32 / l.n_frames as f32,
                            l.detected_root,
                            t.elapsed().as_secs_f32() * 1000.0
                        );
                        {
                            // How the energy splits between partials and the noise envelope.
                            use chaldene::analysis::{BANDS_PER_OCT, BAND_F0, MAX_PEAKS, NUM_BANDS};
                            let na = if l.sr > 50_000.0 { 8192.0 } else { 4096.0 };
                            let bin_hz = l.sr / na;
                            let width: Vec<f32> = (0..NUM_BANDS)
                                .map(|b| {
                                    let lo = BAND_F0 * 2f32.powf(b as f32 / BANDS_PER_OCT);
                                    let hi = (BAND_F0 * 2f32.powf((b + 1) as f32 / BANDS_PER_OCT)).min(l.sr / 2.0);
                                    ((hi - lo).max(0.0) / bin_hz) / (na / 2.0)
                                })
                                .collect();
                            let (mut pe, mut ne) = (0f64, 0f64);
                            for fi in 0..l.n_frames {
                                for p in 0..l.n_peaks[fi] as usize {
                                    pe += ((l.amp_l[fi * MAX_PEAKS + p].powi(2) + l.amp_r[fi * MAX_PEAKS + p].powi(2)) * 0.5) as f64;
                                }
                                for b in 0..NUM_BANDS {
                                    ne += ((l.noise_l[fi * NUM_BANDS + b].powi(2) + l.noise_r[fi * NUM_BANDS + b].powi(2)) * width[b]) as f64;
                                }
                            }
                            println!("    partials carry {:.1} % of the energy", 100.0 * pe / (pe + ne).max(1e-30));
                        }
                        if std::env::var("CHALDENE_DEBUG").is_ok() {
                            use chaldene::analysis::{MAX_PEAKS, NUM_BANDS};
                            for fi in (0..l.n_frames).step_by((l.n_frames / 12).max(1)) {
                                let b = fi * MAX_PEAKS;
                                let np = l.n_peaks[fi] as usize;
                                let pe: f32 = (0..np).map(|p| (l.amp_l[b + p].powi(2) + l.amp_r[b + p].powi(2)) * 0.25).sum();
                                let ne: f32 = (0..NUM_BANDS).map(|k| l.noise_l[fi * NUM_BANDS + k].powi(2)).sum::<f32>() / NUM_BANDS as f32;
                                let top: Vec<String> = (0..np.min(5)).map(|p| format!("{:.0}Hz:{:.4}", l.freq[b + p], l.amp_l[b + p])).collect();
                                println!("  frame {fi} t={:.2} loud={:.2} peaks={np} partial-rms={:.4} noise-rms~{:.4} {}", l.time[fi], l.loud[fi], pe.sqrt(), ne.sqrt(), top.join(" "));
                            }
                        }
                    }
                    Err(e) => println!("{a}: {e}"),
                }
            }
        }
        Some("layout") => {
            // How much the samples meet on the chart at both ends of the mingle control.
            use chaldene::analysis::embed::{self, NUM_LAYERS};
            let mut layers: [Option<Arc<chaldene::analysis::Layer>>; NUM_LAYERS] = Default::default();
            for (i, a) in args[1..].iter().take(NUM_LAYERS).enumerate() {
                layers[i] = Some(Arc::new(chaldene::analysis::load(std::path::Path::new(a)).expect("cannot read sample")));
            }
            let t = Instant::now();
            let base = embed::prepare(layers, 1, &|_| {});
            println!("prepared in {:.0} ms", t.elapsed().as_secs_f32() * 1000.0);
            for (scatter, mingle) in [(0.35, 0.0), (0.35, 0.5), (0.35, 1.0), (1.0, 1.0)] {
                let t = Instant::now();
                let atlas = embed::arrange(&base, scatter, mingle, 2);
                let ms = t.elapsed().as_secs_f32() * 1000.0;
                let mut hits = 0;
                for i in 0..atlas.len() {
                    let mut other = atlas.all();
                    other[atlas.layer_of[i] as usize] = (0, 0);
                    let mut near = [(0u32, 0f32); 1];
                    if atlas.nearest(atlas.x[i], atlas.y[i], &other, &mut near) == 1 && near[0].1.sqrt() < 1.0 / 24.0 {
                        hits += 1;
                    }
                }
                println!(
                    "scatter {scatter:.2} mingle {mingle:.2}: {:.0} % of slices have another sample's slice within 1/24 of the chart height [arranged in {ms:.1} ms]",
                    100.0 * hits as f32 / atlas.len().max(1) as f32
                );
            }
        }
        Some("render") => render(&args[1..]),
        _ => eprintln!("usage: chaldene-cli info <sample>... | render <out.wav> [sample...] [key=value...]"),
    }
}

fn render(args: &[String]) {
    let out = &args[0];
    let params = Arc::new(ChaldeneParams::default());
    let shared = Shared::new(params.clone());
    let mut kv: Vec<(String, String)> = Vec::new();
    let mut slot = 0;
    for a in &args[1..] {
        if let Some((k, v)) = a.split_once('=') {
            kv.push((k.to_string(), v.to_string()));
        } else if slot < NUM_LAYERS {
            let mut patch = params.patch.write();
            patch.layers[slot].path = std::fs::canonicalize(a).expect("sample not found").to_string_lossy().to_string();
            slot += 1;
        }
    }
    let get = |k: &str| kv.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    let num = |k: &str, d: f32| get(k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(d);
    if let Some(root) = get("root").and_then(|v| v.parse::<f32>().ok()) {
        for l in params.patch.write().layers.iter_mut() {
            l.root = Some(root);
        }
    }
    let t = Instant::now();
    shared.wait_until_ready();
    shared.push_cfg();
    let atlas = shared.engine.atlas();
    eprintln!("atlas: {} points [{:.0} ms]", atlas.len(), t.elapsed().as_secs_f32() * 1000.0);
    for (i, e) in shared.status.lock().errors.iter().enumerate() {
        if let Some(e) = e {
            eprintln!("layer {i}: {e}");
        }
    }

    let sr = num("sr", 48000.0);
    let block = num("block", 256.0) as usize;
    let secs = num("secs", 6.0);
    let mut p = params.snapshot(120.0);
    p.cursor = [num("x", 0.5), num("y", 0.5)];
    p.mode = match get("mode").as_deref() {
        Some("orbit") => Mode::Orbit,
        Some("path") => Mode::Path,
        Some("drift") => Mode::Drift,
        _ => Mode::Static,
    };
    p.spread = num("spread", p.spread);
    p.wander = num("wander", p.wander);
    p.fuse = num("fuse", p.fuse);
    p.drift_force = num("force", p.drift_force);
    p.drift_rate = num("rate", p.drift_rate);
    p.texture = num("texture", p.texture);
    p.tilt = num("tilt", p.tilt);
    p.flutter = num("flutter", p.flutter);
    p.stretch = num("stretch", p.stretch);
    p.bloom = num("bloom", p.bloom);
    p.width = num("width", p.width);
    p.lofi = num("lofi", 0.0) > 0.5;
    p.verb_mix = num("verb", p.verb_mix);
    p.verb_decay = num("decay", p.verb_decay);
    p.sat_mix = num("satmix", p.sat_mix);
    p.sat_drive = num("drive", p.sat_drive);
    p.glue = num("glue", p.glue);
    p.even = num("even", p.even);
    p.release = num("release", p.release);
    p.attack = num("attack", p.attack);
    p.transpose = num("transpose", p.transpose);
    p.orbit_rate = num("orbitrate", p.orbit_rate);
    p.orbit_radius = num("radius", p.orbit_radius);
    p.path_speed = num("speed", p.path_speed);
    let notes: Vec<u8> = get("note").unwrap_or_else(|| "60".into()).split(',').filter_map(|s| s.parse().ok()).collect();

    let mut engine = Engine::new(shared.engine.clone(), sr, &p);
    let total = (secs * sr) as usize;
    let hold = ((secs - p.release.min(secs * 0.5)) * sr) as usize;
    let spec = hound::WavSpec { channels: 2, sample_rate: sr as u32, bits_per_sample: 24, sample_format: hound::SampleFormat::Int };
    let mut wav = hound::WavWriter::create(out, spec).expect("cannot write output");
    let (mut l, mut r) = (vec![0f32; block], vec![0f32; block]);
    let gain = 10f32.powf(num("gain", -6.0) / 20.0);
    let mut done = 0;
    let mut on = false;
    let mut off = false;
    let (mut peak, mut sum, mut worst) = (0f32, 0f64, 0f32);
    let t = Instant::now();
    while done < total {
        if !on {
            // The first block lets the engine pick up the atlas before any note starts.
            engine.process(&mut l[..1], &mut r[..1], &p);
            for &n in &notes {
                engine.note_on(n, 0, None, 0.8, &p, None);
            }
            on = true;
        }
        if !off && done >= hold {
            for &n in &notes {
                engine.note_off(n, 0, None);
            }
            off = true;
        }
        let tb = Instant::now();
        engine.process(&mut l, &mut r, &p);
        worst = worst.max(tb.elapsed().as_secs_f32());
        for i in 0..block {
            l[i] *= gain;
            r[i] *= gain;
        }
        Fx::limit(&mut l, &mut r);
        for i in 0..block {
            peak = peak.max(l[i].abs()).max(r[i].abs());
            sum += (l[i] * l[i] + r[i] * r[i]) as f64;
            wav.write_sample((l[i].clamp(-1.0, 1.0) * 8388607.0) as i32).unwrap();
            wav.write_sample((r[i].clamp(-1.0, 1.0) * 8388607.0) as i32).unwrap();
        }
        done += block;
    }
    wav.finalize().unwrap();
    let el = t.elapsed().as_secs_f32();
    eprintln!(
        "{out}: peak {:.1} dBFS, rms {:.1} dBFS, {:.1}x realtime, worst block {:.2} ms of {:.2} ms",
        20.0 * peak.max(1e-9).log10(),
        10.0 * (sum / (2.0 * done as f64)).max(1e-18).log10(),
        secs / el,
        worst * 1000.0,
        block as f32 / sr * 1000.0
    );
}
