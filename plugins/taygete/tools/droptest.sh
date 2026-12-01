#!/bin/sh
# Checks the drag-out code against a real drop target: starts KWrite inside the hidden nested
# session, simulates dragging a text file onto it, and reports whether KWrite opened it.
#   cargo build --release -p taygete && plugins/taygete/tools/droptest.sh
DIR=${UITEST_DIR:-/tmp/jupiter-uitest/taygete}
HERE=$(dirname "$0")
STOP="$HERE/../../../tools/uitest/stop.sh"
CLI=$(realpath "$HERE/../../../target/release/taygete-cli")
mkdir -p "$DIR"
"$STOP" taygete
sleep 1
rm -f "$DIR/display.txt"
echo "first" > "$DIR/first.txt"
echo "dropped by taygete" > "$DIR/dropped file.txt"
cat > "$DIR/session.sh" <<EOS
#!/bin/sh
echo "\$DISPLAY" > "$DIR/display.txt"
exec env QT_QPA_PLATFORM=xcb kwrite "$DIR/first.txt" > "$DIR/kwrite.log" 2>&1
EOS
chmod +x "$DIR/session.sh"
(env -u WAYLAND_DISPLAY -u DISPLAY QT_QPA_PLATFORM=offscreen kwin_wayland --virtual --xwayland \
  --no-lockscreen --no-global-shortcuts --socket wayland-taygete-uitest --width 1700 --height 1040 \
  --exit-with-session "$DIR/session.sh" > "$DIR/kwin.log" 2>&1 &)
for i in $(seq 1 20); do
  sleep 1
  [ -s "$DIR/display.txt" ] && DISPLAY=$(cat "$DIR/display.txt") xdotool search --name "first.txt" >/dev/null 2>&1 && break
done
sleep 2
export DISPLAY=$(cat "$DIR/display.txt")
W=$(xdotool search --name "first.txt" | tail -1)
eval "$(xdotool getwindowgeometry --shell "$W")"
echo "target window $W at $X,$Y size ${WIDTH}x${HEIGHT}: $(xdotool getwindowname "$W")"
"$CLI" dragtest "$DIR/dropped file.txt" $((X + WIDTH / 2)) $((Y + HEIGHT / 2))
sleep 2
echo "window titles after the drop:"
xdotool search --name "." getwindowname %@ 2>/dev/null | sort -u | grep -v "^$" | head
"$STOP" taygete
