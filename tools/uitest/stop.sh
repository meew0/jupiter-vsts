#!/bin/sh
# Stops the nested test session started by start.sh. The pattern only matches the dedicated
# test socket name, never the real desktop compositor.
#   tools/uitest/stop.sh <plugin>
[ -n "$1" ] || { echo "usage: $0 <plugin>" >&2; exit 2; }
pkill -f "socket wayland-$1-uitest" 2>/dev/null
true
