#!/bin/sh
# Starts (or with "stop", ends) a hidden nested KWin session for reopen-test and prints its DISPLAY.
#   DISPLAY=$(tools/reopen-test/session.sh [scratch-dir]) target/release/reopen-test <plugin.clap>
NAME=wayland-baseview-reopen-test
if [ "$1" = stop ]; then pkill -f "socket $NAME" 2>/dev/null; exit 0; fi
DIR=${1:-/tmp/baseview-reopen-test}
mkdir -p "$DIR"
pkill -f "socket $NAME" 2>/dev/null && sleep 1
rm -f "$DIR/display.txt"
printf '#!/bin/sh\necho "$DISPLAY" > "%s/display.txt"\nexec sleep 100000\n' "$DIR" > "$DIR/inner.sh"
chmod +x "$DIR/inner.sh"
(env -u WAYLAND_DISPLAY -u DISPLAY QT_QPA_PLATFORM=offscreen kwin_wayland --virtual --xwayland \
  --no-lockscreen --no-global-shortcuts --socket $NAME --width 1700 --height 1040 \
  --exit-with-session "$DIR/inner.sh" > "$DIR/kwin.log" 2>&1 &)
for i in $(seq 1 15); do sleep 1; [ -s "$DIR/display.txt" ] && break; done
cat "$DIR/display.txt"
