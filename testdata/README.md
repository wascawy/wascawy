# Test data

Drawings made in Mischief 2.1.5 for testing, each with Mischief's own PNG
export where there is one (`layers.art` has two: `layers_hidden.png`, and
`layers_3.png` taken before a layer was hidden). `wascawy_*.art` were
saved by Wascawy. `pen_layer_switch.png` is exported at half the canvas
resolution (Mischief recorded its strokes in Retina pixels), so it is
compared at half scale and isn't in `compare-samples.sh`.

Used by `cargo test` (parsing, round trips, CPU renders against the
exports), CTest's `--benchmark` runs and `apps/wascawy/compare-samples.sh`.

Samples containing other people's pictures (the placed-image tests) or
Mischief's own artwork stay in the uncommitted `samples/` folder; the
tests skip them when it's missing. `paper_texture` is one: Mischief draws
its paper from its own `Resources/Paper` images (it ignores the copy saved
in the file and can't import other paper), so any Mischief export on
textured paper shows Mischief's artwork.
