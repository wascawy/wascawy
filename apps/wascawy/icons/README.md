# Wascawy's icon

A kookaburra's head whose beak is a fountain-pen nib: gold, brown and cream
on navy.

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
| `../android/res/` | Android's adaptive launcher icon: the foreground and monochrome SVGs as vector drawables, the background colour (`svg2vector.py`, which runs anywhere: `python3 svg2vector.py ../android/res`) |
| `../ios/Assets.xcassets/AppIcon.appiconset/AppIcon.png` | The iOS/iPadOS icon: 1024 px, square and opaque (iPadOS rounds it), the macOS tile's background filling the square |

On Linux, `cmake --install` puts the icon in the hicolor theme as
`io.github.wascawy.Wascawy`, next to `io.github.wascawy.Wascawy.desktop`.

The glyph's layers are groups named `silhouette` (gold, the whole bird),
`outline` (dark brown, everything inside the gold border), then the fills
`brown`, `gold`, `cream` and `shade` drawn on it, so they can be recoloured
or edited in a vector editor. Each fill extends a few pixels under the
fills drawn after it, so neighbouring fills meet without seams.

They were traced with potrace from a 2048 × 2048 JPEG: each pixel was
assigned the nearest of the design's colours, the colour regions were
smoothed (blur, then majority), and each layer traced separately. The
design's rounded square maps onto Apple's 824 px grid; the foreground is
scaled so the whole bird fits Android's safe circle. These SVGs are the
masters now; edit them rather than tracing again.

At 16 px only the beak reads clearly; a simplified small variant (a
tighter crop, thicker outline, fewer feather spikes) would help there.
