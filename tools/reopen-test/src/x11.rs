//! The test itself (see main.rs).

use clap_sys::entry::clap_plugin_entry;
use clap_sys::ext::gui::{clap_plugin_gui, clap_window, clap_window_handle, CLAP_EXT_GUI, CLAP_WINDOW_API_X11};
use clap_sys::factory::plugin_factory::{clap_plugin_factory, CLAP_PLUGIN_FACTORY_ID};
use clap_sys::host::clap_host;
use clap_sys::plugin::clap_plugin;
use clap_sys::version::CLAP_VERSION;
use std::collections::HashSet;
use std::ffi::{c_char, c_void, CString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;

static CALLBACK: AtomicBool = AtomicBool::new(false);

unsafe extern "C" fn get_extension(_: *const clap_host, _: *const c_char) -> *const c_void {
    std::ptr::null()
}
unsafe extern "C" fn nothing(_: *const clap_host) {}
unsafe extern "C" fn request_callback(_: *const clap_host) {
    CALLBACK.store(true, Ordering::SeqCst);
}

fn threads() -> usize {
    std::fs::read_dir("/proc/self/task").map(|d| d.count()).unwrap_or(0)
}

/// Number of distinct colours on a coarse grid over the window, or None if it cannot be read.
fn colours(conn: &impl Connection, window: Window, w: u16, h: u16) -> Option<usize> {
    let img = conn.get_image(ImageFormat::Z_PIXMAP, window, 0, 0, w, h, !0).ok()?.reply().ok()?;
    let bpp = img.data.len() / (w as usize * h as usize);
    let mut seen = HashSet::new();
    for y in (0..h as usize).step_by(7) {
        for x in (0..w as usize).step_by(7) {
            let i = (y * w as usize + x) * bpp;
            seen.insert([img.data[i], img.data[i + 1], img.data[i + 2]]);
        }
    }
    Some(seen.len())
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).expect("usage: reopen-test <plugin.clap> [cycles] [open-ms] [gap-ms]");
    let cycles: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(12);
    let open_ms: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1200);
    let gap_ms: u64 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(150);

    let (conn, screen_num) = x11rb::connect(None).expect("no X display");
    let screen = &conn.setup().roots[screen_num];

    unsafe {
        let lib = libloading::Library::new(path).expect("cannot load plugin");
        let entry: &clap_plugin_entry = &**lib.get::<*const clap_plugin_entry>(b"clap_entry\0").unwrap();
        let cpath = CString::new(path.as_str()).unwrap();
        assert!((entry.init.unwrap())(cpath.as_ptr()));
        let factory = &*((entry.get_factory.unwrap())(CLAP_PLUGIN_FACTORY_ID.as_ptr()) as *const clap_plugin_factory);
        let desc = &*(factory.get_plugin_descriptor.unwrap())(factory, 0);
        let host = Box::leak(Box::new(clap_host {
            clap_version: CLAP_VERSION,
            host_data: std::ptr::null_mut(),
            name: c"reopen-test".as_ptr(),
            vendor: c"".as_ptr(),
            url: c"".as_ptr(),
            version: c"0".as_ptr(),
            get_extension: Some(get_extension),
            request_restart: Some(nothing),
            request_process: Some(nothing),
            request_callback: Some(request_callback),
        }));
        let plugin: *const clap_plugin = (factory.create_plugin.unwrap())(factory, host, desc.id);
        assert!(!plugin.is_null());
        let p = &*plugin;
        assert!((p.init.unwrap())(plugin));
        let gui = &*((p.get_extension.unwrap())(plugin, CLAP_EXT_GUI.as_ptr()) as *const clap_plugin_gui);

        let pump = |ms: u64| {
            let end = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < end {
                if CALLBACK.swap(false, Ordering::SeqCst) {
                    (p.on_main_thread.unwrap())(plugin);
                }
                while let Ok(Some(_)) = conn.poll_for_event() {}
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        pump(1500); // let the built-in sound finish analysing

        let (mut failed, mut first_threads) = (0, None);
        for cycle in 1..=cycles {
            assert!((gui.create.unwrap())(plugin, CLAP_WINDOW_API_X11.as_ptr(), false));
            (gui.set_scale.unwrap())(plugin, 1.0);
            let (mut w, mut h) = (0u32, 0u32);
            (gui.get_size.unwrap())(plugin, &mut w, &mut h);

            let parent = conn.generate_id().unwrap();
            conn.create_window(
                x11rb::COPY_DEPTH_FROM_PARENT, parent, screen.root, 0, 0, w as u16, h as u16, 0,
                WindowClass::INPUT_OUTPUT, screen.root_visual,
                &CreateWindowAux::new().background_pixel(screen.black_pixel).event_mask(EventMask::STRUCTURE_NOTIFY),
            ).unwrap();
            conn.map_window(parent).unwrap();
            conn.flush().unwrap();
            pump(100);

            let window = clap_window { api: CLAP_WINDOW_API_X11.as_ptr(), specific: clap_window_handle { x11: parent as _ } };
            assert!((gui.set_parent.unwrap())(plugin, &window));
            (gui.show.unwrap())(plugin);
            pump(open_ms);

            let child = conn.query_tree(parent).unwrap().reply().unwrap().children.first().copied();
            let seen = child.and_then(|c| colours(&conn, c, w as u16, h as u16));
            let drew = seen.map_or(false, |n| n > 20);
            if !drew {
                failed += 1;
            }

            (gui.hide.unwrap())(plugin);
            (gui.destroy.unwrap())(plugin);
            // Like a host, take the parent window away right after the editor.
            conn.destroy_window(parent).unwrap();
            conn.flush().unwrap();
            pump(gap_ms);
            let t = threads();
            // The plugin's own worker threads may only start during the first cycles.
            if cycle <= 2 {
                first_threads = Some(t);
            }
            println!("cycle {cycle:2}: {} ({} colours), {t} threads after close", if drew { "drew" } else { "BLANK" }, seen.map_or("unreadable".into(), |n| n.to_string()));
        }
        pump(1500);
        let leaked = threads() as i64 - first_threads.unwrap() as i64;
        println!("{failed} of {cycles} editors did not draw; {leaked} threads left over since the second close");
        // The plugin is deliberately not destroyed: a stuck editor thread would crash on unload.
        std::process::exit(if failed == 0 && leaked <= 0 { 0 } else { 1 });
    }
}
