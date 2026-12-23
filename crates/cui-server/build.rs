//! rust-embed needs `web/out` to exist at compile time. Create a placeholder when the web UI
//! hasn't been built yet so `cargo check`/`cargo test` work on a fresh checkout.
fn main() {
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/out");
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        let page = std::fs::read_to_string(out.join("index.html"))
            .expect("Run make web before a release build");
        assert!(
            out.join("_next/static").is_dir() && page.contains("_next/static/"),
            "Incomplete web export. Run make web."
        );
    }
    if !out.join("index.html").exists() {
        std::fs::create_dir_all(&out).expect("create web/out");
        std::fs::write(
            out.join("index.html"),
            "<!doctype html><meta charset=utf-8><title>ExUI</title><p>The web UI isn't built yet. Run <code>make web</code>.</p>",
        )
        .expect("write placeholder");
    }
    println!("cargo:rerun-if-changed=../../web/out");
}
