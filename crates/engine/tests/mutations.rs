// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Opens damaged copies of the sample files and edits them: nothing may
//! panic (through the app's bridge a panic aborts) or hang. A stable-Rust
//! stand-in for fuzzing the parser and editor (code review), deterministic
//! so CI runs it on every change.
//!
//! Most mutations go to the decompressed document, where they reach the
//! parser and editor; some go to the compressed file, for the
//! decompressor. Values that tend to break things (zero, huge counts,
//! out-of-range indices, NaN and infinite floats) are favoured.
//!
//!   MUTATIONS=300 nice cargo test --release -p wascawy-engine --test mutations
//!
//! runs more per sample. Memory is capped (see `Capped`): a damaged file
//! that asks for too much aborts the test instead of swamping the machine,
//! and `mutations-case.txt` in Cargo's temporary folder names the file and
//! run it was on. `MUTATION_CASE="paper_colour.art 274"` runs just that
//! case, and a refused allocation prints a backtrace first.

use std::alloc::{GlobalAlloc, Layout, System};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use pen_core::Sample;
use wascawy_engine::affine::Affine;
use wascawy_engine::editor::Editor;
use wascawy_engine::render::{RenderOptions, render};
use wascawy_engine::replay::replay;

/// The system allocator, refusing to have more than `LIMIT` bytes in use:
/// past it an allocation fails, and Rust aborts with its size.
struct Capped;

const LIMIT: usize = 512 << 20;
static IN_USE: AtomicUsize = AtomicUsize::new(0);
/// Set while reporting a refused allocation (which allocates itself).
static REPORTING: AtomicBool = AtomicBool::new(false);

impl Capped {
    fn reserve(size: usize) -> bool {
        if IN_USE.fetch_add(size, Ordering::Relaxed) + size > LIMIT && !REPORTING.load(Ordering::Relaxed) {
            IN_USE.fetch_sub(size, Ordering::Relaxed);
            if std::env::var_os("MUTATION_CASE").is_some() && !REPORTING.swap(true, Ordering::Relaxed) {
                eprintln!("refused {size} bytes at:\n{}", std::backtrace::Backtrace::force_capture());
            }
            return false;
        }
        true
    }
}

unsafe impl GlobalAlloc for Capped {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !Self::reserve(layout.size()) {
            return std::ptr::null_mut();
        }
        let p = unsafe { System.alloc(layout) };
        if p.is_null() {
            IN_USE.fetch_sub(layout.size(), Ordering::Relaxed);
        }
        p
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if !Self::reserve(layout.size()) {
            return std::ptr::null_mut();
        }
        let p = unsafe { System.alloc_zeroed(layout) };
        if p.is_null() {
            IN_USE.fetch_sub(layout.size(), Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        IN_USE.fetch_sub(layout.size(), Ordering::Relaxed);
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let old = layout.size();
        if new_size > old && !Self::reserve(new_size - old) {
            return std::ptr::null_mut();
        }
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if p.is_null() {
            if new_size > old {
                IN_USE.fetch_sub(new_size - old, Ordering::Relaxed);
            }
        } else if new_size < old {
            IN_USE.fetch_sub(old - new_size, Ordering::Relaxed);
        }
        p
    }
}

#[global_allocator]
static ALLOCATOR: Capped = Capped;

/// xorshift64*: small, deterministic, good enough to pick mutations.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const WORDS: [u32; 12] = [
    0,
    1,
    2,
    7,
    0xff,
    0xffff,
    0x7fff_ffff,
    0xffff_ffff,
    0x7fc0_0000, // NaN
    0x7f80_0000, // infinity
    0xff80_0000, // -infinity
    0x7149_f2ca, // 1e30
];

/// Changes a few bytes or little-endian words of `data`.
fn mutate(data: &mut [u8], rng: &mut Rng) {
    if data.len() < 4 {
        return;
    }
    for _ in 0..1 + rng.below(4) {
        let at = rng.below(data.len() - 3);
        match rng.below(3) {
            0 => data[at] = rng.next() as u8,
            1 => data[at] ^= 1 << rng.below(8),
            _ => data[at..at + 4].copy_from_slice(&WORDS[rng.below(WORDS.len())].to_le_bytes()),
        }
    }
}

/// Opens `bytes` and runs most editing commands on it.
fn exercise(bytes: &[u8]) {
    let Ok(mut e) = Editor::from_bytes(bytes) else { return };
    let view = Affine::IDENTITY;
    let sample = |x: f32, y: f32| Sample { x, y, pressure: 0.8 };
    let rect = [40.0, 40.0, 200.0, 150.0];
    e.begin_stroke(&view, sample(50.0, 60.0));
    e.add_sample(sample(150.0, 90.0));
    e.end_stroke();
    let _ = e.copy_selection(&view, rect);
    let _ = e.paste(&view, (60.0, 60.0));
    if e.begin_selection_transform(&view, rect) {
        e.set_selection_transform(&Affine { tx: 15.0, ty: -10.0, ..Affine::IDENTITY }, 1.0);
        e.end_selection_transform();
    }
    let _ = e.selection_document(&view, rect);
    let layers = e.layer_order().to_vec();
    if let Some(&top) = layers.last() {
        e.set_active_layer(top);
        let _ = e.move_layer(top, false);
        let _ = e.merge_active_layer_down();
        let _ = e.transform_active_layer(&view, &Affine { a: 1.2, d: 1.2, ..Affine::IDENTITY }, 1.2);
    }
    e.add_layer();
    let _ = e.delete_active_layer();
    let _ = e.clear_canvas();
    let _ = e.content_bounds(&view);
    let _ = e.layer_signatures();
    while e.undo() {}
    while e.redo() {}
    let saved = e.to_bytes(&view);
    let doc = art_format::parse(&saved).expect("Wascawy's own file parses").document;
    let _ = render(&doc, &replay(&doc), 48, 32, RenderOptions::default());
}

#[test]
fn damaged_files_open_and_edit_without_panicking() {
    let runs: usize = std::env::var("MUTATIONS").ok().and_then(|n| n.parse().ok()).unwrap_or(40);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
    // Big samples are mostly an embedded image, where mutations find
    // little and each run is slow.
    files.retain(|p| p.extension().is_some_and(|x| x == "art") && std::fs::metadata(p).is_ok_and(|m| m.len() < 64 << 10));
    files.sort();
    assert!(!files.is_empty());
    let case_log = Path::new(env!("CARGO_TARGET_TMPDIR")).join("mutations-case.txt");
    let only = std::env::var("MUTATION_CASE").ok();
    let mut failures = Vec::new();
    for path in &files {
        let original = std::fs::read(path).unwrap();
        let art = art_format::parse(&original).unwrap();
        let body = art_format::write_document(&art.document);
        for run in 0..runs {
            let seed = (run as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ original.len() as u64;
            let mut rng = Rng(seed);
            let bytes = if rng.below(8) == 0 {
                let mut raw = original.clone();
                mutate(&mut raw, &mut rng);
                raw
            } else {
                let mut damaged = body.clone();
                mutate(&mut damaged, &mut rng);
                let Ok(document) = art_format::parse_document(&damaged) else { continue };
                art_format::write(&art_format::ArtFile { document, ..art.clone() })
            };
            let name = path.file_name().unwrap().to_string_lossy();
            if only.as_ref().is_some_and(|case| *case != format!("{name} {run}")) {
                continue;
            }
            std::fs::write(&case_log, format!("{name} run {run}\n")).unwrap();
            if let Err(panic) = catch_unwind(AssertUnwindSafe(|| exercise(&bytes))) {
                let why = panic.downcast_ref::<&str>().map(|s| s.to_string()).or(panic.downcast_ref::<String>().cloned());
                failures.push(format!("{name} run {run}: {}", why.unwrap_or_default()));
            }
        }
    }
    assert!(failures.is_empty(), "{} panics:\n{}", failures.len(), failures.join("\n"));
}
