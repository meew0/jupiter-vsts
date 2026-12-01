//! Talking to the desktop the plugin runs on.

use std::path::Path;
use std::process::{Command, Stdio};

/// Shows a folder in the system's file manager (Explorer, Finder, or whatever `xdg-open` picks).
pub fn reveal(dir: &Path) {
    let opener = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    // Detached: it is the desktop's program, and not ours to wait for.
    let _ = Command::new(opener).arg(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}
