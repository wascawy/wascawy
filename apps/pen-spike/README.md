# Pen input test app

Throwaway app to check pen input and drawing on each platform before the
real app is built. Qt 6 / QML window, C++ `QQuickRhiItem` canvas, Rust
`crates/pen-core` turning samples into stamps (Mischief's pencil spacing and
pressure formulas). The Rust side is reached through a plain C interface
here; the real app will use `cxx`.

## Build and run

```sh
# macOS (Homebrew Qt 6.12)
cmake -S apps/pen-spike -B target/pen-spike-build -DCMAKE_PREFIX_PATH=/opt/homebrew/opt/qt
cmake --build target/pen-spike-build -j 8
open target/pen-spike-build/pen-spike.app

# Linux: install Qt 6.8+ with Quick, ShaderTools and private headers
# (Fedora: qt6-qtbase-private-devel qt6-qtdeclarative-devel qt6-qtshadertools-devel), then
cmake -S apps/pen-spike -B target/pen-spike-build && cmake --build target/pen-spike-build -j
target/pen-spike-build/pen-spike
```

Options (environment variables):

- `PEN_SPIKE_LOG=/path/samples.csv` records every sample (time, source,
  position, pressure, tilt). The repo's `samples/` folder is gitignored and
  a good place for these, e.g. `PEN_SPIKE_LOG=samples/pen-log.csv`.
- `PEN_SPIKE_SELFTEST=/path/shot.png` draws a test stroke, saves a
  screenshot and quits. Used to check rendering without a pen.
- `PEN_SPIKE_REPLAY=/path/samples.csv` (with `PEN_SPIKE_SELFTEST`) replays
  a recorded log instead of the test stroke.
- `PEN_SPIKE_SMOOTHING=n` sets the starting smoothing passes (default 3;
  also a slider in the panel).
- `PEN_SPIKE_SCREEN=<number or part of name>` opens on that display, e.g.
  `PEN_SPIKE_SCREEN=sidecar`. The app prints the display list.

## What to record on each device

The panel shows live counts. Draw a few slow and fast strokes, then note:

| Line | Question it answers |
|---|---|
| device | Is the pen seen as a stylus? |
| window tablet events | Raw pen samples per second reaching the app |
| item tablet events | Do they reach the canvas as tablet events? Same rate as window? |
| mouse events | Non-zero while drawing with the pen means tablet events were lost and turned into mouse events |
| QML PointHandler | Does the QML path see pen pressure, and at what rate? |
| pressure range / distinct values | Real pressure, or just 0/1? |
| tilt | Is tilt reported? |
| input to render | Time from the latest sample to the frame that drew it (excludes display and, on Sidecar, streaming) |

For felt latency, a slow-motion phone video of the pen tip and the line is
the honest measure.

## Findings

**macOS 27 + Apple Pencil via Sidecar, Qt 6.12.1 (2026-12-02):**

1. macOS sends Sidecar Pencil input as mouse events flagged as pen input
   (`NSEventSubtypeTabletPoint`) with real pressure and tilt, plus tablet
   proximity events when the Pencil approaches.
2. Qt turns them into `QTabletEvent`s only after it has seen a proximity
   event for the device. In the first run (Pencil probably already near the
   screen at launch) Qt produced none and delivered plain mouse events with
   pressure 1.0, with no message (Qt's tablet logging is off by default).
3. Even when Qt does create tablet events, **Qt Quick delivers them to
   pointer handlers, not to items**: `QQuickItem::event()` got none, a QML
   `PointHandler` saw them (device type 16 = stylus, with pressure), and
   the item received synthesized mouse events without pressure.
4. Reading pressure and tilt from the native events (`macpen.mm`, an
   `NSEvent` local monitor matched to Qt mouse events by timestamp) works:
   705 of 705 mouse events matched, pressure 0..0.54 with 123 distinct
   values, tilt reported.

5. Retests with the window-level tablet path: Pencil hovering near the
   screen at launch, and Pencil touching at launch (then lifted and
   pressed again), both delivered proper tablet events. The "no tablet
   events" case from the first run hasn't recurred; its trigger is unknown.
   A pen already touching at launch draws nothing until it is lifted,
   because macOS sends a drag to the window that got the press.

**Resulting design:** the canvas takes `QTabletEvent`s at the window (event
filter, consumed so no mouse events are synthesized) and, on macOS, falls
back to native pressure for pen input that arrives as mouse events. The real
app needs this as a small pen-input layer rather than relying on item
events.

**Linux tablet:** not tested yet.
