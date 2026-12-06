// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Times opening `.art` files: the whole parse, then decompressing and
//! parsing the body separately.
//!
//! `cargo run --release -p art-format --example art-time -- FILE...`
use std::time::Instant;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn main() {
    for path in std::env::args().skip(1) {
        let file = std::fs::read(&path).expect("read");
        let t = Instant::now();
        let art = art_format::parse(&file).expect("parse");
        let total = ms(t);
        let body = art_format::write_document(&art.document);
        let block = &file[file.len() - find_block_len(&file, body.len())..];
        let t = Instant::now();
        let out = art_format::decompress(block).expect("decompress");
        let unpack = ms(t);
        let t = Instant::now();
        art_format::parse_document(&out).expect("parse body");
        let doc = ms(t);
        println!(
            "{path}: {:.1} MB file, {:.1} MB body; parse {total:.1} ms (decompress {unpack:.1} ms, {:.0} MB/s; document {doc:.1} ms)",
            file.len() as f64 / 1e6,
            out.len() as f64 / 1e6,
            out.len() as f64 / 1e3 / unpack
        );
    }
}

/// The compressed block is the file's tail, preceded by its `u32` length.
fn find_block_len(file: &[u8], body_len: usize) -> usize {
    (8..file.len())
        .find(|&n| {
            let at = file.len() - n;
            at >= 4
                && u32::from_le_bytes(file[at - 4..at].try_into().unwrap()) as usize == n
                && u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize == body_len
        })
        .expect("compressed block")
}
