// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Reads .art files and writes them back out with Wascawy's writer, to
//! check that Mischief opens files we produce.
//!
//!   cargo run -p art-format --example art-rewrite -- OUT_DIR file.art [more.art ...]
//!
//! Each output keeps its name. The body is identical to the original's;
//! only the compression differs.

use std::path::{Path, PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((out_dir, inputs)) = args.split_first().filter(|(_, rest)| !rest.is_empty()) else {
        eprintln!("usage: art-rewrite OUT_DIR file.art [more.art ...]");
        std::process::exit(2);
    };
    let out_dir = PathBuf::from(out_dir);
    std::fs::create_dir_all(&out_dir)?;
    for input in inputs {
        let original = std::fs::read(input)?;
        let art = art_format::parse(&original)?;
        let written = art_format::write(&art);
        // Check our own output before writing it.
        if art_format::parse(&written)? != art {
            return Err(format!("{input}: rewritten file doesn't read back the same").into());
        }
        let name = Path::new(input).file_name().ok_or("bad input path")?;
        let out = out_dir.join(name);
        std::fs::write(&out, &written)?;
        println!("{} → {} ({} → {} bytes)", input, out.display(), original.len(), written.len());
    }
    Ok(())
}
