mod xcb_connection;
use xcb_connection::XcbConnection;

mod window;
pub use window::*;

mod cursor;
mod event_loop;
mod keyboard;
mod visual_info;

thread_local! {
    /// K-SPACE: see `crate::set_wants_keyboard`.
    pub(crate) static WANTS_KEYBOARD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
