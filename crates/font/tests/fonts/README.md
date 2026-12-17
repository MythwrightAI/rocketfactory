# Real fonts the font reader's tests read

Six fonts, committed as test data so the reader is held to real files from its first commit and no test depends on
the fonts a machine has. Five came from the tests of the owner's earlier project Argo, without its history, on the
owner's word (2026-12-16, card rocketfactory-92). Each licence is the file beside its font. None of them ships: they
are read by `tests/font` and two of them by `tests/fuzz` as seeds.

| Font | Licence, beside it | Where it comes from | SHA-256 |
|---|---|---|---|
| `LiberationSans-Regular.ttf` | SIL Open Font Licence 1.1, `LIBERATION-LICENSE.txt` | Debian's `fonts-liberation` package | `bade59d822652f76e6941aa87b40a87c13d1cc70db98ededb5011127efafd1d3` |
| `Ubuntu[wdth,wght].ttf` | Ubuntu Font Licence 1.0, `Ubuntu-LICENCE.txt` | Unmodified variable face from `fonts-ubuntu`, approved by the owner for variation tests on 2026-12-16 (card rocketfactory-92) | `28c4c189a44803b1986fd16074187034dc6d94ad35f5e87de13dd0e786b70b73` |
| `Tuffy.ttf` | Public domain, `TUFFY-LICENSE.txt` | the test fonts of fontdb 0.23.0 | `b97cd5005278b24aabb69b8b6ead98860955599558f6e8119483b575a5fdce98` |
| `NotoSansArabic-Regular.ttf` | SIL Open Font Licence 1.1, `NotoSansArabic-OFL.txt` | Noto Sans Arabic 2.013, unhinted, from the notofonts release `NotoSansArabic-v2.013` | `bd86ca02f087d7f3c3788ba458fb6b73744c7639ed276b8d870dba6def6c40d0` |
| `NotoSansDevanagari-Regular.ttf` | SIL Open Font Licence 1.1, `NotoSansDevanagari-OFL.txt` | Noto Sans Devanagari 2.007, unhinted, from the notofonts release `NotoSansDevanagari-v2.007` | `9c7d935139ea6a1e6ad9dbac4f6d27ece1e04bca8123c8888d00a0f9df4724cd` |
| `NotoSansJP-Regular.otf` | SIL Open Font Licence 1.1, `NotoSansJP-OFL.txt` | Noto Sans JP 2.004, the subset OTF of Noto Sans CJK release `Sans2.004` | `dff723ba59d57d136764a04b9b2d03205544f7cd785a711442d6d2d085ac5073` |

What the tests hold each to was read from the files apart from this crate (the directory, `head`, `maxp` and `hhea`
by their places in the format), and for the three Noto fonts it agrees with their releases' own notes:

| Font | Bytes | Tables | Units per em | Glyphs | `hhea` ascender, descender, gap | Advances of their own | `OS/2` says use its own line | `post` |
|---|---|---|---|---|---|---|---|---|
| Liberation Sans | 410,820 | 19 | 2,048 | 2,620 | 1,854, -434, 67 | 2,620 | no | 2.0 |
| Tuffy | 172,324 | 17 | 2,048 | 1,502 | 1,950, -505, 0 | 1,499 | yes: 1,597, -505, 0 | 2.0 |
| Noto Sans Arabic | 142,140 | 13 | 1,000 | 1,399 | 1,374, -738, 0 | 1,399 | yes: 1,374, -738, 0 | 2.0 |
| Noto Sans Devanagari | 184,228 | 13 | 1,000 | 845 | 896, -408, 0 | 843 | yes: 896, -408, 0 | 2.0 |
| Noto Sans JP | 4,533,028 | 17 | 1,000 | 17,936 | 1,160, -288, 0 | 17,936 | no | 3.0 |

Every glyph of the five was also drawn apart from this crate, by another open-source reader, unscaled and unhinted, and
compared with what `Font::outline` draws, after dropping lines of no length and the line back to a contour's start that
a close implies. All 24,302 glyphs agree to within that reader's rounding to whole units: 20,113 exactly, 4,187 within
half a unit and 2 within one, where it rounds a point halfway between two off the curve, or a scaled component's
points, and this crate keeps them in 16.16. A test pins a hash of what is drawn, natively and in WebAssembly, so a
change to any glyph is seen.
