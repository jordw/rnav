// Embeds the release tag (RNAV_VERSION, set by scripts/release-build) so the
// release check can tell that this binary and the rnav-go beside it were
// built for the same tag. `rnav version` itself is answered by rnav-go.
fn main() {
    println!("cargo:rerun-if-env-changed=RNAV_VERSION");
    let v = std::env::var("RNAV_VERSION").unwrap_or_default();
    let v = if v.is_empty() { "dev".to_string() } else { v };
    assert!(!v.contains(';') && !v.contains('\n'), "RNAV_VERSION must not hold ';' or a newline");
    println!("cargo:rustc-env=RNAV_RELEASE_STAMP=rnav-rs-version:{v};");
}
