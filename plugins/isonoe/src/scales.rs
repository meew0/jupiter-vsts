//! Scales, and the pitch map: the rule that says where a sound at some pitch should land.
//!
//! Pitches are fractional MIDI notes on the plugin's own grid (69 is A4 at the reference
//! tuning); the engines convert to and from Hz.

pub const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

pub struct Scale {
    pub name: &'static str,
    /// Bit `i` is set when the interval of `i` semitones above the root belongs to the scale.
    pub mask: u16,
}

const fn mask(steps: &[u8]) -> u16 {
    let mut m = 0u16;
    let mut i = 0;
    while i < steps.len() {
        m |= 1 << steps[i];
        i += 1;
    }
    m
}

macro_rules! scale {
    ($name:literal, $($s:literal),*) => {
        Scale { name: $name, mask: mask(&[$($s),*]) }
    };
}

/// The built-in scales. Their order is part of the saved state: add new ones at the end.
pub const SCALES: &[Scale] = &[
    scale!("Major", 0, 2, 4, 5, 7, 9, 11),
    scale!("Minor", 0, 2, 3, 5, 7, 8, 10),
    scale!("Major pentatonic", 0, 2, 4, 7, 9),
    scale!("Minor pentatonic", 0, 3, 5, 7, 10),
    scale!("Blues", 0, 3, 5, 6, 7, 10),
    scale!("Dorian", 0, 2, 3, 5, 7, 9, 10),
    scale!("Phrygian", 0, 1, 3, 5, 7, 8, 10),
    scale!("Lydian", 0, 2, 4, 6, 7, 9, 11),
    scale!("Mixolydian", 0, 2, 4, 5, 7, 9, 10),
    scale!("Locrian", 0, 1, 3, 5, 6, 8, 10),
    scale!("Harmonic minor", 0, 2, 3, 5, 7, 8, 11),
    scale!("Melodic minor", 0, 2, 3, 5, 7, 9, 11),
    scale!("Phrygian dominant", 0, 1, 4, 5, 7, 8, 10),
    scale!("Double harmonic", 0, 1, 4, 5, 7, 8, 11),
    scale!("Hungarian minor", 0, 2, 3, 6, 7, 8, 11),
    scale!("Lydian dominant", 0, 2, 4, 6, 7, 9, 10),
    scale!("Whole tone", 0, 2, 4, 6, 8, 10),
    scale!("Diminished", 0, 2, 3, 5, 6, 8, 9, 11),
    scale!("Hirajoshi", 0, 2, 3, 7, 8),
    scale!("In-sen", 0, 1, 5, 7, 10),
    scale!("Iwato", 0, 1, 5, 6, 10),
    scale!("Pelog", 0, 1, 3, 7, 8),
    scale!("Major triad", 0, 4, 7),
    scale!("Minor triad", 0, 3, 7),
    scale!("Major 7th", 0, 4, 7, 11),
    scale!("Minor 7th", 0, 3, 7, 10),
    scale!("Dominant 7th", 0, 4, 7, 10),
    scale!("Sus 4", 0, 5, 7),
    scale!("Fifths", 0, 7),
    scale!("Octaves", 0),
    scale!("Chromatic", 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11),
];

/// Index one past the last built-in scale: the notes are then taken from the twelve switches.
pub const CUSTOM_SCALE: usize = SCALES.len();

pub fn scale_name(i: usize) -> &'static str {
    SCALES.get(i).map(|s| s.name).unwrap_or("Custom")
}

/// A scale's mask moved to a root, as absolute pitch classes (bit 0 is C).
pub fn rotate(mask: u16, root: usize) -> u16 {
    let root = root % 12;
    ((mask << root) | (mask >> (12 - root))) & 0xfff
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Rounding {
    #[default]
    Nearest,
    Up,
    Down,
    /// Nearest, but a sound that is already being moved to a note stays with it until another
    /// note is clearly closer.
    Smart,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum NoteMode {
    /// Move sounds at this pitch to where the map says.
    #[default]
    Snap,
    /// Leave sounds at this pitch as they are.
    Hold,
    /// Remove sounds at this pitch.
    Mute,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    To(f32),
    Hold,
    Mute,
}

/// A set of MIDI notes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct NoteSet(pub [u64; 2]);

impl NoteSet {
    pub fn set(&mut self, n: u8, on: bool) {
        let (w, b) = ((n as usize & 127) >> 6, n & 63);
        if on {
            self.0[w] |= 1 << b;
        } else {
            self.0[w] &= !(1 << b);
        }
    }
    pub fn has(&self, n: i32) -> bool {
        (0..128).contains(&n) && self.0[(n as usize) >> 6] & (1 << (n & 63)) != 0
    }
    pub fn is_empty(&self) -> bool {
        self.0 == [0, 0]
    }
    /// The pitch classes present, bit 0 being C.
    pub fn classes(&self) -> u16 {
        let mut m = 0;
        for n in 0..128 {
            if self.has(n) {
                m |= 1 << (n % 12);
            }
        }
        m
    }
}

/// The make-up of the tone that stands on each landing note when harmonics are in use.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Timbre {
    /// How many harmonics, the note itself included. One means none are added.
    pub count: u8,
    /// How fast the harmonics fall away: each is weaker than the first by its number to this
    /// power. Negative values make them grow.
    pub slope: f32,
    /// The level of the even-numbered harmonics against the odd ones (0..1).
    pub even: f32,
    /// 1 puts harmonics at whole multiples; more pulls them apart, less pushes them together.
    pub stretch: f32,
    /// How strongly the harmonics are given these levels whatever the sound has there (0..1).
    /// At 0 a harmonic only gets what the sound has near it, scaled by its weight.
    pub force: f32,
}

impl Timbre {
    /// How far above its note harmonic `h` lies, in semitones.
    pub fn pitch(&self, h: usize) -> f32 {
        12.0 * self.stretch * (h as f32).log2()
    }

    pub fn weight(&self, h: usize) -> f32 {
        let w = (h as f32).powf(-self.slope).min(4.0);
        if h % 2 == 0 {
            w * self.even
        } else {
            w
        }
    }
}

/// The most landing partials `landings` will list.
pub const MAX_LANDINGS: usize = 1024;

/// Every harmonic of every note in `set` up to `top`, as pitch and weight, lowest first. Does
/// not allocate when `out` has room for `MAX_LANDINGS`.
pub fn landings(set: &NoteSet, timbre: &Timbre, top: f32, out: &mut Vec<(f32, f32)>) {
    out.clear();
    for note in 0..128 {
        if !set.has(note) {
            continue;
        }
        for h in 1..=timbre.count.max(1) as usize {
            let pitch = note as f32 + timbre.pitch(h);
            let weight = timbre.weight(h);
            if pitch <= top && weight > 1e-3 && out.len() < MAX_LANDINGS {
                out.push((pitch, weight));
            }
        }
    }
    out.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PitchMap {
    /// Pitch classes sounds may land on (bit 0 is C).
    pub allowed: u16,
    /// An explicit move for sounds at each pitch class, in semitones; 0 for none.
    pub route: [i8; 12],
    pub mode: [NoteMode; 12],
    pub rounding: Rounding,
    /// When set, only these exact notes are landing spots, instead of pitch classes in every
    /// octave.
    pub exact: Option<NoteSet>,
    /// With exact notes: the harmonics that are landing spots along with each note.
    pub timbre: Option<Timbre>,
}

impl Default for PitchMap {
    fn default() -> Self {
        Self { allowed: 0xfff, route: [0; 12], mode: [NoteMode::Snap; 12], rounding: Rounding::Nearest, exact: None, timbre: None }
    }
}

impl PitchMap {
    pub fn class_allowed(&self, class: i32) -> bool {
        self.allowed & (1 << class.rem_euclid(12)) != 0
    }

    fn open(&self, n: i32) -> bool {
        match &self.exact {
            Some(set) => set.has(n),
            None => self.class_allowed(n),
        }
    }

    /// Where a sound at pitch `p` goes. `prev` is where the same sound was sent a moment ago, if
    /// it is being followed.
    pub fn resolve(&self, p: f32, prev: Option<f32>) -> Target {
        let s = p.round() as i32;
        let class = s.rem_euclid(12) as usize;
        match self.mode[class] {
            NoteMode::Hold => return Target::Hold,
            NoteMode::Mute => return Target::Mute,
            NoteMode::Snap => {}
        }
        if self.route[class] != 0 {
            return Target::To((s + self.route[class] as i32) as f32);
        }
        if self.open(s) {
            return Target::To(s as f32);
        }
        // The nearest open notes on either side.
        let reach = if self.exact.is_some() { 127 } else { 11 };
        let up = (1..=reach).map(|k| s + k).find(|&n| self.open(n));
        let down = (1..=reach).map(|k| s - k).find(|&n| self.open(n));
        let (up, down) = match (up, down) {
            (None, None) => return Target::Hold,
            (Some(u), None) => return Target::To(u as f32),
            (None, Some(d)) => return Target::To(d as f32),
            (Some(u), Some(d)) => (u as f32, d as f32),
        };
        let nearest = if up - p < p - down { up } else { down };
        Target::To(match self.rounding {
            Rounding::Nearest => nearest,
            Rounding::Up => up,
            Rounding::Down => down,
            Rounding::Smart => match prev {
                Some(t) if (t == up || t == down) && (p - t).abs() < (p - nearest).abs() + 0.7 => t,
                _ => nearest,
            },
        })
    }

    /// The exact notes and their timbre, when harmonics are landing spots too.
    pub fn harmonic(&self) -> Option<(NoteSet, Timbre)> {
        match (self.exact, self.timbre) {
            (Some(set), Some(timbre)) if timbre.count > 1 => Some((set, timbre)),
            _ => None,
        }
    }

    /// Like `resolve`, among landing partials listed by `landings`. Also gives the weight of the
    /// partial landed on.
    pub fn resolve_among(&self, table: &[(f32, f32)], p: f32, prev: Option<f32>) -> (Target, f32) {
        let (target, at) = self.resolve_index(table, p, prev);
        (target, at.map(|i| table[i].1).unwrap_or(1.0))
    }

    /// Like `resolve_among`, giving the place in the table of the partial landed on.
    pub fn resolve_index(&self, table: &[(f32, f32)], p: f32, prev: Option<f32>) -> (Target, Option<usize>) {
        let s = p.round() as i32;
        let class = s.rem_euclid(12) as usize;
        match self.mode[class] {
            NoteMode::Hold => return (Target::Hold, None),
            NoteMode::Mute => return (Target::Mute, None),
            NoteMode::Snap => {}
        }
        if self.route[class] != 0 {
            return (Target::To((s + self.route[class] as i32) as f32), None);
        }
        let at = table.partition_point(|e| e.0 < p);
        let land = |i: usize| (Target::To(table[i].0), Some(i));
        if table.is_empty() {
            return (Target::Hold, None);
        }
        if at == 0 {
            return land(0);
        }
        if at == table.len() {
            // Past the last harmonic there is nothing: the tone ends there.
            let last = table[at - 1].0;
            let reach = if at >= 2 { 0.5 * (last - table[at - 2].0).min(2.0) } else { 1.0 };
            return if p - last > reach.max(0.3) { (Target::Mute, None) } else { land(at - 1) };
        }
        let (down, up) = (table[at - 1].0, table[at].0);
        let nearest = if up - p < p - down { at } else { at - 1 };
        let sticky = |t: f32| (p - t).abs() < (p - table[nearest].0).abs() + 0.5 * (up - down).min(1.4);
        land(match self.rounding {
            Rounding::Nearest => nearest,
            Rounding::Up => at,
            Rounding::Down => at - 1,
            Rounding::Smart => match prev {
                Some(t) if t == up && sticky(t) => at,
                Some(t) if t == down && sticky(t) => at - 1,
                _ => nearest,
            },
        })
    }

    /// Whether anything is sent to this note: the notes a resonator should ring on.
    pub fn lands_on(&self, n: i32) -> bool {
        let class = n.rem_euclid(12) as usize;
        if let Some(set) = &self.exact {
            return set.has(n);
        }
        if self.class_allowed(n) && self.mode[class] != NoteMode::Mute && self.route[class] == 0 {
            return true;
        }
        (0..12).any(|s| self.route[s] != 0 && self.mode[s] == NoteMode::Snap && (s as i32 + self.route[s] as i32).rem_euclid(12) as usize == class)
    }
}

pub fn hz_to_pitch(hz: f32) -> f32 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

pub fn pitch_to_hz(p: f32) -> f32 {
    440.0 * ((p - 69.0) / 12.0).exp2()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation() {
        // G major has an F sharp and no F.
        let g = rotate(SCALES[0].mask, 7);
        assert!(g & (1 << 6) != 0 && g & (1 << 5) == 0);
    }

    #[test]
    fn snapping() {
        let mut m = PitchMap { allowed: rotate(SCALES[0].mask, 0), ..Default::default() };
        assert_eq!(m.resolve(61.2, None), Target::To(62.0));
        assert_eq!(m.resolve(60.8, None), Target::To(60.0));
        m.rounding = Rounding::Up;
        assert_eq!(m.resolve(60.8, None), Target::To(62.0));
        m.rounding = Rounding::Smart;
        assert_eq!(m.resolve(61.2, Some(60.0)), Target::To(60.0));
        m.route[4] = -1;
        assert_eq!(m.resolve(64.1, None), Target::To(63.0));
        assert!(m.lands_on(63) && !m.lands_on(64));
        m.mode[0] = NoteMode::Mute;
        assert_eq!(m.resolve(72.0, None), Target::Mute);
    }

    #[test]
    fn exact_notes() {
        let mut set = NoteSet::default();
        set.set(60, true);
        set.set(67, true);
        let m = PitchMap { exact: Some(set), ..Default::default() };
        assert_eq!(m.resolve(80.0, None), Target::To(67.0));
        assert_eq!(m.resolve(62.0, None), Target::To(60.0));
        assert!(m.lands_on(67) && !m.lands_on(79));
    }

    #[test]
    fn harmonics() {
        let mut set = NoteSet::default();
        set.set(48, true);
        let timbre = Timbre { count: 4, slope: 1.0, even: 0.5, stretch: 1.0, force: 0.0 };
        let m = PitchMap { exact: Some(set), timbre: Some(timbre), ..Default::default() };
        let mut table = Vec::with_capacity(MAX_LANDINGS);
        landings(&set, &timbre, 130.0, &mut table);
        assert_eq!(table.len(), 4);
        // Just under the third harmonic (an octave and a fifth up) lands on it, at a third.
        let (target, weight) = m.resolve_among(&table, 66.5, None);
        assert!(matches!(target, Target::To(p) if (p - 67.02).abs() < 0.01));
        assert!((weight - 1.0 / 3.0).abs() < 1e-3);
        // The second harmonic is even, so it is halved again.
        assert!((m.resolve_among(&table, 60.2, None).1 - 0.25).abs() < 1e-3);
        // Far above the last harmonic there is nothing.
        assert_eq!(m.resolve_among(&table, 90.0, None).0, Target::Mute);
    }
}
