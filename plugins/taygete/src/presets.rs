//! Factory beats, pattern variations, kit building and user preset storage.

use std::path::PathBuf;

use crate::library::{self, Library};
use crate::model::*;

pub struct FactoryBeat {
    pub name: &'static str,
    pub tempo: f32,
    pub groove: (GrooveKind, f32),
    /// One row per slot (Kick, Snare, Clap, Closed Hat, Open Hat, Tom, Perc, FX).
    pub a: [&'static str; NUM_SLOTS],
    /// Pattern B. `""` rows copy pattern A.
    pub b: [&'static str; NUM_SLOTS],
}

const E: &str = "................";

/// Row syntax: `.` rest, `x` hit, `X` accent, `o` soft, `g` ghost, `r` 2x roll, `R` 3x roll,
/// `t` 4x roll, `?` hit with 50% chance.
pub fn parse_row(s: &str) -> StepRow {
    let mut row = [Step::default(); MAX_STEPS];
    for (i, c) in s.chars().take(MAX_STEPS).enumerate() {
        row[i] = match c {
            'x' => Step::on(100),
            'X' => Step::on(124),
            'o' => Step::on(74),
            'g' => Step::on(42),
            'r' => Step { vel: 96, roll: 2, chance: 100 },
            'R' => Step { vel: 96, roll: 3, chance: 100 },
            't' => Step { vel: 92, roll: 4, chance: 100 },
            '?' => Step { vel: 88, roll: 1, chance: 50 },
            _ => Step::default(),
        };
    }
    row
}

/// Factory rows are one bar of 4/4.
pub const FACTORY_STEPS: usize = 16;

/// Fits a factory row to a bar of `len` steps: cut short, or repeated to fill a longer bar.
pub fn fit_row(row: &StepRow, len: usize) -> StepRow {
    let mut out = [Step::default(); MAX_STEPS];
    for (i, st) in out.iter_mut().enumerate().take(len.min(MAX_STEPS)) {
        *st = row[i % FACTORY_STEPS];
    }
    out
}

pub const FACTORY: &[FactoryBeat] = &[
    FactoryBeat {
        name: "Four on the Floor",
        tempo: 124.0,
        groove: (GrooveKind::Swing16, 0.15),
        a: ["X...X...X...X...", E, "....X.......X...", "o.x.o.x.o.x.o.x.", "..x...x...x...x.", E, "......g......g..", E],
        b: ["X...X...X...X...", E, "....X.......X..o", "o.x.o.x.o.x.o.xr", "..x...x...x...x.", "..............o.", "......g......g..", "X..............."],
    },
    FactoryBeat {
        name: "Boom Bap",
        tempo: 90.0,
        groove: (GrooveKind::Swing16, 0.55),
        a: ["X......x..x.....", "....X.......X...", E, "x.o.x.o.x.o.x.o.", E, E, ".......g......g.", E],
        b: ["X......x..x..x..", "....X..g....X...", E, "x.o.x.o.x.o.x.or", "..............x.", E, ".......g......g.", E],
    },
    FactoryBeat {
        name: "Trap Bounce",
        tempo: 140.0,
        groove: (GrooveKind::Straight, 0.0),
        a: ["X.....x...x.....", E, "........X.......", "x.x.x.x.x.xRx.x.", "......x.........", E, "...g......g.....", E],
        b: ["X.....x....x..x.", "..............g.", "........X.......", "x.x.xtx.x.x.xRxr", "......x.........", "............o.o.", "...g......g.....", E],
    },
    FactoryBeat {
        name: "Half-Time Haze",
        tempo: 150.0,
        groove: (GrooveKind::LaidBack, 0.4),
        a: ["X.........x.....", "........X.......", E, "x...x...x...x...", "..x.......x.....", E, "......g.......g.", E],
        b: ["X........xx.....", "........X......g", E, "x...x...x..rx...", "..x.......x.....", ".............o.o", "......g.......g.", E],
    },
    FactoryBeat {
        name: "Breakbeat",
        tempo: 132.0,
        groove: (GrooveKind::Swing16, 0.25),
        a: ["X.x.......x.....", "....X..g.g..X...", E, "x.x.x.x.x.x.x.x.", E, E, "..g...........g.", E],
        b: ["X.x.......xx....", "....X..g.g..X.g.", E, "x.x.x.x.x.x.x.x.", "..............x.", E, "..g...........g.", E],
    },
    FactoryBeat {
        name: "Two-Step Drum & Bass",
        tempo: 172.0,
        groove: (GrooveKind::Straight, 0.0),
        a: ["X.........X.....", "....X.......X...", E, "x.x.x.x.x.x.x.x.", E, E, ".g.....g.g......", E],
        b: ["X.........X..x..", "....X.......X..g", E, "x.x.x.x.x.x.x.x.", "......x.........", E, ".g.....g.g......", E],
    },
    FactoryBeat {
        name: "UK Garage",
        tempo: 132.0,
        groove: (GrooveKind::Swing16, 0.6),
        a: ["X.........x.....", E, "....X.......X...", "..x...x...x...x.", E, E, ".g.g...g.g...g..", E],
        b: ["X......x..x.....", ".......g........", "....X.......X...", "..x...x...x..rx.", "..............x.", E, ".g.g...g.g...g..", E],
    },
    FactoryBeat {
        name: "Warehouse Techno",
        tempo: 134.0,
        groove: (GrooveKind::Straight, 0.0),
        a: ["X...X...X...X...", E, "....x.......x...", "oooooooooooooooo", "..X...X...X...X.", E, "...x..x...x..x..", E],
        b: ["X...X...X...X...", E, "....x.......x...", "oooooooooooooooo", "..X...X...X...X.", "..........o..o..", "...x..x...x..x..", "X..............."],
    },
    FactoryBeat {
        name: "Electro",
        tempo: 126.0,
        groove: (GrooveKind::Straight, 0.0),
        a: ["X.....x...X.....", "....X.......X...", E, "x.xxx.xxx.xxx.xx", E, E, "..........g.....", E],
        b: ["X.....x...X..x..", "....X.......X.x.", E, "x.xxx.xxx.xxx.xx", "..............x.", E, "..........g.....", E],
    },
    FactoryBeat {
        name: "Dembow",
        tempo: 96.0,
        groove: (GrooveKind::Straight, 0.0),
        a: ["X...X...X...X...", "...x..x....x..x.", E, "x.x.x.x.x.x.x.x.", E, E, "......g.......g.", E],
        b: ["X...X...X...X...", "...x..x....x..x.", "..............X.", "x.x.x.x.x.x.x.x.", E, ".............o..", "......g.......g.", E],
    },
    FactoryBeat {
        name: "Afro Pulse",
        tempo: 108.0,
        groove: (GrooveKind::Swing16, 0.3),
        a: ["X.....x.X.....x.", E, "....x.......x...", "x.xx.xx.x.xx.xx.", E, "..o..o....o..o..", "x..x..x...x.x...", E],
        b: ["X.....x.X.....x.", E, "....x.......x..o", "x.xx.xx.x.xx.xx.", "......x.........", "..o..o....o.oo..", "x..x..x...x.x...", E],
    },
    FactoryBeat {
        name: "Disco Lights",
        tempo: 118.0,
        groove: (GrooveKind::Tight, 0.5),
        a: ["X...X...X...X...", "....X.......X...", E, "xxxxxxxxxxxxxxxx", "..X...X...X...X.", E, E, E],
        b: ["X...X...X...X...", "....X.......X.gg", "............x...", "xxxxxxxxxxxxxxxx", "..X...X...X...X.", E, E, E],
    },
    FactoryBeat {
        name: "Pocket Funk",
        tempo: 102.0,
        groove: (GrooveKind::Swing16, 0.4),
        a: ["X..x......x..x..", "....X..g.g..X..g", E, "x.x.x.x.x.x.x.x.", E, E, "..g.............", E],
        b: ["X..x......xx.x..", "....X..g.g..X.gg", E, "x.x.x.x.x.x.x.x.", "......x.........", E, "..g.............", E],
    },
    FactoryBeat {
        name: "Dusty Lo-Fi",
        tempo: 78.0,
        groove: (GrooveKind::Drunk, 0.55),
        a: ["X.......x.x.....", "....X.......X...", E, "x.x.x.x.x.x.x.x.", E, E, "...g.......?....", E],
        b: ["X.......x.x...x.", "....X.......X...", E, "x.x.x.x.x.x.x?x.", "..........x.....", E, "...g.......?....", E],
    },
    FactoryBeat {
        name: "Footwork",
        tempo: 160.0,
        groove: (GrooveKind::Straight, 0.0),
        a: ["X..X..X...X..X..", E, "....X.......X...", "x.x.x.x.x.x.x.x.", E, "......o.......o.", "..x.......x.....", E],
        b: ["X..X..X...X..X.x", "............g.g.", "....X.......X...", "x.x.x.x.xRx.x.x.", E, "......o.....o.o.", "..x.......x.....", E],
    },
    FactoryBeat {
        name: "Shuffle House",
        tempo: 122.0,
        groove: (GrooveKind::Shuffle, 0.6),
        a: ["X...X...X...X...", E, "....X.......X...", "xxxxxxxxxxxxxxxx", "..x...x...x...x.", E, "...g.....g......", E],
        b: ["X...X...X...X..x", E, "....X.......X...", "xxxxxxxxxxxxxxxx", "..x...x...x...x.", "..............o.", "...g.....g......", E],
    },
    FactoryBeat {
        name: "Chopped Break",
        tempo: 165.0,
        groove: (GrooveKind::Straight, 0.0),
        a: ["X.x.......X.....", "....X..g.x..X..g", E, "x.x.x.x.x.x.x.x.", E, E, E, E],
        b: ["X.x...X...X.....", "....X..g.x.xX.r.", E, "x.x.x.x.x.x.x.x.", "......x.........", E, E, E],
    },
    FactoryBeat {
        name: "Dub Chords",
        tempo: 120.0,
        groove: (GrooveKind::Swing16, 0.2),
        a: ["X...X...X...X...", E, "....o.......o...", "..o...o...o...o.", E, E, ".g..g..g.g..g..g", "...x......x....."],
        b: ["X...X...X...X...", E, "....o.......o...", "..o...o...o...o.", "..............x.", E, ".g..g..g.g..g..g", "...x......x..x.."],
    },
    FactoryBeat {
        name: "Tom Ritual",
        tempo: 112.0,
        groove: (GrooveKind::Pushed, 0.3),
        a: ["X.......X.......", E, "............X...", "x...x...x...x...", E, "..xx..x...xx.x.x", "x..x..x.x..x..x.", E],
        b: ["X.......X.....x.", E, "............X...", "x...x...x...x...", E, "..xx..x.x.xx.xxr", "x..x..x.x..x..x.", "X..............."],
    },
    FactoryBeat {
        name: "Stutter Step",
        tempo: 128.0,
        groove: (GrooveKind::Straight, 0.0),
        a: ["X..x..x...x.X...", "....X.......X...", E, "r.x.r.x.r.x.r.x.", E, E, ".?.?.?.?.?.?.?.?", E],
        b: ["X..x..x...x.X.t.", "....X.......X...", "..............X.", "r.x.r.x.r.x.R.t.", E, E, ".?.?.?.?.?.?.?.?", E],
    },
];

pub fn apply_factory(project: &mut Project, beat: &FactoryBeat) {
    project.name = beat.name.to_string();
    project.tempo = beat.tempo;
    project.beat.groove = Groove { kind: beat.groove.0, amount: beat.groove.1 };
    project.beat.chain = Chain::AAAB;
    // The factory beats are all written in 4/4.
    project.beat.sig = TimeSig::default();
    for i in 0..NUM_SLOTS {
        let lane = &mut project.beat.lanes[i];
        lane.steps[0] = parse_row(beat.a[i]);
        lane.steps[1] = parse_row(if beat.b[i].is_empty() { beat.a[i] } else { beat.b[i] });
        lane.nudge = 0.0;
        lane.groove_individual = false;
    }
}

// --- Pattern variations ---------------------------------------------------------------------

/// Evenly distributes `hits` over a bar of `len` steps (Bjorklund-style), rotated by `rot`.
pub fn euclid(hits: usize, rot: usize, vel: u8, len: usize) -> StepRow {
    let mut row = [Step::default(); MAX_STEPS];
    let len = len.clamp(1, MAX_STEPS);
    if hits == 0 {
        return row;
    }
    let hits = hits.min(len);
    for i in 0..len {
        if (i * hits) % len < hits {
            row[(i + rot) % len] = Step::on(vel);
        }
    }
    row
}

fn count(row: &[Step]) -> usize {
    row.iter().filter(|s| s.is_on()).count()
}

/// A handful of musically related variations of a lane pattern, for the bar described by `sig`.
/// Steps beyond the bar are passed through untouched.
pub fn variations(row: &StepRow, sig: TimeSig, rng: &mut fastrand::Rng) -> Vec<StepRow> {
    let len = sig.steps();
    let group = sig.group();
    let n = count(&row[..len]);
    let mut out: Vec<StepRow> = Vec::new();
    let avg_vel =
        if n > 0 { (row[..len].iter().map(|s| s.vel as u32).sum::<u32>() / n as u32) as u8 } else { 100 };

    // Shifted by an eighth.
    let mut v = *row;
    v[..len].rotate_right(2 % len);
    out.push(v);
    // Thinned out.
    let mut v = *row;
    for (i, s) in v[..len].iter_mut().enumerate() {
        if s.is_on() && i % group != 0 && rng.f32() < 0.45 {
            *s = Step::default();
        }
    }
    out.push(v);
    // Busier: ghost notes in the gaps.
    let mut v = *row;
    for s in v[..len].iter_mut() {
        if !s.is_on() && rng.f32() < 0.28 {
            *s = Step::on((avg_vel as f32 * 0.5) as u8 + 8);
        }
    }
    out.push(v);
    // Euclidean with the same number of hits.
    let mut v = *row;
    v[..len].copy_from_slice(&euclid(n.max(1), rng.usize(0..4), avg_vel, len)[..len]);
    out.push(v);
    // Mirrored.
    let mut v = *row;
    v[..len].reverse();
    out.push(v);
    // First half repeated with a roll at the end.
    let mut v = *row;
    let half = len / 2;
    for i in 0..half {
        v[i + half] = v[i];
    }
    if n > 0 {
        v[len - 1] = Step { vel: avg_vel, roll: 2, chance: 100 };
    }
    out.push(v);
    // Random hits with the same density.
    let mut v = *row;
    v[..len].fill(Step::default());
    for _ in 0..n.max(1) {
        let i = rng.usize(0..len);
        v[i] = Step::on(avg_vel.saturating_sub(rng.u8(0..30)).max(30));
    }
    out.push(v);
    // Chance-based: every hit becomes a coin flip, plus extra maybe-hits.
    let mut v = *row;
    for (i, s) in v[..len].iter_mut().enumerate() {
        if s.is_on() && i % group != 0 {
            s.chance = 60;
        } else if !s.is_on() && rng.f32() < 0.2 {
            *s = Step { vel: avg_vel.saturating_sub(20).max(30), roll: 1, chance: 35 };
        }
    }
    out.push(v);
    out
}

/// All non-empty factory patterns for a slot (both A and B variants), deduplicated.
pub fn factory_rows(slot: usize) -> Vec<(StepRow, &'static str)> {
    let mut out: Vec<(StepRow, &'static str)> = Vec::new();
    for b in FACTORY {
        for src in [b.a[slot], b.b[slot]] {
            if src.is_empty() {
                continue;
            }
            let row = parse_row(src);
            if count(&row) > 0 && !out.iter().any(|o| o.0 == row) {
                out.push((row, b.name));
            }
        }
    }
    out
}

// --- Kits -----------------------------------------------------------------------------------

/// Picks a random sample of a category from `candidates` (indices into the library).
pub fn random_of_category(
    lib: &Library,
    candidates: &[u32],
    cat: Category,
    rng: &mut fastrand::Rng,
) -> Option<usize> {
    let pool: Vec<u32> = candidates.iter().copied().filter(|&i| lib.samples[i as usize].category == cat).collect();
    if pool.is_empty() {
        if candidates.is_empty() {
            return None;
        }
        return Some(candidates[rng.usize(0..candidates.len())] as usize);
    }
    Some(pool[rng.usize(0..pool.len())] as usize)
}

pub fn sample_ref(lib: &Library, i: usize) -> SampleRef {
    let s = &lib.samples[i];
    SampleRef { path: s.path.clone(), name: s.name.clone(), category: s.category }
}

// --- User presets ---------------------------------------------------------------------------

pub fn presets_dir() -> PathBuf {
    let d = library::data_dir().join("presets");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn list_user_presets() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(presets_dir())
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.path().extension().map(|x| x == "json").unwrap_or(false))
                .filter_map(|e| e.path().file_stem().map(|s| s.to_string_lossy().to_string()))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|s| s.to_lowercase());
    v
}

fn safe_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
    let s = s.trim().to_string();
    if s.is_empty() {
        "Untitled".into()
    } else {
        s
    }
}

pub fn save_user_preset(project: &Project) -> Result<String, String> {
    let name = safe_name(&project.name);
    let json = serde_json::to_string_pretty(project).map_err(|e| e.to_string())?;
    std::fs::write(presets_dir().join(format!("{name}.json")), json).map_err(|e| e.to_string())?;
    Ok(name)
}

pub fn load_user_preset(name: &str) -> Option<Project> {
    let s = std::fs::read_to_string(presets_dir().join(format!("{name}.json"))).ok()?;
    serde_json::from_str(&s).ok()
}

pub fn delete_user_preset(name: &str) {
    let _ = std::fs::remove_file(presets_dir().join(format!("{name}.json")));
}

const ADJECTIVES: &[&str] = &[
    "Blue", "Hidden", "Seventh", "Distant", "Velvet", "Hollow", "Amber", "Silent", "Electric", "Faint", "Wandering",
    "Borrowed", "Slow", "Gilded", "Paper", "Midnight", "Northern", "Restless", "Soft", "Broken", "Lucky", "Rusty",
];
const NOUNS: &[&str] = &[
    "Sister", "Nebula", "Orbit", "Cluster", "Signal", "Harbor", "Lantern", "Meridian", "Comet", "Garden", "Engine",
    "Mirror", "Tide", "Atlas", "Pulse", "Ember", "Parade", "Machine", "Echo", "Window", "Season", "Circuit",
];

pub fn random_name(rng: &mut fastrand::Rng) -> String {
    format!("{} {}", ADJECTIVES[rng.usize(0..ADJECTIVES.len())], NOUNS[rng.usize(0..NOUNS.len())])
}

// --- Export ---------------------------------------------------------------------------------

/// Writes the current beat (following the pattern chain) as a standard MIDI file.
pub fn beat_to_midi(project: &Project) -> Vec<u8> {
    const PPQ: u32 = 480;
    let step_ticks = PPQ / 4;
    let bars = project.beat.chain_bars() as i64;
    let len = project.beat.steps();
    let sig = project.beat.sig;
    let mut events: Vec<(u32, bool, u8, u8)> = Vec::new();
    for (li, lane) in project.beat.lanes.iter().enumerate() {
        let groove = if lane.groove_individual { lane.groove } else { project.beat.groove };
        for bar in 0..bars {
            let pat = project.beat.pattern_for_bar(bar);
            for (si, st) in lane.steps[pat][..len].iter().enumerate() {
                if !st.is_on() {
                    continue;
                }
                let (off, gv) = crate::engine::seq::groove_offset(groove, si);
                let mut vel = st.vel as f32 * gv;
                if lane.accent {
                    vel *= project.beat.accent_at(si as f32);
                }
                let rolls = st.roll.max(1) as u32;
                for j in 0..rolls {
                    let t = (bar as f32 * len as f32 + si as f32 + lane.nudge + off + j as f32 / rolls as f32)
                        .max(0.0);
                    let tick = (t * step_ticks as f32) as u32;
                    let note = MIDI_BASE_NOTE + li as u8;
                    events.push((tick, true, note, (vel as u8).clamp(1, 127)));
                    events.push((tick + step_ticks / rolls / 2 + 1, false, note, 0));
                }
            }
        }
    }
    events.sort_by_key(|e| (e.0, e.1));
    let mut track: Vec<u8> = Vec::new();
    let var_len = |mut v: u32, out: &mut Vec<u8>| {
        let mut bytes = vec![(v & 0x7F) as u8];
        v >>= 7;
        while v > 0 {
            bytes.push((v & 0x7F) as u8 | 0x80);
            v >>= 7;
        }
        bytes.reverse();
        out.extend(bytes);
    };
    // Tempo meta event.
    let us = (60_000_000.0 / project.tempo.max(1.0)) as u32;
    track.extend([0x00, 0xFF, 0x51, 0x03, (us >> 16) as u8, (us >> 8) as u8, us as u8]);
    // Time signature meta event: numerator, log2 of the denominator, clocks per click, 32nds per quarter.
    track.extend([0x00, 0xFF, 0x58, 0x04, sig.num, sig.den.trailing_zeros() as u8, 24, 8]);
    let mut last = 0u32;
    for (tick, on, note, vel) in events {
        var_len(tick - last, &mut track);
        last = tick;
        track.extend([if on { 0x99 } else { 0x89 }, note, vel]);
    }
    let end = bars as u32 * len as u32 * step_ticks;
    var_len(end.saturating_sub(last), &mut track);
    track.extend([0xFF, 0x2F, 0x00]);
    let mut out = Vec::new();
    out.extend(b"MThd");
    out.extend(6u32.to_be_bytes());
    out.extend(0u16.to_be_bytes());
    out.extend(1u16.to_be_bytes());
    out.extend((PPQ as u16).to_be_bytes());
    out.extend(b"MTrk");
    out.extend((track.len() as u32).to_be_bytes());
    out.extend(track);
    out
}
