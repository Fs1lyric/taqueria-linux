//! Debug aid: what the self-updater sees on GitHub right now (no install).
//!
//!     cargo run --release -p net --example update_probe
fn main() {
    let body = net::cdn::get_github("https://api.github.com/repos/3otxe/taqueria/releases/latest", 1 << 20).expect("release info");
    let v: serde_json::Value = serde_json::from_slice(&body).expect("json");
    let r = net::update::parse_latest(&v).expect("a release with a verifiable setup");
    println!("latest {} (this build {}, newer: {})", r.version, env!("CARGO_PKG_VERSION"), net::update::newer(&r.version, env!("CARGO_PKG_VERSION")));
    let path = net::update::download(&r).expect("download + checksum");
    println!("downloaded and verified: {}", path.display());
}
