//! End-to-end checks of the engine: that every frequency arrives when the curve says it does,
//! that nothing is lost on the way, and that a loop rings at the note it is tuned to.

use std::f32::consts::TAU;

use ananke::dsp::curve::{note_hz, Curve, Kind, KernelSpec, Law, Plan, Spacing, Steps};
use ananke::dsp::design::Designer;
use ananke::dsp::{Engine, Mode, Settings, LATENCY};

const SR: f32 = 48000.0;

fn engine() -> Engine {
    let mut e = Engine::new(SR);
    e.offline = true;
    e
}

/// Runs a mono signal through the engine in uneven blocks; gives both channels, with the
/// latency taken off the front.
fn run(e: &mut Engine, input: &[f32], s: &Settings) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = run_raw(e, input, s);
    (l.split_off(LATENCY), r.split_off(LATENCY))
}

fn run_raw(e: &mut Engine, input: &[f32], s: &Settings) -> (Vec<f32>, Vec<f32>) {
    let mut l = input.to_vec();
    l.resize(l.len() + LATENCY, 0.0);
    let mut r = l.clone();
    let (mut at, mut block) = (0, 1);
    while at < l.len() {
        let end = (at + block).min(l.len());
        e.process(&mut l[at..end], &mut r[at..end], s, |_, _| {});
        at = end;
        block = block * 7 % 613 + 1;
    }
    assert!(l.iter().chain(&r).all(|v| v.is_finite()));
    (l, r)
}

fn impulse(seconds: f32) -> Vec<f32> {
    let mut x = vec![0.0; (seconds * SR) as usize];
    x[0] = 1.0;
    x
}

fn noise(seconds: f32) -> Vec<f32> {
    let mut seed = 0x2545f491u32;
    (0..(seconds * SR) as usize)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) as f32 / (1u32 << 23) as f32 * 0.4 - 0.2
        })
        .collect()
}

fn energy(x: &[f32]) -> f64 {
    x.iter().map(|v| (*v as f64).powi(2)).sum()
}

/// When the energy around `hz` arrives in `x`, in seconds: the centre of gravity of the signal
/// seen through a narrow window in frequency.
fn arrival(x: &[f32], hz: f32) -> f32 {
    let w = TAU * hz / SR;
    let width = (SR / hz * 12.0) as usize;
    let hop = width / 8;
    let (mut sum, mut moment) = (0.0f64, 0.0f64);
    let mut at = 0;
    while at + width < x.len() {
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for i in 0..width {
            let win = 0.5 - 0.5 * (TAU * i as f32 / width as f32).cos();
            re += x[at + i] * win * (w * i as f32).cos();
            im += x[at + i] * win * (w * i as f32).sin();
        }
        let p = (re * re + im * im) as f64;
        sum += p;
        moment += p * (at + width / 2) as f64;
        at += hop;
    }
    (moment / sum) as f32 / SR
}

/// The level of one frequency over a stretch of signal.
fn level(x: &[f32], hz: f32) -> f32 {
    let w = TAU * hz / SR;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, v) in x.iter().enumerate() {
        let win = 0.5 - 0.5 * (TAU * i as f32 / x.len() as f32).cos();
        re += (v * win * (w * i as f32).cos()) as f64;
        im += (v * win * (w * i as f32).sin()) as f64;
    }
    ((re * re + im * im).sqrt() / x.len() as f64 * 4.0) as f32
}

fn path() -> Settings {
    Settings { mode: Mode::Path, distance: 0.4, ..Settings::default() }
}

#[test]
fn nothing_in_nothing_out_and_zero_distance_is_a_wire() {
    let mut e = engine();
    let s = Settings { distance: 0.0, ..path() };
    let x = noise(0.3);
    let (l, _) = run(&mut e, &x, &s);
    let err: f64 = x.iter().zip(&l).map(|(a, b)| ((a - b) as f64).powi(2)).sum();
    assert!(err < 1e-6 * energy(&x), "zero distance changes the signal: {err}");
    let (l, _) = run(&mut engine(), &vec![0.0; 4000], &path());
    assert!(l.iter().all(|v| *v == 0.0));
}

#[test]
fn a_path_keeps_all_the_energy() {
    for law in [Law::Whistler, Law::Nose, Law::Pulsar, Law::Pipe, Law::Spring, Law::Swell, Law::Even] {
        let s = Settings { curve: Curve { law, ..Curve::default() }, ..path() };
        // Counting what comes ahead of the first arrival, within the latency.
        let (l, _) = run_raw(&mut engine(), &impulse(1.0), &s);
        let e = energy(&l);
        assert!((e - 1.0).abs() < 0.01, "{law:?} gives an energy of {e}");
    }
}

#[test]
fn frequencies_arrive_when_the_whistler_law_says() {
    let s = path();
    let (l, _) = run(&mut engine(), &impulse(1.0), &s);
    let plan = Plan::new(&s.path_spec(0, SR));
    for hz in [150.0f32, 300.0, 700.0, 1500.0, 4000.0, 9000.0] {
        let (got, want) = (arrival(&l, hz), plan.tau(hz as f64) as f32);
        assert!((got - want).abs() < 0.012, "{hz} Hz arrives at {got} s, not {want} s");
    }
    // High before low, and the last of it at the distance.
    assert!(arrival(&l, 6000.0) < arrival(&l, 400.0));
    assert!((plan.tau(100.0) - 0.4).abs() < 1e-6 && plan.tau(12000.0).abs() < 1e-6);
}

#[test]
fn reverse_turns_the_order_round() {
    let s = Settings { curve: Curve { reverse: true, ..Curve::default() }, ..path() };
    let (l, _) = run(&mut engine(), &impulse(1.0), &s);
    assert!(arrival(&l, 6000.0) > arrival(&l, 400.0) + 0.1);
}

#[test]
fn the_anchor_lands_on_the_distance() {
    let s = Settings { curve: Curve { law: Law::Even, lo: 50.0, hi: 12800.0, ..Curve::default() }, distance: 0.25, anchor: Some(800.0), ..path() };
    let plan = Plan::new(&s.path_spec(0, SR));
    assert!((plan.tau(800.0) - 0.25).abs() < 1e-6);
    let (l, _) = run(&mut engine(), &impulse(1.0), &s);
    let got = arrival(&l, 800.0);
    assert!((got - 0.25).abs() < 0.01, "800 Hz arrives at {got} s");
}

#[test]
fn steps_send_each_note_of_the_scale_one_interval_later() {
    // C major, repeating in every octave, an eighth of a second per step, highest note first
    // turned round to lowest first.
    let curve = Curve { law: Law::Even, reverse: true, steps: Steps::Scale, spacing: Spacing::Even, wrap: true, root: 0, ..Curve::default() };
    let s = Settings { curve, distance: 0.125, ..path() };
    let plan = Plan::new(&s.path_spec(0, SR));
    for (degree, semis) in [0, 2, 4, 5, 7, 9, 11].into_iter().enumerate() {
        for octave in [3.0, 5.0] {
            let hz = note_hz(12.0 * (octave + 1.0) + semis as f64);
            assert!((plan.tau(hz) - 0.125 * degree as f64).abs() < 1e-6, "degree {degree}: {}", plan.tau(hz));
        }
    }
    // Notes outside the scale go with the nearest note in it (the lower of two).
    assert_eq!(plan.tau(note_hz(61.0)), plan.tau(note_hz(60.0)));
    // And in sound: a chord comes out as an arpeggio.
    let n = (1.5 * SR) as usize;
    let chord: Vec<f32> = (0..n).map(|i| if i < 2400 { [60.0, 64.0, 67.0].iter().map(|m| (TAU * note_hz(*m) as f32 * i as f32 / SR).sin() * 0.2).sum() } else { 0.0 }).collect();
    let (l, _) = run(&mut engine(), &chord, &s);
    // Each note is loudest in the eighth of a second that is its turn.
    for (note, turn) in [(60.0, 0), (64.0, 2), (67.0, 4)] {
        let hz = note_hz(note) as f32;
        let slot = |i: usize| level(&l[i * 6000..(i + 1) * 6000], hz);
        let loudest = (0..7).max_by(|a, b| slot(*a).total_cmp(&slot(*b))).unwrap();
        assert_eq!(loudest, turn, "note {note}");
        assert!(slot(turn) > 4.0 * slot((turn + 3) % 7));
    }
}

#[test]
fn an_echo_spreads_every_repeat_once_more() {
    let s = Settings { distance: 0.1, echo: 0.3, feedback: 0.7, ..path() };
    let (l, _) = run_raw(&mut engine(), &impulse(2.0), &s);
    let whole = energy(&l);
    // Less than the sum of the passes at full strength, since the echo is damped.
    assert!(whole > 1.4 && whole < 1.0 / (1.0 - 0.49), "energy with echoes: {whole}");
    let l = &l[LATENCY..];
    let plan = Plan::new(&s.path_spec(0, SR));
    let hz = 400.0f32;
    let tau = plan.tau(hz as f64) as f32;
    // The first three passes of 400 Hz, each cut out of the signal by its time.
    for pass in 1..=3 {
        let want = (pass - 1) as f32 * 0.3 + pass as f32 * tau;
        let (from, to) = (((want - 0.1) * SR) as usize, ((want + 0.1) * SR) as usize);
        let got = arrival(&l[from..to], hz) + from as f32 / SR;
        assert!((got - want).abs() < 0.012, "pass {pass} of {hz} Hz arrives at {got} s, not {want} s");
    }
}

#[test]
fn the_ears_can_be_at_different_distances() {
    let s = Settings { stereo: 1.0, ..path() };
    let (l, r) = run(&mut engine(), &impulse(1.0), &s);
    // The left ear is right at the source.
    assert!((l[0] - 1.0).abs() < 1e-3 && energy(&l[1..]) < 1e-4, "{} {}", l[0], energy(&l[1..]));
    assert!(arrival(&r, 300.0) > 0.1);
}

#[test]
fn a_loop_rings_at_its_note_and_its_partials_follow_the_curve() {
    let mut designer = Designer::new();
    for (note, amount, half) in [(45u8, 0.0f32, false), (33, 0.0, false), (69, 0.0, false), (57, 0.5, false), (45, 0.8, false), (57, 0.0, true), (50, 0.6, true)] {
        let f0 = note_hz(note as f64) as f32;
        let spec = KernelSpec { curve: Curve::default(), kind: Kind::Loop { f0, amount, half, damping: 9000.0 }, sr: SR };
        let plan = Plan::new(&spec);
        let mut partials = Vec::new();
        plan.partials(&mut partials, 6);
        assert!((partials[0] / f0 - 1.0).abs() < 0.002, "note {note}: first partial at {} Hz for {f0}", partials[0]);
        if amount == 0.0 && !half {
            assert!((partials[2] / f0 - 3.0).abs() < 0.03, "a plain string is harmonic: {partials:?}");
        }
        if amount > 0.0 && !half {
            assert!(partials[2] / f0 > 3.1, "a stiff one is stretched: {partials:?}");
        }
        // The kernel really is a delay of that much at the fundamental.
        let h = designer.impulse(&spec, 8192);
        assert_eq!(h[0], 0.0);
        assert!((energy(&h) - 1.0).abs() < 0.03);
    }
}

/// The gain of a system at one frequency, from its impulse response.
fn gain(h: &[f32], hz: f32) -> f32 {
    let w = (TAU * hz / SR) as f64;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, v) in h.iter().enumerate() {
        re += *v as f64 * (w * i as f64).cos();
        im += *v as f64 * (w * i as f64).sin();
    }
    (re * re + im * im).sqrt() as f32
}

#[test]
fn a_resonator_sounds_the_note_it_is_tuned_to() {
    for (note, feedback, stiffness) in [(45u8, 0.6f32, 0.0f32), (57, 0.6, 0.5), (64, -0.6, 0.0), (40, 0.7, 0.9), (84, 0.5, 0.3), (28, 0.6, 0.2)] {
        let mut s = Settings { mode: Mode::Resonator, feedback, stiffness, damping: 9000.0, ..Settings::default() };
        s.notes[0] = note;
        // A click once the gate has opened.
        let mut x = vec![0.0; (4.0 * SR) as usize];
        x[2000] = 1.0;
        let (l, r) = run(&mut engine(), &x, &s);
        assert_eq!(l, r);
        let f0 = note_hz(note as f64) as f32;
        // The peak is on the note to within three cents.
        let best = (-30..=30).map(|c| c as f32).max_by(|a, b| gain(&l, f0 * (a / 1200.0).exp2()).total_cmp(&gain(&l, f0 * (b / 1200.0).exp2()))).unwrap();
        assert!(best.abs() <= 3.0, "note {note} rings {best} cents off");
        assert!(gain(&l, f0) > 1.4 * gain(&l, f0 * 1.03), "note {note} does not stand out");
        assert!(l.iter().all(|v| v.abs() < 4.0));
    }
}

#[test]
fn notes_can_change_while_the_resonator_rings() {
    let mut e = engine();
    let mut s = Settings { mode: Mode::Resonator, feedback: 0.7, ..Settings::default() };
    let mut click = vec![0.0; (2.0 * SR) as usize];
    click[0] = 1.0;
    for chord in [[48u8, 55, 64], [50, 57, 65], [41, 48, 57]] {
        s.notes[..3].copy_from_slice(&chord);
        s.count = 3;
        run(&mut e, &noise(0.3), &s);
        let (l, _) = run(&mut e, &click, &s);
        for note in chord {
            let f0 = note_hz(note as f64) as f32;
            assert!(gain(&l, f0) > 3.0 * gain(&l, f0 * 1.03), "{note} is missing from the chord");
        }
    }
    // Closing the gate lets it ring out.
    s.gate = false;
    let (l, _) = run(&mut e, &noise(3.0), &s);
    assert!(l[l.len() - 4800..].iter().all(|v| v.abs() < 1e-3));
}

#[test]
fn settings_can_change_under_way() {
    let mut e = engine();
    e.offline = false;
    let x = noise(0.2);
    let mut s = path();
    for i in 0..40 {
        s.distance = 0.01 + 0.05 * i as f32;
        s.stereo = (i as f32 * 0.7).sin();
        s.feedback = 0.9 * (i as f32 * 0.3).cos();
        s.curve.law = [Law::Whistler, Law::Nose, Law::Pipe, Law::Spring, Law::Even][i % 5];
        s.curve.steps = if i % 3 == 0 { Steps::Semitones } else { Steps::Off };
        s.mode = if i % 11 > 7 { Mode::Resonator } else { Mode::Path };
        let (l, r) = run(&mut e, &x, &s);
        assert!(l.iter().chain(&r).all(|v| v.abs() < 8.0));
    }
}

#[test]
fn the_hardest_feedback_stays_within_bounds() {
    let x = noise(3.0);
    for (echo, feedback, law) in [(0.0005, 1.0, Law::Whistler), (0.036, 0.98, Law::Spring), (0.2, -1.0, Law::Even), (0.001, 0.98, Law::Pipe)] {
        let s = Settings { curve: Curve { law, lo: 60.0, ..Curve::default() }, distance: 0.04, echo, feedback, damping: 20000.0, ..path() };
        let (l, r) = run(&mut engine(), &x, &s);
        let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak < 6.0, "{law:?} with an echo of {echo} s reaches {peak}");
    }
    for feedback in [1.0, -1.0] {
        let mut s = Settings { mode: Mode::Resonator, feedback, stiffness: 1.0, damping: 20000.0, ..Settings::default() };
        s.notes = [24, 36, 60, 84, 96, 108];
        s.count = 6;
        let (l, _) = run(&mut engine(), &x, &s);
        let peak = l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak < 12.0, "a resonator at full decay reaches {peak}");
    }
}

#[test]
fn a_resonator_always_dies_away() {
    // Every law at every stiffness, high notes and low: a click must be gone long after the
    // decay time, with the limiter out of the way.
    let mut click = vec![0.0; (6.0 * SR) as usize];
    click[2000] = 1.0;
    for law in [Law::Whistler, Law::Nose, Law::Pulsar, Law::Pipe, Law::Spring, Law::Swell, Law::Even] {
        for stiffness in [0.0, 0.5, 0.9, 1.0] {
            for (note, stereo) in [(28u8, 0.0), (57, 0.4), (84, 0.0), (96, -1.0)] {
                for feedback in [0.5f32, -0.5] {
                    let mut s = Settings { mode: Mode::Resonator, curve: Curve { law, lo: 100.0, hi: 12000.0, ..Curve::default() }, feedback, stiffness, stereo, damping: 20000.0, limiter: false, ..Settings::default() };
                    s.notes[0] = note;
                    assert!(s.decay() < 1.0);
                    let (l, r) = run(&mut engine(), &click, &s);
                    let tail = l[l.len() - 4800..].iter().chain(&r[r.len() - 4800..]).fold(0.0f32, |m, v| m.max(v.abs()));
                    assert!(tail < 1e-3, "{law:?}, stiffness {stiffness}, note {note}, feedback {feedback}: still at {tail} after six seconds");
                }
            }
        }
    }
}

#[test]
fn an_echo_at_full_feedback_dies_away_too() {
    let mut click = vec![0.0; (8.0 * SR) as usize];
    click[0] = 1.0;
    for (law, reverse) in [(Law::Whistler, false), (Law::Whistler, true), (Law::Nose, false), (Law::Pipe, false), (Law::Even, true)] {
        let s = Settings { curve: Curve { law, reverse, ..Curve::default() }, distance: 0.003, echo: 0.002, feedback: 0.98, damping: 20000.0, limiter: false, ..path() };
        let (l, _) = run(&mut engine(), &click, &s);
        let tail = l[l.len() - 4800..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(tail < 1e-3, "{law:?} reversed {reverse}: still at {tail}");
    }
}

#[test]
fn the_limiter_holds_the_wet_signal_under_full_scale() {
    // A sine right on the note of a long-ringing string builds up far past full scale.
    let mut s = Settings { mode: Mode::Resonator, feedback: 0.9, stiffness: 0.0, ..Settings::default() };
    s.notes[0] = 57;
    let x: Vec<f32> = (0..(3.0 * SR) as usize).map(|i| (TAU * 220.0 * i as f32 / SR).sin() * 0.9).collect();
    let peak = |s: &Settings| run(&mut engine(), &x, s).0.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let free = peak(&Settings { limiter: false, ..s });
    assert!(free > 1.3, "without the limiter it reaches {free}");
    assert!(peak(&s) <= 1.0001);
}

#[test]
fn bypass_and_mix() {
    let x = noise(0.3);
    let (l, _) = run(&mut engine(), &x, &Settings { bypass: true, ..path() });
    assert!(x.iter().zip(&l).all(|(a, b)| (a - b).abs() < 1e-6));
    let (l, _) = run(&mut engine(), &x, &Settings { mix: 0.0, gain: 0.5, ..path() });
    assert!(x.iter().zip(&l).all(|(a, b)| (a * 0.5 - b).abs() < 1e-6));
}
