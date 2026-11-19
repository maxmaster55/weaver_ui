#!/bin/sh
# Re-record the README GIFs from the examples. Needs ImageMagick with
# rsvg-convert (librsvg) so `convert` can read SVG.
set -eu
cd "$(dirname "$0")/.."
frames=$(mktemp -d)
trap 'rm -rf "$frames"' EXIT

record() { # example, output prefix (frames are <prefix>-NNNN.svg)
  cargo run -q --release --example "$1" --features svg,motion -- "$frames/$1"
}
gif() { # example, prefix, output
  convert -delay 3 -loop 0 "$frames/$1/$2"-*.svg -layers Optimize "assets/$3"
  echo "assets/$3"
}

record dashboard && gif dashboard build build.gif && gif dashboard patch patch.gif
rsvg-convert -z 2 "$frames/dashboard/light.svg" -o assets/light.png && echo assets/light.png
record tasks && gif tasks tasks tasks.gif
record table && gif table table table.gif
record focus && gif focus focus focus.gif
record confirm && gif confirm confirm confirm.gif
record dialog && gif dialog dialog dialog.gif
record stream && gif stream stream stream.gif
record gallery && for screen in music weather signin system; do gif gallery "$screen" "$screen.gif"; done
record themes && for t in rune pixel; do rsvg-convert -z 2 "$frames/themes/$t.svg" -o "assets/$t.png" && echo "assets/$t.png"; done
record lesson && gif lesson channel lesson.gif && gif lesson wave wave.gif && gif lesson sort sort.gif && gif lesson quiz quiz.gif
