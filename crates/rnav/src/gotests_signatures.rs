//! Port of internal/codeindex/ondemand/signatures_test.go.
//!
//! The Go tests exercise ExtractContainerStub, which no Go command calls and
//! Rust does not have. What they assert of it that a command does show is
//! the shared signature code: a Go struct/interface body's field fallback
//! (extractGoFields, which goSignature also uses for `focus <file>`) and the
//! Python header. Those assertions run here on signature::from_source with
//! the same inputs and byte ranges; the stub-only parts (child signatures,
//! the "children present" case) are dropped with ExtractContainerStub.

use crate::signature::from_source;

fn sig(file: &str, typ: &str, name: &str, src: &str, start: usize, end: usize) -> String {
    let b = from_source(file, typ, name.as_bytes(), start as u32, end as u32, src.as_bytes());
    String::from_utf8(b).unwrap()
}

#[test]
fn container_stub_go_struct_fields() {
    let src = "package main

type DB struct {
\tdb  *retryDB
\traw *sql.DB
\tmu  sync.Mutex
}
";
    let start = src.find("type DB").unwrap();
    let end = src.find("\n}").unwrap() + 2;
    let got = sig("/tmp/db.go", "type", "DB", src, start, end);
    for want in ["db *retryDB", "raw *sql.DB", "mu sync.Mutex", "}"] {
        assert!(got.contains(want), "{want:?} not in {got:?}");
    }
    assert_eq!(got, "type DB struct { db *retryDB; raw *sql.DB; mu sync.Mutex }");
}

#[test]
fn container_stub_go_interface_methods() {
    let src = "package main

type Reader interface {
\tRead(p []byte) (n int, err error)
\tClose() error
}
";
    let start = src.find("type Reader").unwrap();
    let end = src.find("\n}\n").unwrap() + 2;
    let got = sig("/tmp/iface.go", "type", "Reader", src, start, end);
    // extractGoFields treats method specs as fields (name + first token)
    assert!(got.contains("Read(p"), "{got:?}");
    assert!(got.contains("Close()"), "{got:?}");
    assert_eq!(got, "type Reader interface { Read(p []byte); Close() error }");
}

#[test]
fn container_stub_non_go_unchanged() {
    // Python classes do not get the Go field fallback.
    let src = "class Foo:
    def bar(self):
        pass
";
    let got = sig("/tmp/foo.py", "class", "Foo", src, 0, src.len() - 1);
    assert_eq!(got, "class Foo:");
}
