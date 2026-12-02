# Bundled assets

- `Inter.ttf` — the Inter typeface by Rasmus Andersson, licensed under the SIL Open Font
  License 1.1 (https://github.com/rsms/inter, https://openfontlicense.org). It carries an added `kern` table,
  written by the repository's `tools/kern.py` from the font's own GPOS pair kerning: egui's text
  layout reads only that older table. Re-run the script after replacing the font.
- `PlexMono.ttf` — IBM Plex Mono Medium by IBM, licensed under the SIL Open Font License 1.1
  (https://github.com/IBM/plex). Used for the displays.
- `bitwig_drum_machine_template.bin` — a Drum Machine preset saved from Bitwig Studio 6.1 with
  eight default Samplers, stripped of its samples and of personal details by
  `tools/bwpreset/make_template.py`. Taygete patches it to write kit presets.
- `bitwig_eq2_device.bin` — an EQ-2 device (low cut + high cut) cut out of a preset saved from
  Bitwig Studio 6.1 by `tools/bwpreset/extract_device.py`.
