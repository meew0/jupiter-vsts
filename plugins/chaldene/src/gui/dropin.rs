//! Files dropped onto the editor (X11). The windowing library does not handle drops on Linux, so
//! this speaks the XDND protocol itself, from a thread with its own connection to the server.
//!
//! The difficulty is who a drag source talks to. A compositor bridging a drag from a Wayland
//! program (KWin does it this way) only considers the managed top-level window under the
//! pointer, and sends its messages to whoever created that window. Inside a host that is the
//! host's window, and in the standalone app it is the windowing library's: neither is ours, and
//! neither takes drops. So for the duration of a drag, and only then, an invisible top-level
//! window of our own is laid exactly over the editor. Every drag begins with its source taking
//! the `XdndSelection`, which is how the start of one is noticed.
//!
//! Sources that look inside top-level windows instead are served as well: the editor window is
//! marked as drop-aware with a helper window as its proxy.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use x11rb::connection::Connection;
use x11rb::properties::{WmHints, WmSizeHints, WmSizeHintsSpecification};
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

pub enum DropEvent {
    /// Files are being dragged over the editor at this position (in window pixels), or have left.
    Hover(Option<(f32, f32)>),
    Drop(Vec<PathBuf>, (f32, f32)),
}

/// Stops the watcher when dropped.
pub struct Guard(Arc<AtomicBool>);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Starts watching for drops on the editor window, which is the child of `parent`.
pub fn watch(parent: u32, tx: Sender<DropEvent>) -> Option<Guard> {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::Builder::new()
        .name("chaldene-drop".into())
        .spawn(move || {
            let _ = run(parent, tx, flag);
        })
        .ok()?;
    Some(Guard(stop))
}

/// `CHALDENE_DROP_DEBUG=1` prints what the drop watcher sees, for when drops do not arrive.
fn note(text: impl FnOnce() -> String) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("CHALDENE_DROP_DEBUG").is_some()) {
        eprintln!("[chaldene drop] {}", text());
    }
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn decode_uri(line: &str) -> Option<PathBuf> {
    let rest = line.trim().strip_prefix("file://")?;
    // An optional host name comes before the path.
    let rest = &rest[rest.find('/')?..];
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() && rest.is_char_boundary(i + 1) && rest.is_char_boundary(i + 3) {
            if let Ok(v) = u8::from_str_radix(&rest[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    Some(PathBuf::from(String::from_utf8(out).ok()?))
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
    type_list: Atom,
    action_copy: Atom,
    uri_list: Atom,
    data: Atom,
}

/// The invisible window that catches drags above the editor.
struct Catcher {
    window: Window,
    shown: Option<Instant>,
}

impl Catcher {
    /// Creates the window (unmapped). Needs a visual with an alpha channel, so that it can be
    /// there without being seen.
    fn new(conn: &RustConnection, screen_num: usize, parent: Window, aware: Atom) -> Result<Option<Self>, String> {
        let screen = &conn.setup().roots[screen_num];
        let Some(visual) = screen.allowed_depths.iter().find(|d| d.depth == 32).and_then(|d| d.visuals.first()).map(|v| v.visual_id) else {
            return Ok(None);
        };
        let colormap = conn.generate_id().map_err(err)?;
        conn.create_colormap(ColormapAlloc::NONE, colormap, screen.root, visual).map_err(err)?;
        let window = conn.generate_id().map_err(err)?;
        conn.create_window(
            32,
            window,
            screen.root,
            0,
            0,
            16,
            16,
            0,
            WindowClass::INPUT_OUTPUT,
            visual,
            &CreateWindowAux::new()
                .background_pixel(0)
                .border_pixel(0)
                .colormap(colormap)
                .event_mask(EventMask::BUTTON_PRESS | EventMask::POINTER_MOTION | EventMask::ENTER_WINDOW),
        )
        .map_err(err)?;
        let atom = |name: &str| -> Result<Atom, String> { Ok(conn.intern_atom(false, name.as_bytes()).map_err(err)?.reply().map_err(err)?.atom) };
        // A window the window manager places where it is told, leaves bare, keeps above the
        // editor, never focuses and lists nowhere.
        conn.change_property8(PropMode::REPLACE, window, AtomEnum::WM_NAME, AtomEnum::STRING, b"Chaldene").map_err(err)?;
        conn.change_property32(PropMode::REPLACE, window, AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW, &[parent]).map_err(err)?;
        conn.change_property32(PropMode::REPLACE, window, atom("_NET_WM_WINDOW_TYPE")?, AtomEnum::ATOM, &[atom("_NET_WM_WINDOW_TYPE_UTILITY")?])
            .map_err(err)?;
        conn.change_property32(
            PropMode::REPLACE,
            window,
            atom("_NET_WM_STATE")?,
            AtomEnum::ATOM,
            &[atom("_NET_WM_STATE_SKIP_TASKBAR")?, atom("_NET_WM_STATE_SKIP_PAGER")?, atom("_NET_WM_STATE_ABOVE")?],
        )
        .map_err(err)?;
        let motif = atom("_MOTIF_WM_HINTS")?;
        conn.change_property32(PropMode::REPLACE, window, motif, motif, &[2, 0, 0, 0, 0]).map_err(err)?;
        conn.change_property32(PropMode::REPLACE, window, atom("_NET_WM_USER_TIME")?, AtomEnum::CARDINAL, &[0]).map_err(err)?;
        let mut hints = WmHints::new();
        hints.input = Some(false);
        hints.set(conn, window).map_err(err)?;
        conn.change_property32(PropMode::REPLACE, window, aware, AtomEnum::ATOM, &[5]).map_err(err)?;
        Ok(Some(Self { window, shown: None }))
    }

    /// Lays the window over the editor, if the editor can be seen.
    fn show(&mut self, conn: &RustConnection, root: Window, editor: Window) {
        let visible = conn.get_window_attributes(editor).ok().and_then(|c| c.reply().ok()).map(|a| a.map_state == MapState::VIEWABLE).unwrap_or(false);
        let geometry = conn.get_geometry(editor).ok().and_then(|c| c.reply().ok());
        let origin = conn.translate_coordinates(editor, root, 0, 0).ok().and_then(|c| c.reply().ok());
        let (Some(g), Some(o), true) = (geometry, origin, visible) else { return };
        let (x, y, w, h) = (o.dst_x as i32, o.dst_y as i32, g.width as u32, g.height as u32);
        let size = WmSizeHints {
            position: Some((WmSizeHintsSpecification::UserSpecified, x, y)),
            size: Some((WmSizeHintsSpecification::UserSpecified, w as i32, h as i32)),
            ..WmSizeHints::new()
        };
        let _ = size.set_normal_hints(conn, self.window);
        let place = ConfigureWindowAux::new().x(x).y(y).width(w).height(h).stack_mode(StackMode::ABOVE);
        let _ = conn.configure_window(self.window, &place);
        let _ = conn.map_window(self.window);
        // Asked again once mapped, for window managers that place new windows themselves.
        let _ = conn.configure_window(self.window, &place);
        let _ = conn.flush();
        note(|| format!("a drag began: catcher {:#x} placed at {x},{y} size {w}x{h}", self.window));
        self.shown = Some(Instant::now());
    }

    fn hide(&mut self, conn: &RustConnection, why: &str) {
        if self.shown.take().is_some() {
            note(|| format!("catcher removed ({why})"));
            let _ = conn.unmap_window(self.window);
            let _ = conn.flush();
        }
    }
}

fn run(parent: Window, tx: Sender<DropEvent>, stop: Arc<AtomicBool>) -> Result<(), String> {
    let (conn, screen_num) = x11rb::connect(None).map_err(err)?;
    let root = conn.setup().roots[screen_num].root;
    // The editor window appears as a child of the window the host handed over.
    let mut editor = x11rb::NONE;
    for _ in 0..150 {
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        if let Ok(tree) = conn.query_tree(parent).map_err(err)?.reply() {
            if let Some(c) = tree.children.last() {
                editor = *c;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if editor == x11rb::NONE {
        return Ok(());
    }
    let atom = |name: &str| -> Result<Atom, String> { Ok(conn.intern_atom(false, name.as_bytes()).map_err(err)?.reply().map_err(err)?.atom) };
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
        type_list: atom("XdndTypeList")?,
        action_copy: atom("XdndActionCopy")?,
        uri_list: atom("text/uri-list")?,
        data: atom("_CHALDENE_DROP")?,
    };
    let helper = conn.generate_id().map_err(err)?;
    conn.create_window(0, helper, root, -10, -10, 1, 1, 0, WindowClass::INPUT_ONLY, x11rb::COPY_FROM_PARENT, &CreateWindowAux::new())
        .map_err(err)?;
    for w in [helper, editor] {
        conn.change_property32(PropMode::REPLACE, w, atoms.aware, AtomEnum::ATOM, &[5]).map_err(err)?;
        conn.change_property32(PropMode::REPLACE, w, atoms.proxy, AtomEnum::WINDOW, &[helper]).map_err(err)?;
    }
    let mut catcher = Catcher::new(&conn, screen_num, parent, atoms.aware)?;
    // Be told whenever someone takes the drag selection, i.e. whenever a drag begins.
    if conn.xfixes_query_version(5, 0).ok().and_then(|c| c.reply().ok()).is_some() {
        let mask = SelectionEventMask::SET_SELECTION_OWNER | SelectionEventMask::SELECTION_WINDOW_DESTROY | SelectionEventMask::SELECTION_CLIENT_CLOSE;
        conn.xfixes_select_selection_input(helper, atoms.selection, mask).map_err(err)?;
    }
    conn.flush().map_err(err)?;
    note(|| format!("watching editor {editor:#x} (child of {parent:#x}), helper {helper:#x}, catcher {:?}", catcher.as_ref().map(|c| c.window)));

    let send = |to: Window, kind: Atom, data: [u32; 5]| {
        let _ = conn.send_event(false, to, EventMask::NO_EVENT, ClientMessageEvent::new(32, to, kind, data));
        let _ = conn.flush();
    };
    let (mut source, mut target, mut has_files) = (x11rb::NONE, x11rb::NONE, false);
    let mut pos = (0f32, 0f32);
    // Telling that a drag has ended somewhere else, so that the catcher does not stay in the
    // way: nobody announces it. But a drag over the catcher brings a stream of drag messages
    // with every move of the pointer, so pointer movement that goes on for a while with no drag
    // message near it means there is no drag any more. (Pointer movement by itself means
    // nothing: a compositor bridging a drag from a Wayland program keeps delivering it.)
    let mut last_drag_message = Instant::now();
    let mut quiet_since: Option<Instant> = None;
    let mut hide_at: Option<Instant> = None;
    // Set while waiting for the dropped data to be handed over.
    let mut awaiting_data: Option<Instant> = None;
    const QUIET: Duration = Duration::from_millis(350);
    while !stop.load(Ordering::Acquire) {
        if hide_at.map(|t| Instant::now() >= t).unwrap_or(false) {
            hide_at = None;
            if let Some(c) = catcher.as_mut() {
                c.hide(&conn, "the drop is done");
            }
        }
        if awaiting_data.map(|t| t.elapsed() > Duration::from_secs(3)).unwrap_or(false) {
            // The data never came. The source must still be told, or it waits for ever.
            awaiting_data = None;
            note(|| "the dropped data did not arrive".into());
            let _ = tx.send(DropEvent::Hover(None));
            send(source, atoms.finished, [target, 0, x11rb::NONE, 0, 0]);
            hide_at = Some(Instant::now() + Duration::from_millis(250));
        }
        let Some(ev) = conn.poll_for_event().map_err(err)? else {
            std::thread::sleep(Duration::from_millis(8));
            continue;
        };
        if let Event::ClientMessage(e) = &ev {
            if [atoms.enter, atoms.position, atoms.leave, atoms.drop].contains(&e.type_) {
                last_drag_message = Instant::now();
                quiet_since = None;
            }
        }
        match ev {
            Event::XfixesSelectionNotify(e) if e.selection == atoms.selection => {
                if let Some(c) = catcher.as_mut() {
                    if e.owner != x11rb::NONE {
                        // (Also when it is still there from the last drag: it may have moved.)
                        hide_at = None;
                        quiet_since = None;
                        last_drag_message = Instant::now();
                        c.show(&conn, root, editor);
                    } else {
                        c.hide(&conn, "the drag selection was given up");
                    }
                }
            }
            Event::MotionNotify(_) => {
                if let Some(c) = catcher.as_mut() {
                    let now = Instant::now();
                    if c.shown.is_some() && hide_at.is_none() && now.duration_since(last_drag_message) > QUIET {
                        let since = *quiet_since.get_or_insert(now);
                        if now.duration_since(since) > QUIET {
                            quiet_since = None;
                            c.hide(&conn, "the pointer moves and nothing is being dragged");
                        }
                    }
                }
            }
            Event::ButtonPress(e) => {
                if let Some(c) = catcher.as_mut() {
                    // A press cannot happen in the middle of a drag: the catcher is left over.
                    c.hide(&conn, "a click");
                    hide_at = None;
                    quiet_since = None;
                    // The click was meant for the editor: pass it on.
                    let press = ButtonPressEvent { event: editor, child: x11rb::NONE, ..e };
                    let _ = conn.send_event(false, editor, EventMask::BUTTON_PRESS, press);
                    let _ = conn.flush();
                }
            }
            Event::ClientMessage(e) if e.type_ == atoms.enter => {
                let d = e.data.as_data32();
                source = d[0];
                target = e.window;
                let types: Vec<u32> = if d[1] & 1 == 1 {
                    conn.get_property(false, source, atoms.type_list, AtomEnum::ATOM, 0, 256)
                        .ok()
                        .and_then(|c| c.reply().ok())
                        .and_then(|r| r.value32().map(|v| v.collect()))
                        .unwrap_or_default()
                } else {
                    d[2..5].to_vec()
                };
                has_files = types.contains(&atoms.uri_list);
                note(|| format!("drag entered window {target:#x} from source {source:#x}, carries files: {has_files}"));
            }
            Event::ClientMessage(e) if e.type_ == atoms.position => {
                let d = e.data.as_data32();
                source = d[0];
                target = e.window;
                let (rx, ry) = ((d[2] >> 16) as i16, (d[2] & 0xffff) as i16);
                if let Some(t) = conn.translate_coordinates(root, editor, rx, ry).ok().and_then(|c| c.reply().ok()) {
                    pos = (t.dst_x as f32, t.dst_y as f32);
                }
                if has_files {
                    let _ = tx.send(DropEvent::Hover(Some(pos)));
                }
                // Accept, and ask to be kept informed of every move.
                send(source, atoms.status, [target, if has_files { 3 } else { 0 }, 0, 0, if has_files { atoms.action_copy } else { x11rb::NONE }]);
            }
            Event::ClientMessage(e) if e.type_ == atoms.leave => {
                note(|| "drag left".into());
                let _ = tx.send(DropEvent::Hover(None));
                has_files = false;
            }
            Event::ClientMessage(e) if e.type_ == atoms.drop => {
                let d = e.data.as_data32();
                source = d[0];
                target = e.window;
                note(|| format!("drop requested, carries files: {has_files}"));
                if has_files {
                    let _ = conn.convert_selection(helper, atoms.selection, atoms.uri_list, atoms.data, d[2]);
                    let _ = conn.flush();
                    awaiting_data = Some(Instant::now());
                } else {
                    send(source, atoms.finished, [target, 0, x11rb::NONE, 0, 0]);
                    hide_at = Some(Instant::now() + Duration::from_millis(250));
                }
            }
            Event::SelectionNotify(e) if e.requestor == helper && awaiting_data.is_some() => {
                awaiting_data = None;
                let mut files = Vec::new();
                if e.property != x11rb::NONE {
                    if let Some(r) = conn.get_property(true, helper, atoms.data, AtomEnum::ANY, 0, 1 << 18).ok().and_then(|c| c.reply().ok()) {
                        let text = String::from_utf8_lossy(&r.value).to_string();
                        files = text.lines().filter(|l| !l.starts_with('#')).filter_map(decode_uri).collect();
                    }
                }
                let ok = !files.is_empty();
                note(|| format!("dropped at {pos:?}: {files:?}"));
                let _ = tx.send(DropEvent::Hover(None));
                if ok {
                    let _ = tx.send(DropEvent::Drop(files, pos));
                }
                send(source, atoms.finished, [target, ok as u32, if ok { atoms.action_copy } else { x11rb::NONE }, 0, 0]);
                has_files = false;
                // The drag is over. The catcher goes a moment later, once the source has had
                // its answer: taking the window away under it leaves the source hanging.
                hide_at = Some(Instant::now() + Duration::from_millis(250));
            }
            _ => {}
        }
    }
    // Leave things as they were found (the editor window may be gone already, which is fine).
    let _ = conn.delete_property(editor, atoms.aware);
    let _ = conn.delete_property(editor, atoms.proxy);
    if let Some(c) = catcher {
        let _ = conn.destroy_window(c.window);
    }
    let _ = conn.destroy_window(helper);
    let _ = conn.flush();
    Ok(())
}
