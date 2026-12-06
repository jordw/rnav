// Build-time inputs of the rnav binary:
//
// - RNAV_RELEASE_STAMP, `rnav-rs-version:<tag>;` from RNAV_VERSION (set by
//   scripts/release-build), kept in the binary for scripts/release-check.
// - RNAV_VERSION_STRING, what `rnav version` prints: `rnav <RNAV_VERSION>`
//   in a release (Go's -X main.version), else what `go build` would stamp
//   from this git checkout (src/buildvcs.rs).
// - $OUT_DIR/embedded.rs: AGENTS.md and every help/*.md, include_str!'d from
//   the repo root, so the Rust binary embeds the very files Go's //go:embed
//   does (one copy of the text). The topic list is the directory's, sorted
//   as Go's sort.Strings sorts it.
#[path = "src/buildvcs.rs"]
#[allow(dead_code)]
mod buildvcs;

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-env-changed=RNAV_VERSION");
    println!("cargo:rerun-if-changed=src/buildvcs.rs");
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let manifest = Path::new(&manifest);
    let v = std::env::var("RNAV_VERSION").unwrap_or_default();
    assert!(!v.contains(';') && !v.contains('\n'), "RNAV_VERSION must not hold ';' or a newline");
    let stamp = if v.is_empty() { "dev" } else { &v };
    println!("cargo:rustc-env=RNAV_RELEASE_STAMP=rnav-rs-version:{stamp};");

    let version = buildvcs::version_string(&v, manifest);
    if v.is_empty() {
        for p in buildvcs::watch_paths(manifest) {
            println!("cargo:rerun-if-changed={p}");
        }
    }
    println!("cargo:rustc-env=RNAV_VERSION_STRING={version}");

    let root = manifest.join("../../..");
    let agents = root.join("AGENTS.md");
    let help = root.join("help");
    println!("cargo:rerun-if-changed={}", agents.display());
    println!("cargo:rerun-if-changed={}", help.display());
    let mut topics: Vec<String> = std::fs::read_dir(&help)
        .expect("read help/")
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| n.strip_suffix(".md").map(str::to_string))
        .collect();
    topics.sort();
    let mut src = format!("pub const AGENT_DOC: &str = include_str!({:?});\n", agents.display().to_string());
    src.push_str("pub const HELP_TOPICS: &[(&str, &str)] = &[\n");
    for t in &topics {
        let p = help.join(format!("{t}.md"));
        src.push_str(&format!("    ({t:?}, include_str!({:?})),\n", p.display().to_string()));
    }
    src.push_str("];\n");
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("embedded.rs");
    std::fs::write(out, src).unwrap();
}
