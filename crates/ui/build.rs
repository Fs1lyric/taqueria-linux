//! Embeds everything under `assets/{fonts,icons} (emoji: one pack, see emoji.rs)` into a static table.
use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../assets");
    let mut out = String::from("pub static ASSETS: &[(&str, &[u8])] = &[\n");
    for dir in ["fonts", "icons"] {
        let path = root.join(dir);
        println!("cargo:rerun-if-changed={}", path.display());
        let mut files: Vec<_> = fs::read_dir(&path).unwrap().flatten().map(|e| e.path()).collect();
        files.sort();
        for f in files {
            let ext = f.extension().and_then(|e| e.to_str()).unwrap_or("");
            if !matches!(ext, "ttf" | "svg" | "png") {
                continue;
            }
            let name = f.file_name().unwrap().to_str().unwrap();
            let abs = f.canonicalize().unwrap();
            writeln!(out, "    (\"{dir}/{name}\", include_bytes!(r\"{}\")),", abs.display()).unwrap();
        }
    }
    out.push_str("];\n");
    fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join("assets_table.rs"), out).unwrap();
}
