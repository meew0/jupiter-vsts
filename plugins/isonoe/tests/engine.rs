//! End-to-end checks of the signal chain.

use std::f32::consts::TAU;

use isonoe::dsp::resonator::ResMode;
use isonoe::dsp::spectral::ShiftMode;
use isonoe::dsp::{Chain, Settings};
use isonoe::scales::{rotate, NoteMode, NoteSet, Timbre, SCALES};

const SR: f32 = 48000.0;

fn sines(notes: &[f32], seconds: f32) -> Vec<f32> {
    (0..(seconds * SR) as usize)
        .map(|i| notes.iter().map(|n| (TAU * 440.0 * ((n - 69.0) / 12.0).exp2() * i as f32 / SR).sin() * 0.1).sum())
        .collect()
}

fn noise(seconds: f32) -> Vec<f32> {
    let mut seed = 0x2545f491u32;
    (0..(seconds * SR) as usize)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) as f32 / (1u32 << 23) as f32 * 0.2 - 0.2
        })
        .collect()
}

/// Runs a mono signal through the chain in uneven blocks and takes the latency off the front.
fn run(input: &[f32], s: &Settings) -> Vec<f32> {
    let mut chain = Chain::new(SR);
    let latency = chain.latency(s) as usize;
    let mut l = input.to_vec();
    l.extend(std::iter::repeat(0.0).take(latency));
    let mut r = l.clone();
    let mut at = 0;
    let mut block = 1;
    while at < l.len() {
        let end = (at + block).min(l.len());
        chain.process(&mut l[at..end], &mut r[at..end], s, |_, _| {});
        at = end;
        block = block * 7 % 613 + 1;
    }
    assert!(l.iter().all(|v| v.is_finite()));
    l.split_off(latency)
}

/// The level of one frequency in the second half of a signal (Goertzel).
fn level(x: &[f32], note: f32) -> f32 {
    let x = &x[x.len() / 2..];
    let w = TAU * 440.0 * ((note - 69.0) / 12.0).exp2() / SR;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, v) in x.iter().enumerate() {
        let window = 0.5 - 0.5 * (TAU * i as f32 / x.len() as f32).cos();
        re += (v * window * (w * i as f32).cos()) as f64;
        im += (v * window * (w * i as f32).sin()) as f64;
    }
    ((re * re + im * im).sqrt() / x.len() as f64 * 4.0) as f32
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

fn key(root: usize, scale: usize) -> Settings {
    let mut s = Settings::default();
    s.map.allowed = rotate(SCALES[scale].mask, root);
    s
}

#[test]
fn in_tune_material_passes_untouched() {
    // Short frames cannot tell low notes this close apart, so the single-frame settings get a
    // chord higher up.
    let high = sines(&[72.0, 79.0, 88.0], 2.0);
    let input = sines(&[60.0, 64.0, 67.0], 2.0);
    for quality in 0..2 {
        let input = &high;
        let out = run(input, &Settings { quality, ..key(0, 0) });
        // Once the onset has passed.
        let from = input.len() / 2;
        let worst = input[from..].iter().zip(&out[from..input.len() - 8192]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1e-3, "quality {quality}: differs by {worst}");
    }
    // With several frame lengths the bands only add up to the input approximately.
    let out = run(&input, &Settings { quality: 2, ..key(0, 0) });
    let from = input.len() / 2;
    let diff: Vec<f32> = input[from..].iter().zip(&out[from..input.len() - 8192]).map(|(a, b)| a - b).collect();
    assert!(rms(&diff) < 0.02 * rms(&input), "{}", rms(&diff) / rms(&input));
}

#[test]
fn off_notes_move_to_the_key() {
    // C sharp and a flat A, in C major: both have to end up on notes of the key.
    let input = sines(&[61.3, 68.7], 2.0);
    for mode in [ShiftMode::Partials, ShiftMode::Notes] {
        for quality in 0..4 {
            let out = run(&input, &Settings { shift: Some(mode), quality, ..key(0, 0) });
            assert!(level(&out, 62.0) > 0.07, "{mode:?} {quality}: {}", level(&out, 62.0));
            assert!(level(&out, 69.0) > 0.07, "{mode:?} {quality}: {}", level(&out, 69.0));
            assert!(level(&out, 61.3) < 0.01 && level(&out, 68.7) < 0.01);
        }
    }
}

#[test]
fn harmonics_follow_their_fundamental_in_notes_mode() {
    // A note 40 cents sharp of C with five harmonics.
    let partials: Vec<f32> = (1..=5).map(|h| 48.4 + 12.0 * (h as f32).log2()).collect();
    let input = sines(&partials, 2.0);
    let out = run(&input, &Settings { shift: Some(ShiftMode::Notes), ..key(0, 0) });
    for h in 1..=5 {
        let landed = 48.0 + 12.0 * (h as f32).log2();
        assert!(level(&out, landed) > 0.07, "harmonic {h}: {}", level(&out, landed));
    }
    // Partial by partial, the fifth harmonic (a slightly flat E) would have gone its own way.
    let seventh = 48.4 + 12.0 * 7f32.log2();
    let input = sines(&[48.4, seventh], 2.0);
    let out = run(&input, &Settings { shift: Some(ShiftMode::Notes), ..key(0, 0) });
    assert!(level(&out, 48.0 + 12.0 * 7f32.log2()) > 0.07);
}

#[test]
fn routes_holds_and_mutes() {
    let input = sines(&[64.0, 67.0, 71.0], 2.0);
    let mut s = key(0, 0);
    s.map.route[4] = -1; // E goes to E flat
    s.map.mode[7] = NoteMode::Hold;
    s.map.mode[11] = NoteMode::Mute;
    let out = run(&input, &s);
    assert!(level(&out, 63.0) > 0.07 && level(&out, 64.0) < 0.01);
    assert!(level(&out, 67.0) > 0.09);
    assert!(level(&out, 71.0) < 0.005);
}

#[test]
fn exact_notes_from_midi() {
    let mut set = NoteSet::default();
    set.set(60, true);
    set.set(72, true);
    let mut s = Settings::default();
    s.map.exact = Some(set);
    let out = run(&sines(&[65.0, 70.5], 2.0), &s);
    assert!(level(&out, 60.0) > 0.07, "{}", level(&out, 60.0));
    assert!(level(&out, 72.0) > 0.07, "{}", level(&out, 72.0));
}

#[test]
fn resonators_put_noise_on_the_key() {
    let input = noise(3.0);
    for mode in [ResMode::Modal, ResMode::String] {
        let s = Settings { shift: None, res_mode: mode, res_mix: 1.0, decay: 2.0, ..key(9, 3) };
        let out = run(&input, &s);
        // A minor pentatonic: A is in, B flat is not.
        let (on, off) = (level(&out, 69.0), level(&out, 70.0));
        assert!(on > off * 4.0, "{mode:?}: {on} against {off}");
        let loud = rms(&out[out.len() / 2..]);
        assert!(loud > 0.005 && loud < 0.3, "{mode:?}: {loud}");
    }
}

#[test]
fn resonators_stay_bounded_on_their_own_note() {
    // A steady tone exactly on a resonator, with a very long decay.
    let input = sines(&[57.0, 60.0, 64.0], 6.0);
    for mode in [ResMode::Modal, ResMode::String] {
        let s = Settings { shift: None, res_mode: mode, res_mix: 1.0, decay: 20.0, limiter: false, ..key(0, 0) };
        let out = run(&input, &s);
        let peak = out.iter().fold(0.0f32, |a, v| a.max(v.abs()));
        assert!(peak < 1.5, "{mode:?}: {peak}");
    }
}

#[test]
fn latency_is_what_is_reported() {
    let mut input = vec![0.0f32; 24000];
    input[5000] = 1.0;
    for (s, name) in [
        (Settings { mix: 0.0, ..Settings::default() }, "dry"),
        (Settings { mix: 0.0, morph: 0.5, ..Settings::default() }, "dry with morph"),
        (Settings { shift: None, mix: 0.0, ..Settings::default() }, "no shift"),
        (Settings { quality: 3, mix: 0.0, gate_db: Some(-60.0), ..Settings::default() }, "deep with gate"),
    ] {
        let out = run(&input, &s);
        let at = out.iter().position(|v| v.abs() > 0.5);
        assert_eq!(at, Some(5000), "{name}");
    }
    // The processed path is delayed by the same amount: a click stays where it was.
    let s = Settings { map: Default::default(), morph: 0.3, ..Settings::default() };
    let out = run(&input, &s);
    let at = out.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
    assert!((at as i32 - 5000).abs() <= 2, "{at}");
}

#[test]
fn silence_stays_silent_and_settings_can_change_while_running() {
    let mut chain = Chain::new(SR);
    let input = noise(0.2);
    let mut settings = Settings::default();
    for step in 0..60 {
        settings.quality = step % 4;
        settings.shift = [None, Some(ShiftMode::Partials), Some(ShiftMode::Notes)][step % 3];
        settings.res_mix = if step % 5 < 2 { 0.0 } else { 0.7 };
        settings.res_mode = if step % 2 == 0 { ResMode::Modal } else { ResMode::String };
        settings.morph = if step % 7 < 3 { 0.0 } else { 0.5 };
        settings.map.allowed = rotate(SCALES[step % SCALES.len()].mask, step % 12);
        let (mut l, mut r) = (input.clone(), input.clone());
        chain.process(&mut l, &mut r, &settings, |_, _| {});
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite() && v.abs() < 4.0));
    }
    let mut chain = Chain::new(SR);
    let (mut l, mut r) = (vec![0.0f32; 48000], vec![0.0f32; 48000]);
    chain.process(&mut l, &mut r, &Settings { res_mix: 0.5, morph: 0.5, ..Settings::default() }, |_, _| {});
    assert!(l.iter().all(|v| v.abs() < 1e-9));
}

#[test]
fn harmonics_turn_one_note_into_a_tone() {
    // One held note, C2, and sines lying near its second, third and fifth harmonics and far
    // above its eighth.
    let mut set = NoteSet::default();
    set.set(48, true);
    let harmonic = |h: f32| 48.0 + 12.0 * h.log2();
    let input = sines(&[harmonic(2.0) + 0.4, harmonic(3.0) - 0.3, harmonic(5.0) + 0.2, harmonic(20.0)], 2.0);
    let timbre = |count, even| Some(Timbre { count, slope: 0.0, even, stretch: 1.0, force: 0.0 });
    let mut s = Settings::default();
    s.map.exact = Some(set);
    // Without harmonics everything lands on the note itself.
    s.map.timbre = timbre(1, 1.0);
    let plain = run(&input, &s);
    assert!(level(&plain, 48.0) > 0.1 && level(&plain, harmonic(3.0)) < 0.01);
    // With them, each sine lands on the harmonic next to it, and what lies beyond the last
    // harmonic is gone.
    s.map.timbre = timbre(8, 1.0);
    let rich = run(&input, &s);
    for h in [2.0, 3.0, 5.0] {
        assert!(level(&rich, harmonic(h)) > 0.07, "harmonic {h}: {}", level(&rich, harmonic(h)));
    }
    assert!(level(&rich, 48.0) < 0.01 && level(&rich, harmonic(8.0)) < 0.01 && level(&rich, harmonic(20.0)) < 0.01);
    // The even harmonics can be turned down.
    s.map.timbre = timbre(8, 0.25);
    let hollow = run(&input, &s);
    assert!((level(&hollow, harmonic(2.0)) / level(&rich, harmonic(2.0)) - 0.25).abs() < 0.05);
    assert!(level(&hollow, harmonic(3.0)) > 0.07);
}

#[test]
fn a_closed_input_rings_out_and_opens_without_a_click() {
    let input = noise(1.0);
    let mut chain = Chain::new(SR);
    let open = Settings { res_mix: 0.5, ..key(0, 0) };
    let closed = Settings { open: false, ..open };
    let (mut l, mut r) = (input.clone(), input.clone());
    chain.process(&mut l, &mut r, &open, |_, _| {});
    // Closed: after the latency and the fade nothing more comes out, however long the input
    // goes on (apart from the resonators dying away).
    for _ in 0..3 {
        l.copy_from_slice(&input);
        r.copy_from_slice(&input);
        chain.process(&mut l, &mut r, &closed, |_, _| {});
    }
    assert!(rms(&l[l.len() / 2..]) < 1e-3, "{}", rms(&l[l.len() / 2..]));
    // Opening again: the first samples out are quiet, not a step.
    l.copy_from_slice(&input);
    r.copy_from_slice(&input);
    chain.process(&mut l, &mut r, &Settings { shift: None, res_mix: 0.0, ..open }, |_, _| {});
    assert!(l[..48].iter().all(|v| v.abs() < 0.02));
    assert!(rms(&l[4800..]) > 0.05);
}

#[test]
fn opening_the_input_brings_no_stray_frequencies() {
    // A steady off-note sine, mapped onto one held note. The input is shut, then opened: what
    // comes out while it opens has to be the landing note and nothing else.
    let mut set = NoteSet::default();
    set.set(60, true);
    let mut s = Settings::default();
    s.map.exact = Some(set);
    let input = sines(&[63.4], 3.0);
    let mut chain = Chain::new(SR);
    let latency = chain.latency(&s) as usize;
    let (mut l, mut r) = (input.clone(), input.clone());
    let opens = 48000;
    let shut = Settings { open: false, ..s };
    chain.process(&mut l[..opens], &mut r[..opens], &shut, |_, _| {});
    chain.process(&mut l[opens..], &mut r[opens..], &s, |_, _| {});
    assert!(rms(&l[opens / 2..opens + latency - 64]) < 1e-5);
    // The first 60 ms of sound (level() weighs the second half of what it is given), set
    // against a sine on the landing note that fades in the same way: any short sound spreads
    // over neighbouring frequencies, and no more than that is allowed.
    let from = opens + latency;
    let ideal: Vec<f32> = sines(&[60.0], 3.0)
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let door = ((i as f32 - from as f32) / (0.015 * SR)).clamp(0.0, 1.0);
            v * (0.5 - 0.5 * (std::f32::consts::PI * door).cos())
        })
        .collect();
    let window = from - 2880..from + 2880;
    let landed = level(&l[window.clone()], 60.0);
    assert!((landed / level(&ideal[window.clone()], 60.0) - 1.0).abs() < 0.15, "{landed}");
    for stray in [63.4, 62.0, 64.0, 66.0, 69.0, 72.0, 79.0] {
        let (got, allowed) = (level(&l[window.clone()], stray), level(&ideal[window.clone()], stray));
        assert!(got < 1.5 * allowed + 0.002, "{stray}: {got} against {allowed}");
    }
}

#[test]
fn strength_gives_the_harmonics_their_levels() {
    // A sound with most of its energy low down: a strong sine near the note and a weak one
    // near its sixth harmonic.
    let mut set = NoteSet::default();
    set.set(48, true);
    let harmonic = |h: f32| 48.0 + 12.0 * h.log2();
    let low = sines(&[48.3], 3.0);
    let high = sines(&[harmonic(6.0) + 0.3], 3.0);
    let input: Vec<f32> = low.iter().zip(&high).map(|(a, b)| a + 0.02 * b).collect();
    let mut s = Settings::default();
    s.map.exact = Some(set);
    let mut ratio = |force: f32| {
        s.map.timbre = Some(Timbre { count: 8, slope: 0.0, even: 1.0, stretch: 1.0, force });
        let out = run(&input, &s);
        level(&out, harmonic(6.0)) / level(&out, 48.0)
    };
    let (plain, half, full) = (ratio(0.0), ratio(0.5), ratio(1.0));
    assert!((plain - 0.02).abs() < 0.006, "{plain}");
    assert!(half > 4.0 * plain && half < 0.5, "{half}");
    // Flat slope: at full strength the two harmonics that get any sound come out alike.
    assert!((full - 1.0).abs() < 0.3, "{full}");
}
