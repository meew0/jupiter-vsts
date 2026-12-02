# Bundled assets

- `InstrumentSerif-Regular.ttf` — Instrument Serif by Rodrigo Fuenzalida and Jordan Egstad, SIL
  Open Font License 1.1 (https://github.com/Instrument/instrument-serif).
- `Nunito-Regular.ttf`, `Nunito-SemiBold.ttf` — Nunito by Vernon Adams, Cyreal and Jacques Le
  Bailly, SIL Open Font License 1.1 (https://github.com/googlefonts/nunito). Static instances
  (weights 400 and 600) of the variable font.

All three files carry an added `kern` table, written by the repository's `tools/kern.py` from the
fonts' own GPOS pair kerning: egui's text layout reads only that older table. Re-run the script after replacing
a font.

- `first-light.flac` — the sound a new instance starts with in layer A, made for Chaldene by its
  author and under the plugin's own licence.
