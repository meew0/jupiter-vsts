//! Plays the host for the editor: opens it in a parent window, closes it, opens it again, and
//! checks each time that the editor really draws and that closing leaves no thread behind.
//!
//!     DISPLAY=$(tools/reopen-test/session.sh) cargo run --release -p reopen-test -- <plugin.clap> [cycles] [open-ms] [gap-ms]
//!     tools/reopen-test/session.sh stop
//!
//! `session.sh` starts a hidden nested KWin session so no windows appear on the desktop. Works
//! with any CLAP plugin that has an X11 editor. Test a copy of the file, not the one a host has
//! loaded.
//!
//! Exit status is 0 only if every opened editor drew and no threads piled up.

#[cfg(target_os = "linux")]
mod x11;

fn main() {
    #[cfg(target_os = "linux")]
    x11::run();
    #[cfg(not(target_os = "linux"))]
    eprintln!("reopen-test drives X11 editors and only runs on Linux.");
}
