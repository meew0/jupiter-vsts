#!/bin/sh
# Starts a plugin's standalone build inside a hidden, nested KWin session so the GUI can be
# driven and screenshotted without touching the real desktop.
#
#   cargo build --release -p <plugin>
#   tools/uitest/start.sh <plugin> [path-to-binary]
#   python3 tools/uitest/ui.py <plugin> click 333 23 \; shot edit   -> $UITEST_DIR/edit.png
#   tools/uitest/stop.sh <plugin>
#
# <plugin> is the package name: ananke, chaldene, isonoe, kspace or taygete. State lives in
# $UITEST_DIR, by default /tmp/jupiter-uitest/<plugin>.
#
# Real pointer injection (xdotool) does not work in the nested session; ui.py sends
# synthetic X events straight to the plugin window instead.
[ -n "$1" ] || { echo "usage: $0 <plugin> [path-to-binary]" >&2; exit 2; }
PLUGIN=$1
HERE=$(dirname "$0")
DIR=${UITEST_DIR:-/tmp/jupiter-uitest/$PLUGIN}
BIN=${2:-$HERE/../../target/release/$PLUGIN}
[ -x "$BIN" ] || { echo "no standalone at $BIN: run cargo build --release -p $PLUGIN" >&2; exit 1; }
mkdir -p "$DIR"
"$HERE/stop.sh" "$PLUGIN"
sleep 1
rm -f "$DIR/display.txt"
cat > "$DIR/session.sh" <<EOS
#!/bin/sh
echo "\$DISPLAY" > "$DIR/display.txt"
exec "$(realpath "$BIN")" -b dummy > "$DIR/$PLUGIN.log" 2>&1
EOS
chmod +x "$DIR/session.sh"
(env -u WAYLAND_DISPLAY -u DISPLAY QT_QPA_PLATFORM=offscreen kwin_wayland --virtual --xwayland \
  --no-lockscreen --no-global-shortcuts --socket "wayland-$PLUGIN-uitest" --width 1700 --height 1040 \
  --exit-with-session "$DIR/session.sh" > "$DIR/kwin.log" 2>&1 &)
for i in $(seq 1 15); do
  sleep 1
  [ -s "$DIR/display.txt" ] && DISPLAY=$(cat "$DIR/display.txt") xdotool search --name "egui window" >/dev/null 2>&1 && break
done
sleep 2
echo "running on display $(cat "$DIR/display.txt"), files in $DIR"
