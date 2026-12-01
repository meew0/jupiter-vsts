//! Sample categorisation: file/folder names first, acoustic nearest-neighbours for the rest.

use crate::model::Category;

/// (category, keywords). Keywords of four or more characters also match as substrings of a
/// token; shorter ones have to match a whole token (ignoring trailing digits).
const KEYWORDS: &[(Category, &[&str])] = &[
    (Category::OpenHat, &["openhat", "open hat", "open hats", "hatopen", "ohh", "hho", "oh", "ophat", "openhh", "open hi"]),
    (Category::ClosedHat, &["closedhat", "closed hat", "closed hats", "hatclosed", "chh", "hhc", "clhat", "closedhh", "pedal"]),
    (Category::Kick, &["kick", "kicks", "kik", "bd", "bassdrum", "bass drum", "bass drums", "kck", "kd", "bdrum"]),
    (Category::Snare, &["snare", "snares", "snr", "sd", "rimshot", "rim", "rims", "sidestick", "sn", "snar"]),
    (Category::Clap, &["clap", "claps", "clp", "cp", "handclap", "snap", "snaps", "fingersnap"]),
    (Category::Cymbal, &["cymbal", "cymbals", "crash", "ride", "china", "splash", "cym", "crashes", "rides"]),
    (Category::Tom, &["tom", "toms", "floortom", "lt", "mt", "ht", "htom", "ltom", "mtom"]),
    (
        Category::Perc,
        &[
            "perc", "percussion", "conga", "bongo", "shaker", "tamb", "tambourine", "cowbell", "clave", "claves",
            "woodblock", "wood", "block", "triangle", "cabasa", "guiro", "timbale", "agogo", "maraca", "bell",
            "tabla", "djembe", "stick", "sticks", "cb", "click", "tick", "knock", "tube", "tink", "pop",
        ],
    ),
    (
        Category::Fx,
        &[
            "fx", "sfx", "riser", "sweep", "noise", "glitch", "impact", "zap", "laser", "blip", "stab", "vox",
            "vocal", "chord", "bass", "synth", "drone", "atmos", "texture", "reverse", "foley", "loop",
            "effect", "effects", "scratch",
        ],
    ),
    // Generic hats last: only reached when no open/closed qualifier matched.
    (Category::ClosedHat, &["hat", "hats", "hihat", "hi-hat", "hh", "hihats", "hi hat", "hi hats", "hi-hats"]),
];

fn tokenize(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .collect()
}

fn strip_digits(t: &str) -> &str {
    t.trim_matches(|c: char| c.is_ascii_digit())
}

/// Index of the catch-all hat rule in `KEYWORDS`.
const GENERIC_HAT_RULE: usize = 9;

/// Returns the category and the index of the rule that matched.
fn match_text(text: &str) -> Option<(Category, usize)> {
    let lower = text.to_lowercase().replace(['_', '-', '.'], " ");
    let tokens = tokenize(text);
    // The earliest keyword hit in the text wins; ties go to the earlier (more specific) rule.
    let mut best: Option<(usize, usize, Category)> = None;
    for (rule, (cat, words)) in KEYWORDS.iter().enumerate() {
        for w in words.iter() {
            let pos = if w.contains(' ') || w.contains('-') {
                lower.find(&w.replace('-', " "))
            } else if w.len() >= 4 {
                lower.find(w)
            } else {
                let mut off = 0usize;
                let mut found = None;
                for t in &tokens {
                    if strip_digits(t) == *w {
                        found = lower[off..].find(t.as_str()).map(|p| p + off);
                        break;
                    }
                    off = lower[off..].find(t.as_str()).map(|p| p + off + t.len()).unwrap_or(off);
                }
                found
            };
            if let Some(p) = pos {
                let key = (p, rule);
                if best.map(|b| key < (b.0, b.1)).unwrap_or(true) {
                    best = Some((p, rule, *cat));
                }
            }
        }
    }
    best.map(|b| (b.2, b.1))
}

/// Whether a piece of a path says "open" or "closed" about a hat.
fn open_or_closed(text: &str) -> Option<bool> {
    let toks = tokenize(text);
    if toks.iter().any(|t| matches!(strip_digits(t), "open" | "op" | "opn" | "opened")) {
        Some(true)
    } else if toks.iter().any(|t| matches!(strip_digits(t), "closed" | "close" | "cl" | "clsd" | "shut")) {
        Some(false)
    } else {
        None
    }
}

/// Tries to categorise from the file name, then from the enclosing folders (nearest first).
/// `rel_path` should be relative to the library root so unrelated parent folders don't count.
pub fn classify_by_name(rel_path: &str) -> Option<Category> {
    let norm = rel_path.replace('\\', "/");
    let mut parts: Vec<&str> = norm.split('/').filter(|p| !p.is_empty()).collect();
    let file = parts.pop()?;
    let stem = file.rsplit_once('.').map(|(s, _)| s).unwrap_or(file);
    let mut found = match_text(stem);
    for dir in parts.iter().rev() {
        if found.is_some() {
            break;
        }
        found = match_text(dir);
    }
    let (mut cat, rule) = found?;
    // Only a hat that was not already called open or closed is decided by its surroundings:
    // the file name first, then the nearest folder that says either way.
    if rule == GENERIC_HAT_RULE {
        let verdict = open_or_closed(stem).or_else(|| parts.iter().rev().find_map(|d| open_or_closed(d)));
        if verdict == Some(true) {
            cat = Category::OpenHat;
        }
    }
    Some(cat)
}

/// Rough acoustic fallback when nothing is labelled at all.
pub fn classify_by_sound(length: f32, main_freq: f32, brightness: f32, noisiness: f32, drumminess: f32) -> Category {
    if drumminess < 0.35 || length > 4.0 {
        return Category::Fx;
    }
    if main_freq < 110.0 && brightness < 1500.0 {
        return Category::Kick;
    }
    if brightness > 6000.0 {
        return if length < 0.25 {
            Category::ClosedHat
        } else if length < 1.2 {
            Category::OpenHat
        } else {
            Category::Cymbal
        };
    }
    if noisiness > 0.25 && brightness > 2000.0 {
        return if length < 0.2 { Category::Clap } else { Category::Snare };
    }
    if main_freq < 300.0 && noisiness < 0.1 {
        return Category::Tom;
    }
    Category::Perc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let c = |s| classify_by_name(s);
        assert_eq!(c("kicks/909 Kick 01.wav"), Some(Category::Kick));
        assert_eq!(c("drums/BD_12.wav"), Some(Category::Kick));
        assert_eq!(c("hi hats/open hats/dt01_open hat_toned.wav"), Some(Category::OpenHat));
        assert_eq!(c("hi hats/closed/dt01_hat_tight.wav"), Some(Category::ClosedHat));
        assert_eq!(c("snare drums/606/wattd_606_sd2_53.wav"), Some(Category::Snare));
        assert_eq!(c("x/wa_paperskins_sd_flu_177.wav"), Some(Category::Snare));
        assert_eq!(c("electronic percussion/wadt_electroperc_909htom.wav"), Some(Category::Perc));
        assert_eq!(c("stuff/Crash Long.wav"), Some(Category::Cymbal));
        assert_eq!(c("stuff/custom_thing.wav"), None);
        assert_eq!(c("toms/low tom 3.wav"), Some(Category::Tom));
        assert_eq!(c("claps/wa_clap_22.wav"), Some(Category::Clap));
        assert_eq!(c("bass drums/processed machines/dt02_kick-prcm_belter.wav"), Some(Category::Kick));
        // "open" in an unrelated folder name must not turn closed hats into open ones.
        assert_eq!(c("OpenSourceDrums/Closed Hats/hat_01.wav"), Some(Category::ClosedHat));
        assert_eq!(c("hats/open & closed/CHH_01.wav"), Some(Category::ClosedHat));
        assert_eq!(c("kit/hats/hat open 3.wav"), Some(Category::OpenHat));
        assert_eq!(c("kit/open hats/hh_02.wav"), Some(Category::OpenHat));
    }
}
