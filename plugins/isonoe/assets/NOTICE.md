# Bundled assets

- `Spectral-Regular.ttf`, `Spectral-Medium.ttf`, `Spectral-Italic.ttf`, `SpectralSC-Medium.ttf` —
  Spectral by Production Type, SIL Open Font License 1.1
  (https://github.com/productiontype/Spectral).

All four files carry an added `kern` table, written by the repository's `tools/kern.py` from the
fonts' own GPOS pair kerning: egui's text layout reads only that older table. Re-run the script
after replacing a font.
