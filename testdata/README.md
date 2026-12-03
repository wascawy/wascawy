# Test data

Drawings made in Mischief 2.1.5 for testing, each with Mischief's own PNG
export where there is one (`layers.art` has two: `layers_hidden.png`, and
`layers_3.png` taken before a layer was hidden). `kurrawong_*.art` were
saved by Kurrawong.

Used by `cargo test` (parsing, round trips, CPU renders against the
exports), CTest's `--benchmark` runs and `apps/kurrawong/compare-samples.sh`.

Samples containing other people's pictures (the placed-image tests) stay
in the uncommitted `samples/` folder; the tests skip them when it's
missing.
