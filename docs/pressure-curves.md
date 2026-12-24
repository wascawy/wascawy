# Pressure curve

A Preferences setting that reshapes pen pressure with a curve you edit
yourself, because the straight-line response gives too little width at
ordinary drawing pressure.

## Decisions

- **The curve is applied on input, before strokes are recorded.** Strokes
  store the mapped pressure, so files still open in Mischief and look the
  same there, replay is unchanged, and existing files and strokes are
  never altered. The curve is not stored in documents.
- **One curve per machine.** It is a global preference saved in
  QSettings, so the Mac (Pencil via Sidecar) and the Linux tablet
  (Wacom) each keep their own. Per pen on one machine could come later.
- **A curve editor that can only rise.** Control points can be dragged,
  and a monotone spline joins them. Flat stretches are allowed, for
  example reaching 1.0 at input 0.6.
- **Only real pen pressure is mapped:** tablet events, and pen input that
  arrives as mouse events with native macOS pressure. Plain mouse and
  touch (fixed 1.0) and brush preview buttons are not. Lines and
  polylines drawn with the pen carry the pen's pressure, so they use the
  mapped value, like freehand strokes.
- **The first sample's 20/255 is mapped too.** That value comes from
  macOS/Sidecar, not from Mischief (`re-notes.md`, "Sidecar input"), so
  it is treated like any other sample.
- **The default is a straight line**, so nothing changes until you edit
  the curve.

## The curve (Rust, `crates/engine/src/pressure.rs`)

- `PressureCurve::new(points: &[(f32, f32)])` normalises its input:
  - drops points that aren't finite and clamps the rest to 0..1;
  - sorts by x, and merges points closer than 0.01 in x;
  - the first point is at x = 0 and the last at x = 1 (added at y = 0
    and y = 1 if missing); only their y can change;
  - makes y non-decreasing (each y is at least the one before);
  - at most 8 points; with no points left, it is the straight line.
- Interpolation: Steffen's monotone cubic (1990). Its slopes are limited
  so the curve can't overshoot between points, which keeps it rising even
  where neighbouring points are level.
- `table() -> [f32; 1024]`: the curve sampled at the file's 10-bit
  pressure levels. `map(p)` interpolates linearly between table entries.
- Tests:
  - the default curve is the identity, to within 1e-6;
  - the output never decreases, checked for many random point sets from a
    fixed seed (no new dependency);
  - endpoints are honoured, flat stretches stay flat (saturating at 0.6
    gives 1.0 for every input above 0.6), and output stays within 0..1;
  - bad input (NaN, unsorted, duplicate x, one point, an empty list) gives
    a valid curve.

## Bridge (`crates/ffi`)

- `pressure_curve_table(points: &[f32]) -> Vec<f32>`: a free function
  (x, y pairs in, 1024 values out). The canvas uses it to map pressure,
  the editor to draw the curve. No change to `Editor` is needed, so a new
  editor (New, Open) needs nothing reapplied.

## Canvas (`apps/wascawy`)

- `DocCanvas` gains `Q_PROPERTY(QVariantList pressureCurve ...)`, a flat
  list of x, y values that notifies on `preferencesChanged`. Setting it
  rebuilds `m_pressureTable` (`std::vector<float>`, empty means the
  identity).
- `mapPressure(qreal)` looks up the table. It is called in
  `handleWindowTablet` before `pointer(...)` (`doccanvas_input.cpp`,
  ~296–303), and in `mousePressure` only when `macPenLookup` found a
  native pen sample. `pointer()` itself is unchanged.
- For the test pad: `Q_PROPERTY(qreal rawPressure ...)`, the last
  unmapped pen pressure (0 when the pen lifts), so the editor can show a
  live dot.

## Preferences UI

- Preferences has a sidebar of pages (Drawing, Pen, Interface), each
  with a button that resets only that page. The Pen page holds a new
  `PressureCurveEditor.qml`, 260 px, with the scribble pad beside it. A QML
  singleton, `PressureCurve` (`pressurecurve.h`), gives it the engine's
  valid points and curve samples, so it shows exactly what the canvas
  applies:
  - a square graph with grid lines, the straight line drawn faintly for
    comparison, and the curve drawn from the bridge table;
  - points: drag to move, limited to between their neighbours in x and
    their neighbours' y; endpoints move only vertically. Click or tap an
    empty spot to add a point (up to 8). Clicking or tapping a point
    selects it (shown filled); a "Remove point" button under the graph
    removes the selected point, and so do Delete and Backspace. The
    button is disabled for the endpoints and when nothing is selected.
    Double-clicking a point also removes it, as a shortcut. Points are
    never removed by dragging: dragging stops at the graph's edges, so
    a point pushed to full pressure along the top edge stays put;
  - presets: Linear, Soft, Light Touch, Firm. Linear is the reset, and
    the dialog's Defaults button picks it too. Light Touch (0.3 → 0.65,
    full from 0.75) suits measured pressures: about 0.25–0.30 in normal
    drawing, and hard presses of 0.78 (Wacom) and 1.0 (Sidecar);
  - a scribble pad beside it (`PressureTestPad.qml`) whose strokes'
    width follows the edited curve, with a dot on the curve for live
    pressure. It keeps the scribble (up to 4,000 samples) and redraws
    it when the curve changes, so one scribble shows each edit; Clear
    wipes it;
  - the settings scroll when the window is too short (Sidecar), with
    the title and the Defaults, Cancel and OK buttons always in view;
  - handles sized for touch (iPad, Android) as well as mouse and pen;
  - keys, with the graph focused: Space / Shift+Space select the next /
    previous point, the arrows move it 1 % (Shift: 10 %), Insert or +
    adds one after it, Delete or Backspace removes it.
- The whole dialog works from the keyboard. The dialog handles Tab
  itself: Qt's focus chain follows macOS's keyboard navigation setting,
  which by default reaches only text fields and lists. Tab stops are
  the sidebar, each row of choices (one stop; Left/Right/Home/End pick
  within it, like a radio group) and the curve graph, always; the
  buttons too where the system tabs to all controls (Linux; macOS with
  keyboard navigation on), else Space presses a focused button and
  Return is OK, Escape Cancel. Pages: Up/Down/Home/End in the sidebar,
  and from anywhere Control+Tab / Control+Shift+Tab (Ctrl on Linux),
  Cmd+} / Cmd+{ on macOS, Ctrl+PgDown / Ctrl+PgUp.
- `show()` / `accepted(...)` gain the curve. Cancel discards edits, and
  Reset Pen Settings resets to Linear. Edits apply on OK, like the other settings;
  the scribble pad previews them meanwhile.
- `Main.qml`: `prefs` gains `property string pressureCurve`, the
  points as JSON (e.g. `[0,0,0.3,0.65,1,1]`); "" is the straight line,
  and a damaged value counts as it. Parsed into `pressureCurvePoints`,
  which `canvas.pressureCurve` and the dialog's `show()` use; OK saves
  the editor's (valid) points.

### Risk to check first

Checked 2026-12-24: the dialog gets real pen pressure on both machines
through `PenPad` (`penpad.h`), a C++ item that reads input as the canvas
does (tablet events on Linux and mostly on macOS, the native fallback for
Sidecar's mouse events). QML pointer handlers alone would see pressure 1
on Sidecar.

The scribble pad needs pen pressure inside the dialog. On macOS with
Sidecar, pressure sometimes arrives only through the native NSEvent
fallback, and the window-level tablet handling in `DocCanvas` may
intercept events over the dialog. Before building the UI, test whether a
QML `PointHandler` in the dialog gets real pressure on Sidecar and on the
Linux Wacom. If it doesn't, make the pad a small C++ item that uses the
same `macPenLookup` path.

## i18n

New strings (heading, preset names, Reset, hints) with translator
comments; regenerate the `.ts` files and update `en_AU` (the CI `.ts`
check will fail otherwise).

## Tests

- Rust: the curve tests above.
- `tst_canvas.cpp`: with a non-identity curve, a synthetic tablet stroke
  stores the mapped pressure; a mouse stroke still stores 1.0; with the
  identity curve, the stored pressure is bit-identical to before.
- By hand on both machines: measure your natural pressure range on the
  pad, tune a curve, draw, save, and reopen in Wascawy (and in Mischief
  on the Mac). Old files look unchanged.

## Order of work (done, 2026-12-24)

1. Rust `PressureCurve` and its tests.
2. Bridge function and the canvas mapping, with `tst_canvas` tests.
3. The Sidecar/Wacom pressure check in a dialog (the risk above): both
   get real pressure through `PenPad`.
4. `PressureCurveEditor.qml`: graph, points, constraints, presets.
5. Scribble pad and live dot; Preferences in pages, with keyboard
   navigation and QML tests (`tests/qml`).
6. Preferences wiring, saving and resetting.
7. i18n (all new strings read the same in en_AU) and release notes
   (drafted in the pull request, for the next version's metainfo entry).

## Later, maybe

- A curve per pen, keyed by Qt's pointing-device ID.
- Separate curves for width and opacity (the per-brush sensitivity
  amounts already cover much of this).
- Exporting and importing curves.
