#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod win;
#[cfg(target_os = "linux")]
mod x11;

mod clipboard;
mod event;
mod keyboard;
mod mouse_cursor;
mod window;
mod window_info;
mod window_open_options;

#[cfg(feature = "opengl")]
pub mod gl;

/// K-SPACE: says whether the window of the calling thread, which must be the window's own thread
/// (the one its handler is called on), wants the keyboard to itself, as it does while a text
/// field is being typed into. On X11 the window then takes the input focus and gives it back
/// afterwards. A plugin window otherwise only gets the keys its host passes on, and a host
/// keeps its own shortcuts: Bitwig starts and stops playback on Space. Nothing happens on the
/// other platforms.
pub fn set_wants_keyboard(want: bool) {
    #[cfg(target_os = "linux")]
    x11::WANTS_KEYBOARD.with(|w| w.set(want));
    #[cfg(not(target_os = "linux"))]
    let _ = want;
}

pub use clipboard::*;
pub use event::*;
pub use mouse_cursor::MouseCursor;
pub use window::*;
pub use window_info::*;
pub use window_open_options::*;
