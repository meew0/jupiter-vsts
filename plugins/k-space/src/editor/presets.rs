//! Presets: the factory ones, which are built in, and the user's own, which are files.
//!
//! Both are the same kind of text: one `id = value` line for every parameter that is not at its
//! default, and `#` starts a comment. Switches and choices are written by name (`seq = FLAIR`,
//! `sync = On`), everything else as its plain value in the parameter's own unit. A preset first
//! puts everything back to its default, so a file that says nothing is the initial state, and a
//! parameter added later doesn't disturb the presets written before it.
//!
//! The factory presets live in `assets/presets/`. To change one, load it, adjust it, save it
//! under some name, and copy the saved file over the one in `assets/presets/`; to add one, add
//! its line to `FACTORY` as well.

use crate::params::*;
use nih_plug::prelude::*;
use std::path::{Path, PathBuf};

pub const EXT: &str = "preset";

/// (name, text)
pub const FACTORY: &[(&str, &str)] = &[
    ("Init", ""),
    ("Diffusion Kick Line", include_str!("../../assets/presets/diffusion-kick-line.preset")),
    ("EPI Sixteenths", include_str!("../../assets/presets/epi-sixteenths.preset")),
    ("Spin Echo Organ", include_str!("../../assets/presets/spin-echo-organ.preset")),
    ("FLAIR Ritual", include_str!("../../assets/presets/flair-ritual.preset")),
    ("Spiral Lasers", include_str!("../../assets/presets/spiral-lasers.preset")),
    ("Propeller Phaser", include_str!("../../assets/presets/propeller-phaser.preset")),
    ("7T Head Scream", include_str!("../../assets/presets/7t-head-scream.preset")),
    ("Open Magnet Knock", include_str!("../../assets/presets/open-magnet-knock.preset")),
    ("Control Room", include_str!("../../assets/presets/control-room.preset")),
    ("Cold Head: Magnet Room", include_str!("../../assets/presets/cold-head-magnet-room.preset")),
    ("Cold Head: Hi-Hat Clock", include_str!("../../assets/presets/cold-head-hi-hat-clock.preset")),
    ("Inversion Clicks (One Shot)", include_str!("../../assets/presets/inversion-clicks-one-shot.preset")),
    ("Readout Only Bass", include_str!("../../assets/presets/readout-only-bass.preset")),
    ("Scrub The Scan", include_str!("../../assets/presets/scrub-the-scan.preset")),
];

/// The parameters named in `text` with the normalized values it gives them, and the lines that
/// could not be read.
pub fn parse(params: &KSpaceParams, text: &str) -> (Vec<(ParamPtr, f32)>, Vec<String>) {
    let map = params.param_map();
    let (mut values, mut bad) = (Vec::new(), Vec::new());
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let found = line.split_once('=').and_then(|(id, value)| {
            let (id, value) = (id.trim(), value.trim());
            let ptr = map.iter().find(|(known, _, _)| known == id)?.1;
            // SAFETY: the pointers come from `params`, which outlives this call.
            let normalized = unsafe {
                if ptr.step_count().is_some() {
                    ptr.string_to_normalized_value(value)
                } else {
                    value.parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| ptr.preview_normalized(v))
                }
            }?;
            Some((ptr, normalized.clamp(0.0, 1.0)))
        });
        match found {
            Some(v) => values.push(v),
            None => bad.push(line.to_owned()),
        }
    }
    (values, bad)
}

/// Loads a preset. Returns how many of its lines could not be read.
pub fn apply(params: &KSpaceParams, setter: &ParamSetter, text: &str) -> usize {
    let (values, bad) = parse(params, text);
    let set = |ptr: ParamPtr, normalized: f32| {
        // SAFETY: the pointers come from `params`, which outlives this call.
        unsafe {
            setter.raw_context.raw_begin_set_parameter(ptr);
            setter.raw_context.raw_set_parameter_normalized(ptr, normalized);
            setter.raw_context.raw_end_set_parameter(ptr);
        }
    };
    // Everything back to its default first.
    for (_, ptr, _) in params.param_map() {
        set(ptr, unsafe { ptr.default_normalized_value() });
    }
    for (ptr, normalized) in values {
        set(ptr, normalized);
    }
    bad.len()
}

/// The current settings as preset text.
pub fn to_text(params: &KSpaceParams, name: &str) -> String {
    let mut out = format!("# K-SPACE preset: {name}\n");
    for (id, ptr, _) in params.param_map() {
        // SAFETY: the pointers come from `params`, which outlives this call.
        unsafe {
            let now = ptr.unmodulated_normalized_value();
            if (now - ptr.default_normalized_value()).abs() < 1e-6 {
                continue;
            }
            let shown = ptr.normalized_value_to_string(now, true);
            if ptr.step_count().is_some() {
                out += &format!("{id} = {}\n", ptr.normalized_value_to_string(now, false).trim());
            } else {
                // Enough digits to come back as the same value, and what the panel shows.
                out += &format!("{id} = {}   # {}\n", ptr.unmodulated_plain_value(), shown.trim());
            }
        }
    }
    out
}

/// Where the user's presets are kept.
pub fn user_dir() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(target_os = "windows") {
        var("APPDATA")?
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support")
    } else {
        var("XDG_DATA_HOME").or_else(|| Some(var("HOME")?.join(".local/share")))?
    };
    Some(base.join("K-SPACE").join("presets"))
}

/// The user's presets, by name.
pub fn user_presets() -> Vec<(String, PathBuf)> {
    user_dir().map(|dir| presets_in(&dir)).unwrap_or_default()
}

fn presets_in(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut list: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == EXT))
        .filter_map(|path| Some((path.file_stem()?.to_str()?.to_owned(), path)))
        .collect();
    list.sort_by_key(|(name, _)| name.to_lowercase());
    list
}

/// A preset name as a file name: nothing a file system objects to, no leading dot, not too long.
pub fn clean_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c })
        .collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned = cleaned.trim_start_matches(['.', ' ']).chars().take(60).collect::<String>();
    // Windows drops trailing dots and spaces, and keeps a few names for its devices.
    let cleaned = cleaned.trim_end_matches(['.', ' ']);
    let stem = cleaned.split('.').next().unwrap_or("").to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    if device {
        format!("{cleaned} preset")
    } else {
        cleaned.to_owned()
    }
}

/// Where a preset of this name is, or would be, saved.
pub fn user_path(name: &str) -> Option<PathBuf> {
    let name = clean_name(name);
    (!name.is_empty()).then_some(user_dir()?.join(format!("{name}.{EXT}")))
}

/// Saves the current settings under `name`, replacing a preset of that name.
pub fn save(params: &KSpaceParams, name: &str) -> Result<String, String> {
    save_in(&user_dir().ok_or("There is no home folder to keep presets in")?, params, name)
}

fn save_in(dir: &Path, params: &KSpaceParams, name: &str) -> Result<String, String> {
    let name = clean_name(name);
    if name.is_empty() {
        return Err("That is not a name".to_owned());
    }
    let path = dir.join(format!("{name}.{EXT}"));
    std::fs::create_dir_all(dir).map_err(|e| format!("Cannot make the folder: {e}"))?;
    // Written beside it and moved into place, so a failure leaves the old preset whole.
    let tmp = dir.join(format!(".{name}.{EXT}.tmp"));
    std::fs::write(&tmp, to_text(params, &name)).and_then(|_| std::fs::rename(&tmp, &path)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Cannot save: {e}")
    })?;
    Ok(name)
}

/// Shows the preset folder in the file manager.
pub fn reveal(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    jupiter_common::desktop::reveal(dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factory_presets_read_cleanly() {
        let params = KSpaceParams::default();
        for (name, text) in FACTORY {
            let (values, bad) = parse(&params, text);
            assert!(bad.is_empty(), "{name}: cannot read {bad:?}");
            assert!(*name == "Init" || !values.is_empty(), "{name} is empty");
        }
    }

    #[test]
    fn a_saved_preset_is_listed_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("kspace-preset-test-{}", std::process::id()));
        let params = KSpaceParams::default();
        assert_eq!(save_in(&dir, &params, " My: Test/One ").as_deref(), Ok("My Test One"));
        assert!(save_in(&dir, &params, " .. ").is_err());
        // Saving under the same name replaces, and leaves nothing else behind.
        assert!(save_in(&dir, &params, "My Test One").is_ok());
        let list = presets_in(&dir);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].0, "My Test One");
        let text = std::fs::read_to_string(&list[0].1).unwrap();
        // Everything is at its default, so there is nothing to say but the name.
        assert_eq!(text, "# K-SPACE preset: My Test One\n");
        let (values, bad) = parse(&params, &text);
        assert!(values.is_empty() && bad.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn values_come_back_as_they_were_written() {
        let params = KSpaceParams::default();
        let text = "seq = FLAIR\nfield = 7   # 7.00 T\nsync = On\noctave = -2\ndivision = 1/16\nnonsense = 1\nfield = lots\n";
        let (values, bad) = parse(&params, text);
        assert_eq!(bad, ["nonsense = 1", "field = lots"]);
        let shown: Vec<String> = values.iter().map(|(ptr, n)| unsafe { ptr.normalized_value_to_string(*n, true) }).collect();
        assert_eq!(shown, ["FLAIR", "7.00 T", "On", "-2", "1/16"]);
    }

    #[test]
    fn names_become_file_names() {
        assert_eq!(clean_name("  Cold Head: Magnet/Room  "), "Cold Head Magnet Room");
        assert_eq!(clean_name("..\\..\\x"), "x");
        assert_eq!(clean_name(" / "), "");
        assert_eq!(clean_name("Loud. "), "Loud");
        assert_eq!(clean_name("nul"), "nul preset");
        assert_eq!(clean_name("com1.x"), "com1.x preset");
        assert_eq!(clean_name("Compass"), "Compass");
    }
}
