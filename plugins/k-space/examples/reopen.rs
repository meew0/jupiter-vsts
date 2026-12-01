//! Plays the host for the editor: opens it in a parent window, closes it and opens it again, many
//! times and with varying pauses, and checks every time that the new window draws itself.
//!
//!     cargo run --release --example reopen -- [rounds] [mode]
//!
//! mode 0 destroys the parent window after the editor (the polite host), 1 before it, 2 keeps
//! one parent window for all rounds.
//!
//! X11 only: elsewhere this does nothing.

#[cfg(target_os = "linux")]
mod host {
    use nih_plug::prelude::*;
    use std::sync::Arc;
    use std::time::Duration;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::*;
    use x11rb::wrapper::ConnectionExt as _;

    struct Host;

    impl GuiContext for Host {
        fn plugin_api(&self) -> PluginApi {
            PluginApi::Clap
        }
        fn request_resize(&self) -> bool {
            true
        }
        unsafe fn raw_begin_set_parameter(&self, _param: ParamPtr) {}
        unsafe fn raw_set_parameter_normalized(&self, _param: ParamPtr, _normalized: f32) {}
        unsafe fn raw_end_set_parameter(&self, _param: ParamPtr) {}
        fn get_state(&self) -> PluginState {
            unimplemented!()
        }
        fn set_state(&self, _state: PluginState) {}
    }

    /// Whether the window shows a picture: more than a handful of different pixel values.
    fn drawn(conn: &impl Connection, win: Window, w: u16, h: u16) -> bool {
        let Ok(Ok(img)) = conn.get_image(ImageFormat::Z_PIXMAP, win, 0, 0, w, h, !0).map(|c| c.reply()) else {
            return false;
        };
        let mut seen = std::collections::HashSet::new();
        for px in img.data.chunks_exact(4).step_by(97) {
            seen.insert([px[0], px[1], px[2]]);
        }
        seen.len() > 40
    }

    pub fn main() {
        let args: Vec<u64> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
        let rounds = args.first().copied().unwrap_or(40);
        let mode = args.get(1).copied().unwrap_or(0);
        let editor = kspace::standalone_editor().unwrap();
        let (w, h) = editor.size();
        let (conn, screen) = x11rb::connect(None).unwrap();
        let root = conn.setup().roots[screen].root;
        let make_parent = || {
            let id = conn.generate_id().unwrap();
            conn.create_window(0, id, root, 40, 40, w as u16, h as u16, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new().background_pixel(0x203040))
                .unwrap();
            conn.map_window(id).unwrap();
            conn.sync().unwrap();
            id
        };
        let mut seed = 12345u64;
        let mut rand = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let mut parent = make_parent();
        let mut blank = 0;
        for round in 0..rounds {
            if let Some(ms) = std::env::var("REOPEN_SETTLE").ok().and_then(|v| v.parse().ok()) {
                std::thread::sleep(Duration::from_millis(ms));
            }
            let handle = editor.spawn(ParentWindowHandle::X11Window(parent), Arc::new(Host));
            // Give it time for a few frames, then look at it.
            let f0 = kspace::editor_frames();
            std::thread::sleep(Duration::from_millis(350 + rand(300)));
            let frames = kspace::editor_frames() - f0;
            let child = conn.query_tree(parent).unwrap().reply().unwrap().children.last().copied();
            let ok = child.is_some_and(|c| drawn(&conn, c, w as u16, h as u16));
            if !ok {
                blank += 1;
            }
            let threads = std::fs::read_dir("/proc/self/task").map(|d| d.count()).unwrap_or(0);
            let fds = std::fs::read_dir("/proc/self/fd").map(|d| d.count()).unwrap_or(0);
            println!("round {round}: {} ({frames} frames, {threads} threads, {fds} fds)", if ok { "drawn" } else { "BLANK" });
            match mode {
                0 => {
                    drop(handle);
                    conn.destroy_window(parent).unwrap();
                }
                1 => {
                    conn.destroy_window(parent).unwrap();
                    conn.sync().unwrap();
                    drop(handle);
                }
                _ => drop(handle),
            }
            conn.sync().unwrap();
            // Hosts reopen at once, or a little later.
            std::thread::sleep(Duration::from_millis([0, 0, 1, 5, 14, 16, 30, 120][rand(8) as usize]));
            if mode != 2 {
                parent = make_parent();
            }
        }
        // Let the last window thread finish before the process goes away under it.
        std::thread::sleep(Duration::from_millis(200));
        println!("{blank} of {rounds} windows stayed blank");
        std::process::exit((blank > 0) as i32);
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    host::main();
    #[cfg(not(target_os = "linux"))]
    eprintln!("This test plays an X11 host and only runs on Linux.");
}
