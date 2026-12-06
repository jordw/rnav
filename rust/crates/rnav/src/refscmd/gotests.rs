//! Port of internal/refs/refs_test.go TestFind_SkipsIgnoredAndBinary (the
//! rest of that file is in crates/refs/tests/gotests_classify.rs; see
//! rust/GO-TESTS-index-E.md).
use super::*;

/// Build output that git ignores (a nested .gitignore) or that is binary is
/// never a rename candidate: renaming bytes inside a .dll corrupts it.
#[test]
fn find_skips_ignored_and_binary() {
    let scratch = std::env::temp_dir().join(format!("rnav-refs-find-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let root = scratch.join("repo");
    let write = |rel: &str, body: &[u8]| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    };
    write(".gitignore", b"*.tmp\n");
    write("fixtures/.gitignore", b"**/bin/\n");
    write("fixtures/demo/Vec.cs", b"int Magnitude() => 1;\n");
    write("fixtures/demo/bin/Demo.dll", b"MZ\x00\x00 Magnitude \x00");
    write("assets/blob.dat", b"\x00\x01 Magnitude \x02");

    // rnav's data dir (walk cache, no index) outside the tree, as ~/.rnav is
    let rnav_dir = scratch.join("rnav-data");
    let hits = find(root.to_str().unwrap(), &rnav_dir, b"Magnitude", &|_| true);
    let got: Vec<&str> = hits.iter().map(|h| h.rel.as_str()).collect();
    let _ = std::fs::remove_dir_all(&scratch);
    assert_eq!(got, ["fixtures/demo/Vec.cs"], "want only Vec.cs");
    assert_eq!(hits[0].occ.class, Class::Code);
}
