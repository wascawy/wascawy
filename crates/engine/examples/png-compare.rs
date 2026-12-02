//! Compares two same-sized PNGs (e.g. a GPU export against Mischief's).
//!
//!   cargo run --release -p kurrawong-engine --example png-compare -- ours.png reference.png [diff.png]

use kurrawong_engine::compare::{heatmap, stats};
use kurrawong_engine::image::Image;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(a), Some(b)) = (args.first(), args.get(1)) else {
        eprintln!("usage: png-compare ours.png reference.png [diff.png]");
        std::process::exit(2);
    };
    let (ours, reference) = (Image::load_png(a.as_ref())?, Image::load_png(b.as_ref())?);
    if (ours.width, ours.height) != (reference.width, reference.height) {
        return Err(format!("sizes differ: {}x{} vs {}x{}", ours.width, ours.height, reference.width, reference.height).into());
    }
    println!("{}", stats(&ours, &reference, (0, 0, ours.width, ours.height)));
    if let Some(out) = args.get(2) {
        heatmap(&ours, &reference).save_png(out.as_ref())?;
    }
    Ok(())
}
