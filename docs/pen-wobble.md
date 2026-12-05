# Pen wobble on AES pens

Slow strokes drawn with the pen on a Dell Latitude 7210 2-in-1 (HP pen,
seen as `Wacom HID 48CD Pen stylus`) wobble visibly, mostly on diagonals.
Krita shows the same wobble, and so does Mischief (run in Wine), so it is
not a Wascawy bug. Parked for now; this page records what was measured
and what would fix it.

## Cause

Wacom AES and similar active pens (the kind built into 2-in-1 laptops) find
the pen from a grid of sensor wires in the screen. The reported position
snakes slightly between the wires, and a diagonal crosses them at an angle,
so slow diagonal lines come out wavy. This is a known, general AES effect;
vendors' only advice is to draw faster
([Acer](https://community.acer.com/en/kb/articles/13808-lines-may-appear-jittery-or-wobbly-when-drawing-slowly-with-an-aes-stylus);
HP forum reports on
[X360 1040 G5](https://h30434.www3.hp.com/t5/Notebook-Hardware-and-Upgrade-Questions/Wobbly-diagonal-lines-with-X360-1040-G5-and-digitizer-HP/td-p/8081882)
and [Envy x360](https://h30434.www3.hp.com/t5/Notebook-Video-Display-and-Touch/Horrible-pen-jitter-on-Envy-x360-13-ag0xxx/m-p/7465048)).
On Linux the old X11 Wacom driver averaged positions; libinput added its own
smoothing in 2017 after
[bug 99961](https://bugs.freedesktop.org/show_bug.cgi?id=99961), but
[similar reports](https://gitlab.freedesktop.org/libinput/libinput/issues/128)
continued. Nothing specific to the 7210 was found.

## Measurements (2026-12-03)

Linux (Bluefin, Wayland), Qt 6.11.2, pen-spike with `PEN_SPIKE_LOG`. Pen-spike
logs raw positions, before any of our smoothing. Lines were drawn along a
ruler; each was fitted with a straight line (after removing any gentle bow)
and the sideways offset analysed for repeating waves.

| Line | Speed | RMS off the line | Peak-to-peak | Strongest wave |
|---|---|---|---|---|
| Horizontal, slow | 105 px/s | 0.32 px | 1.6 px | 0.24 px every 24 px |
| Vertical, slow | 79 px/s | 0.25 px | 0.9 px | 0.33 px, long (likely the hand) |
| **Diagonal, slow** | 76 px/s | **1.04 px** | **5.5 px** | **0.89 px every 35 px** |
| Diagonal, fast | 329 px/s | 0.95 px | 3.6 px | 0.5 px every 38–48 px |

- The wobble is a regular wave on diagonals, about every 35 px (about
  4.7 mm at this screen's ~7.4 px/mm, assuming 100% scaling): consistent
  with the sensor grid spacing, though the 7210's actual pitch wasn't found.
- Drawing faster reduces it.
- It is not a sampling problem: about 236–258 samples/s with steady timing,
  sample-to-sample noise around 0.1 px (under 1 px at worst), positions in
  steps of 0.06–0.15 px. Freehand strokes showed the same small noise.
- The diagonals were drawn very lightly (pressure ≤ 0.13); whether pressure
  affects the wobble wasn't tested.

## Our smoothing doesn't remove it

pen-core's smoothing (Mischief's `CurveFitPointList`, see
[re-notes.md](re-notes.md); Wascawy uses 4 passes by default, as Mischief does) averages each point
with its neighbours, so its reach depends on sample spacing. On a slow
diagonal samples are about 0.3 px apart, and even 8 passes average over
about half a pixel. Replaying the ruler log through `pen_core::fit::process`:

| Smoothing passes | Slow diagonal: 35 px wave | Slow diagonal peak-to-peak | Fast diagonal peak-to-peak |
|---|---|---|---|
| Raw input | 0.89 px | 5.5 px | 3.6 px |
| 0 (curve fit only) | 0.89 px | 5.5 px | 2.8 px |
| 3 (Wascawy default) | 0.89 px | 5.2 px | 2.3 px |
| 8 (pen-spike maximum) | 0.88 px | 5.1 px | 2.0 px |
| 32 | 0.84 px | 4.9 px | 1.2 px |
| 128 | 0.71 px | 4.2 px | 0.8 px |

This also explains why the wobble shows most on slow strokes: fast strokes
have wider sample spacing, so the same passes reach further.

## What would fix it

Smoothing over a fixed distance along the stroke (a Gaussian over arc
length) instead of a fixed number of samples, tested on the same log:

| Width (σ) | Slow diagonal peak-to-peak | 35 px wave | Fast diagonal peak-to-peak |
|---|---|---|---|
| 4 px | 4.2 px | 0.72 px | 2.3 px |
| 8 px | 3.0 px | below the other waves | 1.5 px |
| 12 px | 2.1 px | gone (0.40 px of slow drift left) | 1.1 px |

At 8–12 px the slow diagonal is about as clean as the raw horizontal and
vertical lines, independent of drawing speed. Costs and design notes:

- Corners round off by about σ; restart the averaging at the corners
  pen-core already detects.
- The averaging needs points ahead, so the last 2–3 σ of a live stroke
  (25–35 px at 12 px) is provisional until the pen moves on (as Krita's
  stabiliser behaves).
- The smoothed points are what gets saved to `.art`, so strokes would be
  smoother than Mischief makes them. Keep Mischief's passes and add this as
  a separate setting (off or low by default), measured in screen pixels so
  it behaves the same at any zoom.

## Related: slow first stroke

In 2 of 3 pen-spike launches on Linux, the first stroke arrived at about
130–140 samples/s (the rest at about 236–258), once also with tilt stuck at
0,0. Trigger unknown; possibly whether the pen was in range at launch. See
the Linux findings in [apps/pen-spike/README.md](../apps/pen-spike/README.md).

## Reproducing

1. `PEN_SPIKE_LOG=samples/pen-ruler.csv target/pen-spike-build/pen-spike`,
   then draw slow horizontal, vertical and diagonal lines along a ruler,
   and a fast diagonal.
2. For each stroke, fit a straight line (total least squares), take the
   perpendicular offsets, remove a quadratic bow, trim 5% at each end,
   resample every 0.5 px along the line and take a DFT for wavelengths of
   2–200 px.
3. For the smoothing comparison, feed each stroke's samples to
   `pen_core::fit::process(&raw, passes)` and measure the output the same
   way.

The analysis scripts were one-off and aren't in the repo.
