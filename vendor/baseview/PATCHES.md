# Patched baseview

This is baseview at commit 9a0b42c (https://github.com/RustAudio/baseview), the revision
`nih_plug_egui` asks for, with fixes to its X11 side. It first lived in `mri-vst/vendor/baseview`
(K-SPACE), which is why the changes are marked `K-SPACE:` in the source, and then in a sibling
`baseview-patched` directory. It now lives here, in the plugins' monorepo, and every plugin in the
workspace builds against it.

## Using it

The workspace's root `Cargo.toml` patches it in:

```toml
[patch."https://github.com/RustAudio/baseview.git"]
baseview = { path = "vendor/baseview" }
```

This replaces baseview for everything in the build, including the slightly older revision that
`nih_plug` itself asks for. `cargo tree -i baseview` should then show this directory only.

## The bug: blank editor after reopening

In a host, closing the editor and opening it again sometimes gave a window that showed whatever
was under it and took no input. Its thread had drawn one to three frames and was then stuck for
good in `glXSwapBuffers`. Seen with Bitwig Studio on the NVIDIA driver under Xwayland.

1. `src/gl/x11.rs`: `GlContext` destroys its GLX context when dropped. Upstream's `Drop` is empty,
   so every closed editor left a context behind whose display connection was closed right after.
   The next window, on a new connection, then hung in its first buffer swaps. This is the fix
   for the blank window.
2. `src/x11/window.rs`: `WindowInner` drops the OpenGL context before the X connection (needed by
   1), and `WindowHandle::close()` waits, for two seconds at most, until the window thread has
   finished. Upstream only sets a flag, so the old thread was still drawing while the host
   destroyed the parent window or opened the next editor.
3. `src/gl/x11.rs`: `make_current`, `make_not_current` and `swap_buffers` ignore X errors instead
   of panicking: a host may destroy the parent window before it closes the editor.

`tools/reopen-test/` (at the repository root) plays such a host for any CLAP plugin: it opens
the editor in a parent window, closes it, opens it again and reports editors that stay blank and
threads that pile up (usage at the top of `tools/reopen-test/src/main.rs`). Unpatched, about two
in three reopened editors stay blank; patched, none in 40.

A related bug this does not fix, because it is in the plugin: egui textures belong to one editor
window. A `TextureHandle` kept in state that outlives the window (the user state given to
`create_egui_editor`) is dead in the next window, and egui logs `Failed to find texture`. Drop
such handles in the editor's build callback, which runs once per window.

## Other changes

- `src/x11/keyboard.rs` reads the keyboard layout from the X server (`Keymap`) and uses it for
  typed characters. Upstream assumes a US keyboard. Dead keys and compose are not handled.
- `key_mods` in `src/x11/keyboard.rs` mapped the mouse buttons to Alt, Num Lock and Meta instead of
  Mod1, Mod2 and Mod4, so a click left Alt "held" and the next Backspace deleted a word.
- `baseview::set_wants_keyboard` lets a handler ask for the keyboard: the event loop
  (`follow_keyboard_wish` in `src/x11/event_loop.rs`) then takes the X input focus for the window
  and returns it afterwards. Without it Bitwig keeps Space for its transport. To call it, the
  plugin needs baseview as a direct dependency: `baseview.workspace = true` (K-SPACE does).
