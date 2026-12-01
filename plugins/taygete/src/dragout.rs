//! Dragging files out of the plugin window into the host (X11 drag and drop, XDND v5).
//!
//! The plugin's windowing layer cannot start drags, so this runs the source side of the
//! protocol on a private X connection: it follows the pointer while the mouse button is held,
//! talks to whichever window is under it, and hands over a `text/uri-list` when dropped.

use std::path::Path;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragOutcome {
    /// The target took the file.
    Dropped,
    /// Released over something that does not accept the file (or the drag never started).
    Cancelled,
}

struct Atoms {
    aware: Atom,
    proxy: Atom,
    enter: Atom,
    position: Atom,
    status: Atom,
    leave: Atom,
    drop: Atom,
    finished: Atom,
    selection: Atom,
    action_copy: Atom,
    uri_list: Atom,
    targets: Atom,
    stamp: Atom,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Target {
    /// The XdndAware window.
    window: Window,
    /// Where messages are actually sent (differs from `window` when a proxy is set).
    dest: Window,
    version: u32,
}

fn err<E: std::fmt::Display>(e: E) -> String {
    format!("X11 drag failed: {e}")
}

fn file_uri(path: &Path) -> String {
    let mut s = String::from("file://");
    for &b in path.to_string_lossy().as_bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

struct Source {
    conn: RustConnection,
    root: Window,
    window: Window,
    atoms: Atoms,
    data: Vec<u8>,
    /// The window currently being dragged over, if it accepts drops at all.
    target: Option<Target>,
    accepted: bool,
    status_pending: bool,
    finished: bool,
    /// What the target said in XdndFinished (protocol version 5 and up).
    finish_ok: bool,
}

impl Source {
    fn new(path: &Path) -> Result<Self, String> {
        let (conn, screen_num) = x11rb::connect(None).map_err(err)?;
        let root = conn.setup().roots[screen_num].root;
        let window = conn.generate_id().map_err(err)?;
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            root,
            -10,
            -10,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )
        .map_err(err)?;
        let atom = |name: &str| -> Result<Atom, String> {
            Ok(conn.intern_atom(false, name.as_bytes()).map_err(err)?.reply().map_err(err)?.atom)
        };
        let atoms = Atoms {
            aware: atom("XdndAware")?,
            proxy: atom("XdndProxy")?,
            enter: atom("XdndEnter")?,
            position: atom("XdndPosition")?,
            status: atom("XdndStatus")?,
            leave: atom("XdndLeave")?,
            drop: atom("XdndDrop")?,
            finished: atom("XdndFinished")?,
            selection: atom("XdndSelection")?,
            action_copy: atom("XdndActionCopy")?,
            uri_list: atom("text/uri-list")?,
            targets: atom("TARGETS")?,
            stamp: atom("_TAYGETE_STAMP")?,
        };
        let data = format!("{}\r\n", file_uri(path)).into_bytes();
        Ok(Self { conn, root, window, atoms, data, target: None, accepted: false, status_pending: false, finished: false, finish_ok: true })
    }

    /// A current server timestamp, obtained by touching a property on our own window.
    fn timestamp(&mut self) -> Result<u32, String> {
        self.conn
            .change_property8(PropMode::REPLACE, self.window, self.atoms.stamp, AtomEnum::STRING, b"x")
            .map_err(err)?;
        self.conn.flush().map_err(err)?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(500) {
            match self.conn.poll_for_event().map_err(err)? {
                Some(Event::PropertyNotify(e)) if e.atom == self.atoms.stamp => return Ok(e.time),
                Some(ev) => self.handle(ev)?,
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        }
        Ok(x11rb::CURRENT_TIME)
    }

    fn message(&self, t: Target, kind: Atom, data: [u32; 5]) -> Result<(), String> {
        let ev = ClientMessageEvent::new(32, t.window, kind, data);
        self.conn.send_event(false, t.dest, EventMask::NO_EVENT, ev).map_err(err)?;
        self.conn.flush().map_err(err)
    }

    fn handle(&mut self, ev: Event) -> Result<(), String> {
        match ev {
            Event::ClientMessage(e) if e.type_ == self.atoms.status => {
                // A late answer from a window the pointer has already left must not count.
                let d = e.data.as_data32();
                if self.target.map(|t| t.window == d[0]).unwrap_or(false) {
                    self.accepted = d[1] & 1 == 1;
                    self.status_pending = false;
                }
            }
            Event::ClientMessage(e) if e.type_ == self.atoms.finished => {
                let d = e.data.as_data32();
                self.finished = true;
                if self.target.map(|t| t.version >= 5).unwrap_or(false) {
                    self.finish_ok = d[1] & 1 == 1;
                }
            }
            Event::SelectionRequest(e) => {
                let mut property = e.property;
                if e.target == self.atoms.targets {
                    self.conn
                        .change_property32(
                            PropMode::REPLACE,
                            e.requestor,
                            e.property,
                            AtomEnum::ATOM,
                            &[self.atoms.targets, self.atoms.uri_list],
                        )
                        .map_err(err)?;
                } else if e.target == self.atoms.uri_list {
                    self.conn
                        .change_property8(PropMode::REPLACE, e.requestor, e.property, e.target, &self.data)
                        .map_err(err)?;
                } else {
                    property = x11rb::NONE;
                }
                let reply = SelectionNotifyEvent {
                    response_type: SELECTION_NOTIFY_EVENT,
                    sequence: 0,
                    time: e.time,
                    requestor: e.requestor,
                    selection: e.selection,
                    target: e.target,
                    property,
                };
                self.conn.send_event(false, e.requestor, EventMask::NO_EVENT, reply).map_err(err)?;
                self.conn.flush().map_err(err)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn pump(&mut self) -> Result<(), String> {
        while let Some(ev) = self.conn.poll_for_event().map_err(err)? {
            self.handle(ev)?;
        }
        Ok(())
    }

    fn wait(&mut self, max: Duration, mut done: impl FnMut(&Self) -> bool) -> Result<bool, String> {
        let start = Instant::now();
        loop {
            self.pump()?;
            if done(self) {
                return Ok(true);
            }
            if start.elapsed() >= max {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// The outermost drop-aware window at a root position.
    fn target_at(&self, x: i16, y: i16) -> Result<Option<Target>, String> {
        let mut w = self.root;
        for _ in 0..32 {
            let t = self.conn.translate_coordinates(self.root, w, x, y).map_err(err)?.reply().map_err(err)?;
            if t.child == x11rb::NONE {
                break;
            }
            w = t.child;
            if w == self.window {
                break;
            }
            let aware = self
                .conn
                .get_property(false, w, self.atoms.aware, AtomEnum::ANY, 0, 1)
                .map_err(err)?
                .reply()
                .map_err(err)?;
            if aware.type_ != x11rb::NONE {
                let version = aware.value32().and_then(|mut v| v.next()).unwrap_or(3).min(5);
                let proxy = self
                    .conn
                    .get_property(false, w, self.atoms.proxy, AtomEnum::WINDOW, 0, 1)
                    .map_err(err)?
                    .reply()
                    .map_err(err)?;
                let dest = proxy.value32().and_then(|mut v| v.next()).filter(|p| *p != x11rb::NONE).unwrap_or(w);
                return Ok(Some(Target { window: w, dest, version }));
            }
        }
        Ok(None)
    }

    fn pointer(&self) -> Result<(i16, i16, bool), String> {
        let p = self.conn.query_pointer(self.root).map_err(err)?.reply().map_err(err)?;
        let held = u16::from(p.mask) & u16::from(KeyButMask::BUTTON1) != 0;
        Ok((p.root_x, p.root_y, held))
    }
}

/// Runs a whole drag, blocking until the button is released and the drop is settled.
///
/// With `script == None` the real pointer is followed; the mouse button must already be held.
/// A script is a list of root positions to visit before releasing, for tests.
pub fn drag_file(path: &Path, script: Option<Vec<(i16, i16)>>) -> Result<DragOutcome, String> {
    let mut s = Source::new(path)?;
    let result = run(&mut s, script);
    if result.is_err() {
        // Do not leave the target showing a drop highlight if something went wrong half way.
        if let Some(t) = s.target {
            let _ = s.message(t, s.atoms.leave, [s.window, 0, 0, 0, 0]);
        }
    }
    result
}

fn run(s: &mut Source, script: Option<Vec<(i16, i16)>>) -> Result<DragOutcome, String> {
    let time = s.timestamp()?;
    s.conn.set_selection_owner(s.window, s.atoms.selection, time).map_err(err)?;
    s.conn.flush().map_err(err)?;

    let mut script = script.map(|v| v.into_iter());
    let scripted = script.is_some();
    let mut sent: Option<(i16, i16)> = None;
    let mut last = (0i16, 0i16);
    let started = Instant::now();
    let mut moved_at = Instant::now();
    let leave = |s: &mut Source| -> Result<DragOutcome, String> {
        if let Some(t) = s.target.take() {
            s.message(t, s.atoms.leave, [s.window, 0, 0, 0, 0])?;
        }
        Ok(DragOutcome::Cancelled)
    };

    loop {
        s.pump()?;
        let (x, y, held) = match script.as_mut() {
            Some(it) => match it.next() {
                Some((x, y)) => (x, y, true),
                None => (last.0, last.1, false),
            },
            None => s.pointer()?,
        };
        if held {
            if (x, y) != last {
                moved_at = Instant::now();
            }
            last = (x, y);
        }
        // If the release happens somewhere this X connection cannot see (a native Wayland
        // window, say), the button would look held forever. A pointer that has not moved for
        // this long, or a drag that has gone on for minutes, is taken as that case.
        if !scripted && (moved_at.elapsed() > Duration::from_secs(20) || started.elapsed() > Duration::from_secs(120)) {
            return leave(s);
        }
        if !held {
            break;
        }
        // Windows can vanish under the pointer (menus, tooltips); that is "no target", not an error.
        let now = s.target_at(x, y).unwrap_or(None);
        if now != s.target {
            if let Some(old) = s.target {
                s.message(old, s.atoms.leave, [s.window, 0, 0, 0, 0])?;
            }
            if let Some(t) = now {
                s.message(t, s.atoms.enter, [s.window, t.version << 24, s.atoms.uri_list, 0, 0])?;
            }
            s.target = now;
            s.accepted = false;
            s.status_pending = false;
            sent = None;
        }
        if let Some(t) = s.target {
            if !s.status_pending && sent != Some((x, y)) {
                let time = s.timestamp()?;
                let pos = ((x as u16 as u32) << 16) | (y as u16 as u32);
                s.message(t, s.atoms.position, [s.window, 0, pos, time, s.atoms.action_copy])?;
                s.status_pending = true;
                sent = Some((x, y));
            }
        }
        std::thread::sleep(Duration::from_millis(if scripted { 40 } else { 8 }));
    }

    let Some(t) = s.target else { return Ok(DragOutcome::Cancelled) };
    // Make sure the target has seen the final position and answered before deciding.
    s.wait(Duration::from_millis(300), |s| !s.status_pending)?;
    if sent != Some(last) {
        let time = s.timestamp()?;
        let pos = ((last.0 as u16 as u32) << 16) | (last.1 as u16 as u32);
        s.message(t, s.atoms.position, [s.window, 0, pos, time, s.atoms.action_copy])?;
        s.status_pending = true;
        s.wait(Duration::from_millis(300), |s| !s.status_pending)?;
    }
    if !s.accepted || s.status_pending {
        return leave(s);
    }
    let time = s.timestamp()?;
    s.message(t, s.atoms.drop, [s.window, 0, time, 0, 0])?;
    // The target now fetches the data; keep answering until it says it is done. Some targets
    // never send XdndFinished, so a timeout still counts as delivered.
    s.wait(Duration::from_secs(4), |s| s.finished)?;
    s.target = None;
    Ok(if s.finish_ok { DragOutcome::Dropped } else { DragOutcome::Cancelled })
}
