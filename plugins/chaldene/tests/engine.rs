//! End-to-end checks of analysis, layout and synthesis.

use std::f32::consts::TAU;
use std::sync::Arc;

use chaldene::analysis::embed::{self, Atlas, ASPECT, NUM_LAYERS};
use chaldene::analysis::{self, SampleData};
use chaldene::engine::{path_point, Engine, EngineShared};
use chaldene::params::{BlockParams, ChaldeneParams, EngineCfg, Mode};

fn sine(freq: f32, amp: f32, secs: f32, sr: f32) -> SampleData {
    let l: Vec<f32> = (0..(secs * sr) as usize).map(|i| amp * (TAU * freq * i as f32 / sr).sin()).collect();
    SampleData { sample_rate: sr, channels: 1, r: l.clone(), l }
}

fn atlas_of(samples: &[SampleData]) -> Arc<Atlas> {
    let mut layers: [Option<Arc<analysis::Layer>>; NUM_LAYERS] = Default::default();
    for (i, s) in samples.iter().enumerate() {
        layers[i] = Some(Arc::new(analysis::analyse(s, "", "test")));
    }
    Arc::new(embed::build(layers, 7, &|_| {}))
}

fn defaults() -> BlockParams {
    let mut p = ChaldeneParams::default().snapshot(120.0);
    p.verb_mix = 0.0;
    p.flutter = 0.0;
    p.even = 0.0;
    p.sustain = 1.0;
    p.attack = 0.001;
    p
}

/// Plays one note and returns the left channel.
fn play(atlas: Arc<Atlas>, p: &BlockParams, note: u8, secs: f32, sr: f32) -> Vec<f32> {
    let shared = EngineShared::new();
    shared.set_atlas(atlas);
    shared.set_cfg(EngineCfg::default());
    let mut engine = Engine::new(shared, sr, p);
    let (mut l, mut r) = (vec![0f32; 256], vec![0f32; 256]);
    engine.process(&mut l[..1], &mut r[..1], p);
    engine.note_on(note, 0, None, 1.0, p, None);
    let mut out = Vec::new();
    while out.len() < (secs * sr) as usize {
        engine.process(&mut l, &mut r, p);
        out.extend_from_slice(&l);
    }
    out
}

/// Amplitude and frequency of the strongest component in the second half of a signal.
fn strongest(x: &[f32], sr: f32) -> (f32, f32) {
    let x = &x[x.len() / 2..];
    let n = x.len();
    let at = |f: f32| {
        let (mut re, mut im) = (0f32, 0f32);
        for (i, v) in x.iter().enumerate() {
            let w = 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos();
            let a = TAU * f * i as f32 / sr;
            re += v * w * a.cos();
            im += v * w * a.sin();
        }
        4.0 * (re * re + im * im).sqrt() / n as f32
    };
    let step = 2f32.powf(1.0 / 96.0);
    let mut best = (0f32, 0f32);
    let mut f = 50.0f32;
    while f < 4000.0 {
        let amp = at(f);
        if amp > best.0 {
            best = (amp, f);
        }
        f *= step;
    }
    // The scan is coarser than the window is sharp: a component between two of its steps reads
    // up to a quarter low. Look closely between the steps either side of the best one.
    let coarse = best.1;
    for i in -32..=32 {
        let f = coarse * step.powf(i as f32 / 32.0);
        let amp = at(f);
        if amp > best.0 {
            best = (amp, f);
        }
    }
    best
}

#[test]
fn nearest_matches_brute_force() {
    let atlas = atlas_of(&[sine(220.0, 0.5, 3.0, 44100.0), sine(660.0, 0.3, 2.0, 44100.0)]);
    assert!(atlas.len() > 100);
    let mut seed = 12345u32;
    let mut rnd = move || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    for case in 0..300 {
        let (x, y) = (rnd() * ASPECT * 1.2 - 0.1, rnd() * 1.2 - 0.1);
        let enabled = [case % 3 != 1, case % 3 != 2, true, true];
        let mut ranges = atlas.all();
        for l in 0..NUM_LAYERS {
            if !enabled[l] {
                ranges[l] = (0, 0);
            }
        }
        let k = 1 + case % 21;
        let mut got = vec![(0u32, 0f32); k];
        let n = atlas.nearest(x, y, &ranges, &mut got);
        let mut all: Vec<(u32, f32)> = (0..atlas.len())
            .filter(|&i| enabled[atlas.layer_of[i] as usize])
            .map(|i| (i as u32, (atlas.x[i] - x).powi(2) + (atlas.y[i] - y).powi(2)))
            .collect();
        all.sort_by(|a, b| a.1.total_cmp(&b.1));
        assert_eq!(n, k.min(all.len()));
        for j in 0..n {
            assert!((got[j].1 - all[j].1).abs() < 1e-6, "case {case}: neighbour {j} is at {} instead of {}", got[j].1, all[j].1);
        }
    }
}

#[test]
fn layout_is_deterministic_and_in_bounds() {
    let samples = [sine(220.0, 0.5, 2.0, 44100.0)];
    let (a, b) = (atlas_of(&samples), atlas_of(&samples));
    assert_eq!(a.x, b.x);
    assert_eq!(a.y, b.y);
    assert!(a.x.iter().all(|x| (0.0..=ASPECT).contains(x)));
    assert!(a.y.iter().all(|y| (0.0..=1.0).contains(y)));
}

#[test]
fn a_sine_comes_back_as_the_same_sine() {
    let sr = 48000.0;
    let atlas = atlas_of(&[sine(440.0, 0.5, 2.0, sr)]);
    // One slice at a time. Blended neighbours add up to more than one of them, by an amount
    // that depends on how far apart they lie on the chart, and where every slice is the same
    // sine those distances are rounding errors that differ from machine to machine.
    let p = BlockParams { spread: 0.0, ..defaults() };
    let out = play(atlas, &p, 60, 1.5, sr);
    let (amp, freq) = strongest(&out, sr);
    // Voice gain at full velocity is 0.7.
    assert!((amp / (0.5 * 0.7) - 1.0).abs() < 0.05, "amplitude {amp}");
    assert!((freq / 440.0 - 1.0).abs() < 0.008, "frequency {freq}");
}

#[test]
fn transposition_moves_the_pitch_exactly() {
    let sr = 48000.0;
    let atlas = atlas_of(&[sine(440.0, 0.5, 2.0, sr)]);
    for (note, lofi) in [(67u8, false), (53, false), (67, true)] {
        let mut p = defaults();
        p.lofi = lofi;
        let out = play(atlas.clone(), &p, note, 1.5, sr);
        let (amp, freq) = strongest(&out, sr);
        let want = 440.0 * 2f32.powf((note as f32 - 60.0) / 12.0);
        assert!((freq / want - 1.0).abs() < 0.008, "note {note}: {freq} Hz instead of {want}");
        assert!(amp > 0.25, "note {note}: amplitude {amp}");
    }
}

#[test]
fn every_mode_stays_finite_at_the_extremes() {
    let sr = 44100.0;
    let atlas = atlas_of(&[sine(110.0, 0.9, 1.0, sr), sine(3000.0, 0.9, 0.3, sr)]);
    for mode in [Mode::Static, Mode::Orbit, Mode::Path, Mode::Drift] {
        for sign in [-1.0f32, 1.0] {
            let mut p = defaults();
            p.mode = mode;
            p.spread = 20.0;
            p.fuse = 1.0;
            p.wander = 1.0;
            p.even = 1.0;
            p.stretch = sign;
            p.bloom = sign;
            p.tilt = sign;
            p.flutter = 1.0;
            p.texture = 0.5 + 0.5 * sign;
            p.width = 2.0;
            p.drift_rate = 2.0 * sign;
            p.verb_mix = 1.0;
            p.verb_decay = 1.0;
            p.sat_mix = 1.0;
            p.sat_drive = 1.0;
            p.glue = 1.0;
            p.lofi = sign > 0.0;
            let out = play(atlas.clone(), &p, if sign > 0.0 { 108 } else { 12 }, 1.0, sr);
            assert!(out.iter().all(|v| v.is_finite() && v.abs() < 50.0), "{mode:?} {sign}");
        }
    }
}

#[test]
fn an_empty_atlas_is_silent() {
    let out = play(Arc::new(Atlas::empty()), &defaults(), 60, 0.2, 48000.0);
    assert!(out.iter().all(|v| *v == 0.0));
}

#[test]
fn paths_start_and_end_on_their_nodes() {
    let nodes = [[0.1, 0.2], [0.5, 0.9], [0.8, 0.3]];
    for curve in [0.0, 0.6, 1.0] {
        let a = path_point(&nodes, 0.0, false, curve);
        let b = path_point(&nodes, 1.0, false, curve);
        assert!((a[0] - 0.1).abs() < 1e-4 && (a[1] - 0.2).abs() < 1e-4);
        assert!((b[0] - 0.8).abs() < 1e-4 && (b[1] - 0.3).abs() < 1e-4);
        // A closed path ends where it began.
        let c = path_point(&nodes, 1.0, true, curve);
        assert!((c[0] - 0.1).abs() < 1e-4 && (c[1] - 0.2).abs() < 1e-4);
    }
    assert_eq!(path_point(&[], 0.5, true, 1.0), [0.5, 0.5]);
    assert_eq!(path_point(&[[0.3, 0.4]], 0.5, true, 1.0), [0.3, 0.4]);
}

fn engine_with(atlas: Arc<Atlas>, p: &BlockParams, sr: f32) -> Engine {
    let shared = EngineShared::new();
    shared.set_atlas(atlas);
    shared.set_cfg(EngineCfg::default());
    let mut engine = Engine::new(shared, sr, p);
    let (mut l, mut r) = ([0f32; 1], [0f32; 1]);
    engine.process(&mut l, &mut r, p);
    engine
}

fn run(engine: &mut Engine, p: &BlockParams, samples: usize) -> f32 {
    let (mut l, mut r) = (vec![0f32; 256], vec![0f32; 256]);
    let mut peak = 0f32;
    let mut done = 0;
    while done < samples {
        engine.process(&mut l, &mut r, p);
        peak = l.iter().fold(0f32, |m, v| m.max(v.abs()));
        done += 256;
    }
    peak
}

#[test]
fn a_seventeenth_note_makes_room_without_exceeding_the_limit() {
    let sr = 48000.0;
    let p = defaults();
    let mut engine = engine_with(atlas_of(&[sine(440.0, 0.5, 1.0, sr)]), &p, sr);
    for note in 40..64 {
        engine.note_on(note, 0, None, 0.8, &p, None);
        run(&mut engine, &p, 512);
        assert!(engine.active_voices() <= 16);
    }
    assert_eq!(engine.active_voices(), 16);
}

#[test]
fn the_sustain_pedal_holds_released_notes() {
    let sr = 48000.0;
    let mut p = defaults();
    p.release = 0.02;
    let mut engine = engine_with(atlas_of(&[sine(440.0, 0.5, 1.0, sr)]), &p, sr);
    engine.note_on(60, 0, None, 0.8, &p, None);
    engine.set_sustain(true);
    run(&mut engine, &p, 4800);
    engine.note_off(60, 0, None);
    assert!(run(&mut engine, &p, 24000) > 0.05, "the pedal should keep the note sounding");
    // The same key again is a second voice; letting it go leaves the held one alone.
    engine.note_on(60, 0, None, 0.8, &p, None);
    engine.note_off(60, 0, None);
    assert_eq!(engine.active_voices(), 2);
    engine.set_sustain(false);
    assert!(run(&mut engine, &p, 24000) < 1e-3, "releasing the pedal should let it die away");
    assert_eq!(engine.active_voices(), 0);
}

#[test]
fn effects_do_not_care_how_the_audio_is_cut_up() {
    use chaldene::engine::fx::Fx;
    let sr = 48000.0;
    let mut start = defaults();
    start.verb_mix = 0.5;
    start.sat_mix = 0.5;
    start.filter_freq = 800.0;
    start.glue = 0.5;
    let mut target = start;
    target.filter_freq = 6000.0;
    target.verb_size = 0.1;
    target.sat_drive = 0.9;
    let input: Vec<f32> = (0..4096).map(|i| 0.4 * (TAU * 330.0 * i as f32 / sr).sin()).collect();
    let render = |piece: usize| {
        let mut fx = Fx::new(sr, &start);
        fx.set(&start);
        fx.set(&target);
        let (mut l, mut r) = (input.clone(), input.clone());
        for (cl, cr) in l.chunks_mut(piece).zip(r.chunks_mut(piece)) {
            fx.process(cl, cr);
        }
        l
    };
    let whole = render(4096);
    for piece in [1, 7, 100] {
        assert_eq!(render(piece), whole, "pieces of {piece}");
    }
}

#[test]
fn drifting_loosely_leaves_the_timeline() {
    // Two alternating tones: similar moments exist far apart in time, so jumps have somewhere to go.
    let sr = 44100.0;
    let n = (sr * 6.0) as usize;
    let l: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            let f = if (t as usize) % 2 == 0 { 220.0 } else { 330.0 };
            0.5 * (TAU * f * t).sin()
        })
        .collect();
    let atlas = atlas_of(&[SampleData { sample_rate: sr, channels: 1, r: l.clone(), l }]);
    let mut p = defaults();
    p.mode = Mode::Drift;
    p.drift_force = 0.5;
    p.drift_rate = 1.0;
    p.spread = 0.0;
    let shared = EngineShared::new();
    shared.set_atlas(atlas.clone());
    shared.set_cfg(EngineCfg::default());
    let mut engine = Engine::new(shared.clone(), sr, &p);
    let (mut bl, mut br) = (vec![0f32; 512], vec![0f32; 512]);
    engine.process(&mut bl[..1], &mut br[..1], &p);
    engine.note_on(60, 0, None, 0.8, &p, None);
    let (mut last, mut leaps) = (None::<usize>, 0);
    for _ in 0..(20.0 * sr / 512.0) as usize {
        engine.process(&mut bl, &mut br, &p);
        let viz = *shared.viz.lock();
        if let Some(v) = viz.voices.iter().find(|v| v.active) {
            let (_, f) = atlas.frame_of(v.pts[0]);
            if let Some(prev) = last {
                // Half speed moves well under one frame per block; anything bigger is a jump.
                if (f as isize - prev as isize).abs() > 6 {
                    leaps += 1;
                }
            }
            last = Some(f);
        }
    }
    assert!(leaps >= 3, "only {leaps} jumps in twenty seconds");
}

fn two_tones() -> [SampleData; 2] {
    // Each sample changes over time so that it has some extent on the chart.
    let sr = 44100.0;
    let make = |f0: f32, f1: f32, secs: f32| {
        let n = (secs * sr) as usize;
        let mut phase = 0f32;
        let l: Vec<f32> = (0..n)
            .map(|i| {
                let u = i as f32 / n as f32;
                phase += TAU * (f0 + (f1 - f0) * u) / sr;
                0.5 * phase.sin() * (0.3 + 0.7 * (u * 9.0).sin().abs())
            })
            .collect();
        SampleData { sample_rate: sr, channels: 1, r: l.clone(), l }
    };
    // Far apart in pitch, so that nothing of one sounds like anything of the other.
    [make(110.0, 330.0, 4.0), make(5200.0, 2600.0, 3.0)]
}

fn base_of(samples: &[SampleData]) -> embed::Base {
    let mut layers: [Option<Arc<analysis::Layer>>; NUM_LAYERS] = Default::default();
    for (i, s) in samples.iter().enumerate() {
        layers[i] = Some(Arc::new(analysis::analyse(s, "", "test")));
    }
    embed::prepare(layers, 3, &|_| {})
}

/// Share of the chart's 6 x 4 cells that hold points of the given layer (or of any, for None).
fn coverage(atlas: &Atlas, layer: Option<u8>) -> f32 {
    let mut seen = [false; 24];
    for i in 0..atlas.len() {
        if layer.map(|l| atlas.layer_of[i] == l).unwrap_or(true) {
            let cx = ((atlas.x[i] / ASPECT * 6.0) as usize).min(5);
            let cy = ((atlas.y[i] * 4.0) as usize).min(3);
            seen[cy * 6 + cx] = true;
        }
    }
    seen.iter().filter(|s| **s).count() as f32 / 24.0
}

#[test]
fn scatter_fills_the_chart_and_mingle_interleaves_the_samples() {
    let base = base_of(&two_tones());
    let plain = embed::arrange(&base, 0.0, 0.0, 10);
    let even = embed::arrange(&base, 1.0, 0.0, 11);
    let mixed = embed::arrange(&base, 1.0, 1.0, 12);
    assert_eq!(plain.len(), even.len());
    assert_eq!(plain.base_id, mixed.base_id);
    // Evenly spread: no cell of a 6 x 4 grid is empty, and none holds more than twice its share.
    assert_eq!(coverage(&even, None), 1.0);
    let mut counts = [0usize; 24];
    for i in 0..even.len() {
        counts[((even.y[i] * 4.0) as usize).min(3) * 6 + ((even.x[i] / ASPECT * 6.0) as usize).min(5)] += 1;
    }
    let share = even.len() as f32 / 24.0;
    assert!(counts.iter().all(|&c| (c as f32) < 2.0 * share && (c as f32) > 0.4 * share), "{counts:?}");
    assert!(coverage(&plain, None) < 1.0);
    // With mingle, slices have a slice of the other sample close by (within a twelfth of the
    // chart's height); without it, none do.
    let met = |atlas: &Atlas| {
        let mut hits = 0;
        for i in 0..atlas.len() {
            let mut other = atlas.all();
            other[atlas.layer_of[i] as usize] = (0, 0);
            let mut near = [(0u32, 0f32); 1];
            if atlas.nearest(atlas.x[i], atlas.y[i], &other, &mut near) == 1 && near[0].1.sqrt() < 1.0 / 12.0 {
                hits += 1;
            }
        }
        hits as f32 / atlas.len() as f32
    };
    let (apart, together) = (met(&plain), met(&mixed));
    // (Plain sweeps like these are lines on the chart, which cross rather than cover each other,
    // so "close by" holds for about half the slices here; richer samples do better.)
    assert!(apart < 0.1 && together > 0.45, "unmingled {apart}, mingled {together}");
    for l in 0..2 {
        assert!(coverage(&mixed, Some(l)) > 0.6, "layer {l} covers {}", coverage(&mixed, Some(l)));
        assert!(coverage(&plain, Some(l)) < 0.5, "layer {l} covers {} unmingled", coverage(&plain, Some(l)));
    }
    for a in [&plain, &even, &mixed] {
        assert!(a.x.iter().all(|x| (0.0..=ASPECT).contains(x)) && a.y.iter().all(|y| (0.0..=1.0).contains(y)));
    }
}

#[test]
fn voices_keep_to_the_chosen_section_and_survive_a_new_arrangement() {
    let sr = 44100.0;
    let base = base_of(&two_tones());
    let atlas = Arc::new(embed::arrange(&base, 0.35, 0.0, 20));
    let layer = atlas.layers[0].clone().unwrap();
    let mut cfg = EngineCfg::default();
    cfg.region[0] = [0.25, 0.5];
    cfg.mute[1] = true;
    let section = atlas.section(0, cfg.region[0]);
    assert!(section.1 > section.0 && (section.1 - section.0) < layer.n_frames as u32 / 2);
    for mode in [Mode::Static, Mode::Orbit, Mode::Drift] {
        let mut p = defaults();
        p.mode = mode;
        p.spread = 6.0;
        p.fuse = 1.0;
        p.drift_force = 1.0;
        p.drift_rate = 2.0;
        p.orbit_radius = 1.0;
        let shared = EngineShared::new();
        shared.set_atlas(atlas.clone());
        shared.set_cfg(cfg);
        let mut engine = Engine::new(shared.clone(), sr, &p);
        let (mut l, mut r) = (vec![0f32; 512], vec![0f32; 512]);
        engine.process(&mut l[..1], &mut r[..1], &p);
        engine.note_on(60, 0, None, 0.8, &p, None);
        for block in 0..400 {
            engine.process(&mut l, &mut r, &p);
            let viz = *shared.viz.lock();
            let v = viz.voices.iter().find(|v| v.active).expect("a voice");
            for j in 0..v.n as usize {
                assert!(v.pts[j] >= section.0 && v.pts[j] < section.1, "{mode:?}: point {} outside {section:?}", v.pts[j]);
            }
            if block == 200 {
                // The same samples laid out differently: the note carries on.
                shared.set_atlas(Arc::new(embed::arrange(&base, 1.0, 0.0, 21 + block as u64)));
            }
        }
        assert_eq!(engine.active_voices(), 1, "{mode:?}");
    }
}

#[test]
fn the_audition_plays_the_sample_itself() {
    use chaldene::engine::Command;
    let sr = 44100.0;
    let samples = two_tones();
    let atlas = atlas_of(&samples);
    let p = defaults();
    let shared = EngineShared::new();
    shared.set_atlas(atlas);
    shared.set_cfg(EngineCfg::default());
    let mut engine = Engine::new(shared.clone(), sr, &p);
    let (mut l, mut r) = (vec![0f32; 4096], vec![0f32; 4096]);
    engine.process(&mut l[..1], &mut r[..1], &p);
    shared.send(Command::Preview { layer: 0, from: 0.5, to: 0.75 });
    engine.process(&mut l, &mut r, &p);
    // After the short fade-in the output is the recording, scaled.
    let start = samples[0].l.len() / 2;
    for i in 1000..4000 {
        assert!((l[i] - 0.7 * samples[0].l[start + i]).abs() < 1e-3, "sample {i}: {} vs {}", l[i], 0.7 * samples[0].l[start + i]);
    }
    assert!(shared.viz.lock().preview.is_some());
    assert_eq!(engine.active_voices(), 0);
    // It stops by itself at the end of the stretch that was asked for.
    for _ in 0..12 {
        engine.process(&mut l, &mut r, &p);
    }
    assert!(shared.viz.lock().preview.is_none());
    assert!(l.iter().all(|v| v.abs() < 1e-6));
    // And at once when told to.
    shared.send(Command::Preview { layer: 1, from: 0.0, to: 1.0 });
    engine.process(&mut l, &mut r, &p);
    shared.send(Command::PreviewStop);
    engine.process(&mut l, &mut r, &p);
    engine.process(&mut l, &mut r, &p);
    assert!(shared.viz.lock().preview.is_none());
    assert!(l.iter().all(|v| v.abs() < 1e-6));
}
