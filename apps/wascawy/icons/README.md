# Wascawy's icon

A currawong's head whose beak is a fountain-pen nib: gold on navy.

| File | Use |
|---|---|
| `wascawy.svg` | The full icon: Apple's grid (an 824 px rounded square centred on 1024) with the glyph filling ~80% of it. For macOS before 26 (`.icns`), Linux (`hicolor/scalable/apps`) and Windows (`.ico`). |
| `wascawy-background.svg` | Full-bleed navy, for platforms that mask the icon themselves. |
| `wascawy-foreground.svg` | The glyph on transparency, within Android's adaptive-icon safe zone (a circle of radius 313 on 1024, i.e. 66/108). For Android and Icon Composer (iOS, macOS 26). |
| `wascawy-monochrome.svg` | The gold parts as one colour, for Android themed icons and tinted modes. |

Generated from `wascawy.svg` by `make-icons.sh` (macOS only; it uses
macOS's own SVG renderer, `svg2png.swift`, and `iconutil`). They're
committed so other platforms can build without those tools:

| File | Use |
|---|---|
| `wascawy.icns` | The macOS bundle icon (`CFBundleIconFile`) |
| `wascawy.ico` | The Windows executable icon (`../wascawy.rc`) |
| `png/wascawy-*.png` | Qt's window icon on Linux and Windows, and the hicolor theme sizes installed on Linux |

On Linux, `cmake --install` puts the icon in the hicolor theme as
`app.wascawy.Wascawy`, next to `app.wascawy.Wascawy.desktop`.

The glyph's layers are groups named `silhouette` (gold), `dark` (black),
`feathers` (navy), `iris`, `light` (beak highlights), `white` (eye
highlight) and `nib-tip`, so they can be recoloured or edited in a vector
editor.

They were traced with potrace from a 896 × 1200 JPEG: each colour region
was blurred and upsampled 4× before tracing, to smooth out JPEG noise.
These SVGs are the masters now; edit them rather than tracing again.

At 16 px only the beak reads clearly; a simplified small variant (a
tighter crop, thicker outline, no feathers) would help there.
