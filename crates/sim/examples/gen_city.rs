//! Regenerate `crates/sim/scenes/city.toml` from the city
//! generator (seed 1). Run from anywhere:
//!   cargo run -p sim --example gen_city [-- <seed>]

use std::path::PathBuf;

fn main() {
    let seed: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let text = sim::citygen::generate_city_toml(seed);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scenes/city.toml");
    std::fs::write(&path, &text).expect("write city.toml");
    println!("wrote {} ({} bytes, seed {seed})", path.display(), text.len());
}
