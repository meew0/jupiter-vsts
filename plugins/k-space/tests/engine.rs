use kspace::engine::seq::Seq;
use kspace::engine::{Engine, Params, Resume};

fn render(p: &Params, sr: f32, secs: f32, notes: &[u8]) -> (Vec<f32>, Vec<f32>) {
    let mut e = Engine::new(sr);
    let n = (secs * sr) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    for &note in notes {
        e.note_on(note, 0.8);
    }
    for (cl, cr) in l.chunks_mut(64).zip(r.chunks_mut(64)) {
        e.process(p, 120.0, cl, cr);
    }
    (l, r)
}

#[test]
fn every_sequence_makes_sane_sound() {
    for sr in [44100.0, 48000.0, 96000.0] {
        for seq in Seq::ALL {
            let p = Params { seq, ..Params::default() };
            let (l, r) = render(&p, sr, 3.0, &[45]);
            let peak = l.iter().chain(&r).fold(0.0f32, |a, b| a.max(b.abs()));
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{seq:?} at {sr}");
            assert!(peak > 0.01, "{seq:?} at {sr} is silent: {peak}");
            assert!(peak <= 1.0, "{seq:?} at {sr} clips: {peak}");
        }
    }
}

#[test]
fn keyboard_pitch_is_exact() {
    // In keyboard mode the TR of a gradient echo is the period of the note. Sub-sample
    // accurate lobes mean the repetition is exact even when the period isn't a whole number
    // of samples.
    let sr = 48000.0;
    let p = Params { seq: Seq::Gre, keytrack: true, evolve: 0.0, room: 0.0, ..Params::default() };
    for (note, hz) in [(45u8, 110.0f64), (57, 220.0), (64, 329.6276)] {
        let (l, _) = render(&p, sr, 2.0, &[note]);
        let x = &l[48000..];
        // Correlate against a shift of exactly 50 periods, and of slightly detuned ones.
        let corr = |hz: f64| {
            let lag = 50.0 * sr as f64 / hz;
            let (i, f) = (lag as usize, lag.fract() as f32);
            (0..20000).map(|n| x[n] * (x[n + i] * (1.0 - f) + x[n + i + 1] * f)).sum::<f32>()
        };
        let exact = corr(hz);
        assert!(exact > corr(hz * 1.003) && exact > corr(hz / 1.003), "note {note} is out of tune");
    }
}

#[test]
fn releases_to_silence() {
    let p = Params::default();
    let mut e = Engine::new(48000.0);
    let (mut l, mut r) = (vec![0.0; 48000], vec![0.0; 48000]);
    e.note_on(60, 1.0);
    e.process(&p, 120.0, &mut l, &mut r);
    e.note_off(60);
    for _ in 0..4 {
        e.process(&p, 120.0, &mut l, &mut r);
    }
    assert_eq!(e.active_voices(), 0);
    let tail = l[40000..].iter().fold(0.0f32, |a, b| a.max(b.abs()));
    assert!(tail < 1e-4, "still ringing: {tail}");
}

#[test]
fn survives_parameter_abuse() {
    let mut rng = 12345u32;
    let mut rnd = move || {
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (rng >> 8) as f32 / 16_777_216.0
    };
    let mut e = Engine::new(44100.0);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    for block in 0..6000 {
        let p = Params {
            seq: Seq::from_index((rnd() * 16.0) as usize),
            plane: (rnd() * 3.0) as usize,
            tilt: rnd() * 180.0 - 90.0,
            rotate: rnd() * 180.0 - 90.0,
            field: 0.2 + rnd() * 11.5,
            bore: (rnd() * 5.0) as usize,
            size: 0.4 + rnd() * 2.1,
            damping: rnd(),
            rattle: rnd(),
            gradient: rnd(),
            slew: 10.0 + rnd() * 390.0,
            keytrack: rnd() > 0.5,
            octave: (rnd() * 7.0) as i32 - 3,
            tune: rnd() * 24.0 - 12.0,
            tr_mult: 0.1 + rnd() * 9.9,
            sync: rnd() > 0.5,
            sync_beats: 0.125 + rnd() * 8.0,
            train: rnd(),
            bandwidth: rnd(),
            prep: rnd(),
            position: rnd(),
            evolve: rnd() * 32.0,
            layers: [rnd() * 1.5, rnd() * 1.5, rnd() * 1.5, rnd() * 1.5, rnd() * 1.5],
            coils: [rnd() * 1.5, rnd() * 1.5, rnd() * 1.5],
            one_shot: rnd() > 0.8,
            resume: [Resume::Off, Resume::Notes, Resume::Song][(rnd() * 2.99) as usize],
            ir_part: (rnd() * 3.0) as u8,
            group: 1 + (rnd() * 16.0) as u32,
            listen: rnd(),
            room: rnd(),
            width: rnd(),
            attack_ms: rnd() * 50.0,
            release_ms: rnd() * 500.0,
            vel_sens: rnd(),
            gain: 1.0,
        };
        if block % 7 == 0 {
            e.note_on((rnd() * 127.0) as u8, rnd());
        }
        if block % 31 == 0 {
            e.all_notes_off();
        }
        e.process(&p, (30.0 + rnd() * 270.0) as f64, &mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 1.0), "block {block}: {p:?}");
    }
}

/// Runs the engine until all voices have ended and returns how long that took in seconds.
fn seconds_until_silent(e: &mut Engine, p: &Params, limit: f32) -> f32 {
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
    let mut n = 0;
    while e.active_voices() > 0 && (n as f32) < limit * 48000.0 {
        e.process(p, 120.0, &mut l, &mut r);
        n += 64;
    }
    n as f32 / 48000.0
}

#[test]
fn one_shot_plays_exactly_one_shot() {
    for seq in Seq::ALL {
        let p = Params { seq, one_shot: true, ..Params::default() };
        let mut e = Engine::new(48000.0);
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        e.process(&p, 120.0, &mut l, &mut r);
        e.note_on(60, 1.0);
        // The key is let go straight away, the shot plays out regardless.
        e.process(&p, 120.0, &mut l, &mut r);
        e.note_off(60);
        let shot = seq.info().ts_s as f32;
        let t = seconds_until_silent(&mut e, &p, 3.0 * shot + 2.0);
        assert!(t <= shot + 0.1, "{seq:?} ran for {t} s, its shot is {shot} s");
        assert!(t > 0.004, "{seq:?} stopped right away");
    }
}

#[test]
fn inversion_and_readout_can_be_played_apart() {
    let run = |ir_part: u8| {
        let p = Params { seq: Seq::Flair, one_shot: true, ir_part, ..Params::default() };
        let mut e = Engine::new(48000.0);
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        e.process(&p, 120.0, &mut l, &mut r);
        e.note_on(60, 1.0);
        seconds_until_silent(&mut e, &p, 20.0)
    };
    let (full, inversion, readout) = (run(0), run(1), run(2));
    // A FLAIR pass is 30 % inversions, a pause, and 30 % echo trains.
    assert!((inversion - 0.3 * 7.0).abs() < 0.1, "inversion part: {inversion} s");
    assert!((readout - 0.3 * 7.0).abs() < 0.2, "readout part: {readout} s");
    assert!(full > inversion + readout, "full pass: {full} s");
}

#[test]
fn moving_the_scan_position_moves_the_scan() {
    let mut p = Params { seq: Seq::Dwi, evolve: 4.0, ..Params::default() };
    let mut e = Engine::new(48000.0);
    let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
    e.note_on(60, 1.0);
    for _ in 0..20 {
        e.process(&p, 120.0, &mut l, &mut r);
    }
    let progress = |e: &Engine| e.shared.progress.load(std::sync::atomic::Ordering::Relaxed) as f32 / 65535.0;
    assert!(progress(&e) > 0.1, "the scan didn't advance");
    p.position = 0.5;
    e.process(&p, 120.0, &mut l, &mut r);
    assert!((progress(&e) - 0.5).abs() < 0.02, "the scan didn't jump: {}", progress(&e));
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

#[test]
fn field_strength_is_more_than_a_volume_control() {
    // At low field the structure rings on after an echo train, at high field the eddy currents
    // brake it: compare how much sound is left in the pause between two trains of a TSE.
    let sr = 48000.0;
    let ring = |field: f32| {
        let p = Params { seq: Seq::Tse, field, room: 0.0, listen: 0.5, ..Params::default() };
        let (l, _) = render(&p, sr, 3.0, &[45]);
        // Envelope in 2 ms steps over the last two seconds: the quietest tenth against the rest.
        let mut env: Vec<f32> = l[48000..].chunks(96).map(rms).collect();
        env.sort_by(|a, b| a.total_cmp(b));
        let n = env.len();
        rms(&env[..n / 10]) / rms(&env[n / 2..])
    };
    let (low, mid, high) = (ring(0.5), ring(3.0), ring(9.4));
    assert!(low > 1.25 * mid && mid > 1.25 * high, "ringing in the pauses: {low} {mid} {high}");
}

#[test]
fn rattle_is_heard_at_any_field() {
    let sr = 48000.0;
    for field in [1.0, 1.5, 3.0, 7.0] {
        let level = |rattle: f32| {
            let p = Params { seq: Seq::Tse, field, rattle, room: 0.0, ..Params::default() };
            let (l, r) = render(&p, sr, 3.0, &[45]);
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 1.0), "rattle {rattle} at {field} T");
            rms(&l[24000..])
        };
        let (dry, half, full) = (level(0.0), level(0.5), level(1.0));
        assert!(half > 1.08 * dry, "half rattle at {field} T: {half} against {dry}");
        assert!(full > 1.15 * dry, "full rattle at {field} T: {full} against {dry}");
    }
}

#[test]
fn more_damping_is_quieter_and_rings_less() {
    let sr = 48000.0;
    let run = |damping: f32| {
        let p = Params { seq: Seq::Tse, damping, room: 0.0, listen: 0.5, ..Params::default() };
        let (l, _) = render(&p, sr, 3.0, &[45]);
        let level = rms(&l[48000..]);
        let mut env: Vec<f32> = l[48000..].chunks(96).map(rms).collect();
        env.sort_by(|a, b| a.total_cmp(b));
        let n = env.len();
        (level, rms(&env[..n / 10]) / rms(&env[n / 2..]))
    };
    let (ringing, neutral, damped) = (run(0.0), run(0.5), run(1.0));
    assert!(ringing.0 > 1.1 * neutral.0 && neutral.0 > 1.1 * damped.0, "levels: {} {} {}", ringing.0, neutral.0, damped.0);
    assert!(ringing.1 > neutral.1 && neutral.1 > damped.1, "ringing in the pauses: {} {} {}", ringing.1, neutral.1, damped.1);
}

#[test]
fn release_fades_the_sequence_out() {
    // Hold a gradient echo for half a second, let go, and listen to the 100 ms that start
    // 100 ms later: with a long release the sequence is still running there, at about two
    // thirds of its level; with a short one only the room is left.
    let sr = 48000.0;
    let tail = |release_ms: f32| {
        let p = Params { seq: Seq::Gre, release_ms, room: 0.0, ..Params::default() };
        let mut e = Engine::new(sr);
        let (mut l, mut r) = (vec![0.0; 48000], vec![0.0; 48000]);
        e.note_on(45, 0.8);
        for (cl, cr) in l[..24000].chunks_mut(64).zip(r[..24000].chunks_mut(64)) {
            e.process(&p, 120.0, cl, cr);
        }
        e.note_off(45);
        for (cl, cr) in l[24000..].chunks_mut(64).zip(r[24000..].chunks_mut(64)) {
            e.process(&p, 120.0, cl, cr);
        }
        (rms(&l[12000..24000]), rms(&l[28800..33600]), e.active_voices())
    };
    let (held, long, _) = tail(500.0);
    let (_, short, voices) = tail(5.0);
    assert_eq!(voices, 0);
    assert!(long > 0.4 * held && long < 0.9 * held, "half a second of release: {long} after {held}");
    assert!(short < 0.02 * held, "5 ms of release: {short} after {held}");
}

#[test]
fn resumed_notes_carry_the_scan_on() {
    // Repeated short notes: without Resume every one starts at the scan position, with it each
    // starts where the last one stopped.
    let progress = |e: &Engine| e.shared.progress.load(std::sync::atomic::Ordering::Relaxed);
    let play = |resume: Resume| {
        let p = Params { seq: Seq::Dwi, evolve: 4.0, release_ms: 5.0, resume, ..Params::default() };
        let mut e = Engine::new(48000.0);
        let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
        let mut starts = Vec::new();
        for _ in 0..4 {
            e.note_on(60, 1.0);
            e.process(&p, 120.0, &mut l[..64], &mut r[..64]);
            starts.push(progress(&e) as f32 / 65535.0);
            for _ in 0..5 {
                e.process(&p, 120.0, &mut l, &mut r);
            }
            e.note_off(60);
            for _ in 0..3 {
                e.process(&p, 120.0, &mut l, &mut r);
            }
            assert_eq!(e.active_voices(), 0);
        }
        (starts, progress(&e))
    };
    let (plain, idle) = play(Resume::Off);
    assert!(plain.iter().all(|&s| s < 0.02), "without resume: {plain:?}");
    assert_eq!(idle, u32::MAX);
    let (resumed, idle) = play(Resume::Notes);
    assert!(resumed.windows(2).all(|w| w[1] > w[0] + 0.02), "with resume: {resumed:?}");
    // The slider stays where the scan stopped.
    assert!(idle != u32::MAX && idle as f32 / 65535.0 > resumed[3]);
}

/// Plays a short note with the transport running from `from` seconds and returns where in the
/// scan it started.
fn note_at(e: &mut Engine, p: &Params, from: f64) -> f32 {
    let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
    e.set_transport(true, from);
    e.note_on(60, 1.0);
    e.process(p, 120.0, &mut l[..64], &mut r[..64]);
    let at = e.shared.progress.load(std::sync::atomic::Ordering::Relaxed) as f32 / 65535.0;
    for i in 0..5 {
        e.set_transport(true, from + 0.1 * i as f64 + 64.0 / 48000.0);
        e.process(p, 120.0, &mut l, &mut r);
    }
    e.note_off(60);
    for i in 5..8 {
        e.set_transport(true, from + 0.1 * i as f64 + 64.0 / 48000.0);
        e.process(p, 120.0, &mut l, &mut r);
    }
    at
}

#[test]
fn starting_the_transport_starts_the_scan_again() {
    let p = Params { seq: Seq::Dwi, evolve: 4.0, release_ms: 5.0, ..Params::default() };
    let mut e = Engine::new(48000.0);
    let first = note_at(&mut e, &p, 0.0);
    let second = note_at(&mut e, &p, 0.8);
    assert!(first < 0.02 && second > first + 0.02, "{first} {second}");
    // Stop, and play from the beginning again.
    e.set_transport(false, 1.6);
    let again = note_at(&mut e, &p, 0.0);
    assert!(again < 0.02, "the scan didn't go back: {again}");
}

#[test]
fn song_lock_follows_the_song_time() {
    let p = Params { seq: Seq::Dwi, evolve: 4.0, release_ms: 5.0, resume: Resume::Song, ..Params::default() };
    let mut e = Engine::new(48000.0);
    // The DWI scan is 48 s long: at four times the speed, 3 s of song is a quarter of it.
    let at = note_at(&mut e, &p, 3.0);
    assert!((at - 0.25).abs() < 0.01, "{at}");
    // Wherever it was before, the same song time is the same place.
    note_at(&mut e, &p, 7.0);
    let again = note_at(&mut e, &p, 3.0);
    assert!((again - at).abs() < 0.002, "{at} {again}");
}
