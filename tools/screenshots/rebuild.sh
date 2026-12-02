#!/bin/sh
# Rebuilds the screenshots the READMEs show, from the plugins as they are in the working tree.
#
#   tools/screenshots/rebuild.sh              every plugin
#   tools/screenshots/rebuild.sh ananke ...   only these (package names, as for tools/uitest)
#
# Each plugin's standalone is built, started in the hidden nested KWin session of tools/uitest,
# brought into the state its picture shows, and captured into plugins/<plugin>/docs/. The real
# desktop is not touched. Needs what tools/uitest needs (kwin_wayland, xdotool, python-xlib)
# and ImageMagick.
#
# What a picture shows is set by the plugin's function below: the environment the standalone
# starts with, then clicks at editor coordinates. If a control has moved, a click there needs
# moving too; look at the picture afterwards.
#
# Taygete shows your own sample library (~/.local/share/taygete), names of samples included;
# the other pictures depend on nothing outside the repository.
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
cd "$ROOT"

folder() { [ "$1" = kspace ] && echo k-space || echo "$1"; }
work() { echo "${UITEST_DIR:-/tmp/jupiter-uitest/$1}"; }
ui() { python3 tools/uitest/ui.py "$@"; }
# keep <plugin> <shot> [<file name>]: files a shot under the plugin's docs, without the
# timestamps that would make every run a change.
keep() {
  out="plugins/$(folder "$1")/docs/${3:-$2}.png"
  mkdir -p "$(dirname "$out")"
  magick "$(work "$1")/$2.png" -strip -define png:exclude-chunks=date,time "$out"
  echo "  $out"
}
# repeat <n> <ui commands>: the commands n times over, for ui.py.
repeat() { n=$1; shift; i=0; while [ "$i" -lt "$n" ]; do printf '%s ; ' "$*"; i=$((i + 1)); done; }

ananke() {
  # The built-in clicks, and a chord held for the resonator.
  ANANKE_TEST_SIGNAL=1 ANANKE_TEST_NOTES=45,52,57 tools/uitest/start.sh ananke
  # The second scene (Echo Train), seen over two seconds.
  ui ananke click 683 33 \; click 963 84 \; move 560 730 \; sleep 5 \; shot screenshot
  # Thirteen scenes on: Bar, the first stiff resonator.
  ui ananke $(repeat 13 click 683 33) move 560 730 \; sleep 5 \; shot resonator
  keep ananke screenshot
  keep ananke resonator
}

chaldene() {
  python3 tools/screenshots/samples.py "$(work chaldene)/samples"
  # The built-in sample stays in the first slot.
  CHALDENE_SAMPLES=":$(work chaldene)/samples/bowed.wav:$(work chaldene)/samples/mallets.wav" tools/uitest/start.sh chaldene
  # Time for the analysis and the layout, then Orbit.
  ui chaldene sleep 6 \; click 595 32 \; move 620 790 \; sleep 1 \; shot screenshot
  keep chaldene screenshot
}

isonoe() {
  ISONOE_TEST_SIGNAL=1 tools/uitest/start.sh isonoe
  # The third style (Glass).
  ui isonoe click 636 33 \; click 636 33 \; move 530 715 \; sleep 4 \; shot screenshot
  keep isonoe screenshot
}

kspace() {
  # KSPACE_DEMO is "tab sequence bore": the protocol tab with TSE, then the mixer with the cold head.
  KSPACE_DEMO="0 6 0" KSPACE_AUTOPLAY=1 tools/uitest/start.sh kspace
  ui kspace move 620 30 \; sleep 3 \; shot gui
  tools/uitest/stop.sh kspace
  KSPACE_DEMO="1 15 0" KSPACE_AUTOPLAY=1 tools/uitest/start.sh kspace
  ui kspace move 620 30 \; sleep 3 \; shot gui-coldhead
  keep kspace gui
  keep kspace gui-coldhead
}

taygete() {
  [ -s "${XDG_DATA_HOME:-$HOME/.local/share}/taygete/library.bin" ] || echo "  note: no scanned sample library, the chart will be empty" >&2
  tools/uitest/start.sh taygete
  # Two presets on (Boom Bap), and a sample picked on the chart so that its neighbours are listed.
  ui taygete sleep 3 \; click 838 42 \; click 838 42 \; click 920 400 \; move 700 925 \; sleep 1 \; shot screenshot
  ui taygete click 295 42 \; move 700 925 \; sleep 1 \; shot sound
  ui taygete click 360 42 \; move 700 925 \; sleep 1 \; shot beat
  keep taygete screenshot
  keep taygete sound
  keep taygete beat
}

[ $# -gt 0 ] || set -- ananke chaldene isonoe kspace taygete
for plugin in "$@"; do
  case "$plugin" in
    ananke | chaldene | isonoe | kspace | taygete) ;;
    *) echo "unknown plugin $plugin (ananke, chaldene, isonoe, kspace, taygete)" >&2; exit 2 ;;
  esac
done
cargo build --release $(for plugin in "$@"; do printf -- '-p %s ' "$plugin"; done)
for plugin in "$@"; do
  echo "$plugin"
  trap 'tools/uitest/stop.sh "$plugin"' EXIT
  "$plugin" > "$(mkdir -p "$(work "$plugin")" && echo "$(work "$plugin")/shots.log")" 2>&1 || { echo "  failed, see $(work "$plugin")/shots.log" >&2; exit 1; }
  grep '^  ' "$(work "$plugin")/shots.log" || true
  tools/uitest/stop.sh "$plugin"
  trap - EXIT
done
