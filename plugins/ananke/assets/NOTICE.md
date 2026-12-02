# Bundled assets

- `fonts/Syne-ExtraBold.ttf` — Syne by Bonjour Monde and Lucas Descroix, SIL Open Font License 1.1
  (https://gitlab.com/bonjour-monde/fonderie/syne-typeface). A static instance (weight 800) of
  the variable font.
- `fonts/Geist-Regular.ttf`, `fonts/Geist-SemiBold.ttf`, `fonts/GeistMono-Medium.ttf` — Geist and
  Geist Mono by Vercel, SIL Open Font License 1.1 (https://github.com/vercel/geist-font). Static
  instances (weights 400, 600 and 500) of the variable fonts.

The Syne and Geist files (not Geist Mono, which has no kerning) carry an added `kern` table, written by the repository's `tools/kern.py` from the
fonts' own GPOS pair kerning: egui's text layout reads only that older table. Re-run the script
after replacing a font.

The licence texts are in `fonts/OFL-Syne.txt` and `fonts/OFL-Geist.txt`.
