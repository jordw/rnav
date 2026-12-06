//! Ports of internal/codeindex/ondemand crlf_test.go (CRLF and LF outlines
//! agree) and receiver_test.go (methods carry their type as receiver; Go's
//! test goes through OnDemand.GetSymbolsByFile, which is Parse plus
//! resolveReceivers: `parse_bytes` here).
use parsers::{parse, parse_bytes, SymbolInfo};
use std::path::Path;

fn testdata(rel: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join(rel)
}

fn replace(src: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        if src[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(src[i]);
            i += 1;
        }
    }
    out
}

/// TestParseCRLFMatchesLF: every parser yields the same outline (names,
/// kinds, receivers, line spans and, modulo '\r', bodies) for a file with
/// CRLF line endings as for its LF twin.
#[test]
fn parse_crlf_matches_lf() {
    let mut files: Vec<_> = std::fs::read_dir(testdata("crlf")).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    assert!(!files.is_empty(), "no CRLF samples");
    let key = |s: &SymbolInfo| {
        format!(
            "{} {} {}-{} recv={}",
            s.typ,
            String::from_utf8_lossy(&s.name),
            s.start_line,
            s.end_line,
            String::from_utf8_lossy(&s.receiver)
        )
    };
    let mut errs = Vec::new();
    for p in &files {
        let name = p.to_str().unwrap();
        let src = std::fs::read(p).unwrap();
        // The samples may be checked out either way; derive both forms.
        let lf = replace(&src, b"\r\n", b"\n");
        let crlf = replace(&lf, b"\n", b"\r\n");
        let (a, b) = (parse(name, &lf), parse(name, &crlf));
        if a.is_empty() {
            errs.push(format!("{name}: no symbols from the LF sample"));
            continue;
        }
        if a.len() != b.len() {
            errs.push(format!("{name}: {} symbols with LF, {} with CRLF", a.len(), b.len()));
            continue;
        }
        for (i, (x, y)) in a.iter().zip(&b).enumerate() {
            let body_lf = &lf[x.start_byte as usize..x.end_byte as usize];
            let body_crlf = replace(&crlf[y.start_byte as usize..y.end_byte as usize], b"\r", b"");
            if key(x) != key(y) {
                errs.push(format!("{name}: symbol {i}: LF {}, CRLF {}", key(x), key(y)));
            } else if body_crlf != body_lf {
                errs.push(format!(
                    "{name}: {}: CRLF body differs: {:?} vs {:?}",
                    String::from_utf8_lossy(&x.name),
                    String::from_utf8_lossy(&body_crlf),
                    String::from_utf8_lossy(body_lf)
                ));
            }
        }
    }
    assert!(errs.is_empty(), "{}", errs.join("\n"));
}

const RECEIVER_FILES: [(&str, &str); 8] = [
    (
        "main.go",
        "package main\n\ntype Server struct{}\n\nfunc (s *Server) Start() {}\nfunc (s *Server) Stop() {}\nfunc freeFunction() {}\n\ntype Client struct{}\n\nfunc (c *Client) Start() {}\n",
    ),
    (
        "main.py",
        "class Server:\n    def start(self):\n        pass\n    def stop(self):\n        pass\n\ndef free_function():\n    pass\n\nclass Client:\n    def start(self):\n        pass\n",
    ),
    (
        "main.rs",
        "struct Server;\n\nimpl Server {\n    fn start(&self) {}\n    fn stop(&self) {}\n}\n\nfn free_function() {}\n\nstruct Client;\n\nimpl Client {\n    fn start(&self) {}\n}\n",
    ),
    (
        "main.js",
        "class Server {\n    start() {}\n    stop() {}\n}\n\nfunction freeFunction() {}\n\nclass Client {\n    start() {}\n}\n",
    ),
    (
        "main.ts",
        "class Server {\n    start(): void {}\n    stop(): void {}\n}\n\nfunction freeFunction(): void {}\n\nclass Client {\n    start(): void {}\n}\n",
    ),
    ("Main.java", "class Server {\n    void start() {}\n    void stop() {}\n}\n\nclass Client {\n    void start() {}\n}\n"),
    (
        "main.cpp",
        "class Server {\npublic:\n    void start() {}\n    void stop() {}\n};\n\nvoid freeFunction() {}\n\nclass Client {\npublic:\n    void start() {}\n};\n",
    ),
    (
        "main.rb",
        "class Server\n  def start\n  end\n  def stop\n  end\nend\n\ndef free_function\nend\n\nclass Client\n  def start\n  end\nend\n",
    ),
];

/// TestReceiverPopulated: per file, the named symbols' receivers ("" for a
/// non-method); the first symbol of each name is checked, as Go's loop does.
#[test]
fn receiver_populated() {
    let checks: [(&str, &[(&str, &str)]); 8] = [
        ("main.go", &[("Server", ""), ("Client", ""), ("freeFunction", ""), ("Stop", "Server")]),
        ("main.py", &[("Server", ""), ("Client", ""), ("free_function", ""), ("stop", "Server")]),
        ("main.rs", &[("Server", ""), ("Client", ""), ("free_function", ""), ("stop", "Server")]),
        ("main.js", &[("Server", ""), ("Client", ""), ("freeFunction", ""), ("stop", "Server")]),
        ("main.ts", &[("Server", ""), ("Client", ""), ("freeFunction", ""), ("stop", "Server")]),
        ("Main.java", &[("Server", ""), ("Client", ""), ("stop", "Server")]),
        ("main.cpp", &[("Server", ""), ("Client", ""), ("freeFunction", ""), ("stop", "Server")]),
        ("main.rb", &[("Server", ""), ("Client", ""), ("free_function", ""), ("stop", "Server")]),
    ];
    let mut errs = Vec::new();
    for (file, want) in checks {
        let src = RECEIVER_FILES.iter().find(|(f, _)| *f == file).unwrap().1;
        let syms = parse_bytes(&format!("/tmp/x/{file}"), src.as_bytes());
        for (name, recv) in want {
            match syms.iter().find(|s| s.name == name.as_bytes()) {
                None => errs.push(format!("{file}: symbol {name:?} not found")),
                Some(s) if s.receiver != recv.as_bytes() => errs.push(format!(
                    "{file}:{name}: receiver {:?}, want {recv:?} (type={})",
                    String::from_utf8_lossy(&s.receiver),
                    s.typ
                )),
                _ => {}
            }
        }
    }
    assert!(errs.is_empty(), "{}", errs.join("\n"));

    // Go-specific: both Start methods, with different receivers.
    let syms = parse_bytes("main.go", RECEIVER_FILES[0].1.as_bytes());
    let mut recvs: Vec<&[u8]> = syms.iter().filter(|s| s.name == b"Start").map(|s| &s.receiver[..]).collect();
    recvs.sort();
    assert_eq!(recvs, vec![&b"Client"[..], b"Server"], "Go Start receivers");
}
