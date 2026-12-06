//! Rust side of the differential oracle: same input (paths on stdin) and
//! byte-identical output format as internal/codeindex/ondemand/cmd/symdump.
use parsers::lua;
use parsers::ruby;
use parsers::types::{lang_for_path, parse_bytes, parse_lang, Lang};
use parsers::{cpp, rust, zig};
use parsers::{csharp, php, swift};
use parsers::{go, python, ts};
use parsers::{java, kotlin, scala};
use std::io::{BufRead, Write};
use std::time::Instant;

fn esc(out: &mut Vec<u8>, s: &[u8]) {
    out.push(b'"');
    for &c in s {
        match c {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            c if !(0x20..0x7f).contains(&c) => out.extend_from_slice(format!("\\u{:04x}", c).as_bytes()),
            c => out.push(c),
        }
    }
    out.push(b'"');
}

/// `[path,line]` per import (the JVM parsers' shape).
fn path_line_imports<'a>(parts: &mut Vec<Vec<u8>>, ims: impl Iterator<Item = (&'a Vec<u8>, i64)>) {
    for (path, line) in ims {
        let mut b = vec![b'['];
        esc(&mut b, path);
        b.extend_from_slice(format!(",{}]", line).as_bytes());
        parts.push(b);
    }
}

/// `[path,line]`, the import shape of every parser but Go's.
fn path_line(path: &[u8], line: i64) -> Vec<u8> {
    let mut b = vec![b'['];
    esc(&mut b, path);
    b.extend_from_slice(format!(",{}]", line).as_bytes());
    b
}

fn imports(lang: Lang, src: &[u8]) -> Option<Vec<u8>> {
    std::panic::catch_unwind(|| {
        let mut parts: Vec<Vec<u8>> = Vec::new();
        match lang {
            Lang::Go => {
                for im in go::parse_go(src).imports {
                    let mut b = vec![b'['];
                    esc(&mut b, &im.path);
                    b.push(b',');
                    esc(&mut b, &im.alias);
                    b.extend_from_slice(format!(",{}]", im.line).as_bytes());
                    parts.push(b);
                }
            }
            Lang::Python => {
                for im in python::parse_python(src).imports {
                    let mut b = vec![b'['];
                    esc(&mut b, &im.path);
                    b.extend_from_slice(format!(",{}]", im.line).as_bytes());
                    parts.push(b);
                }
            }
            Lang::Ruby => {
                for im in ruby::parse_ruby(src).imports {
                    let mut b = vec![b'['];
                    esc(&mut b, im.kind.as_bytes());
                    b.push(b',');
                    esc(&mut b, &im.path);
                    b.extend_from_slice(format!(",{}]", im.line).as_bytes());
                    parts.push(b);
                }
            }
            Lang::Lua => {
                for im in lua::parse_lua(src).imports {
                    let mut b = vec![b'['];
                    esc(&mut b, &im.path);
                    b.extend_from_slice(format!(",{}]", im.line).as_bytes());
                    parts.push(b);
                }
            }
            Lang::ERB => {}
            Lang::Yaml => {}
            Lang::TS | Lang::TSX => {
                let r = if lang == Lang::TS { ts::parse_ts(src) } else { ts::parse_tsx(src) };
                for im in r.imports {
                    let mut b = vec![b'['];
                    esc(&mut b, &im.path);
                    b.extend_from_slice(format!(",{}]", im.line).as_bytes());
                    parts.push(b);
                }
            }
            Lang::Java => {
                path_line_imports(&mut parts, java::parse_java(src).imports.iter().map(|i| (&i.path, i.line)))
            }
            Lang::Kotlin => {
                path_line_imports(&mut parts, kotlin::parse_kotlin(src).imports.iter().map(|i| (&i.path, i.line)))
            }
            Lang::Scala => {
                path_line_imports(&mut parts, scala::parse_scala(src).imports.iter().map(|i| (&i.path, i.line)))
            }
            Lang::CSharp => {
                path_line_imports(&mut parts, csharp::parse_csharp(src).imports.iter().map(|i| (&i.path, i.line)))
            }
            Lang::Swift => {
                path_line_imports(&mut parts, swift::parse_swift(src).imports.iter().map(|i| (&i.path, i.line)))
            }
            Lang::Php => path_line_imports(&mut parts, php::parse_php(src).imports.iter().map(|i| (&i.path, i.line))),
            Lang::Cpp => parts.extend(cpp::parse_cpp(src).imports.iter().map(|im| path_line(&im.path, im.line))),
            Lang::Zig => parts.extend(zig::parse_zig(src).imports.iter().map(|im| path_line(&im.path, im.line))),
            Lang::Rust => parts.extend(rust::parse_rust(src).imports.iter().map(|im| path_line(&im.path, im.line))),
        }
        parts.join(&b","[..])
    })
    .ok()
}

fn dump(out: &mut Vec<u8>, path: &str, src: &[u8]) {
    let lang = lang_for_path(path).unwrap();
    out.extend_from_slice(b"{\"f\":");
    esc(out, path.as_bytes());
    out.extend_from_slice(b",\"s\":[");
    for (i, s) in parse_bytes(path, src).iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.push(b'[');
        esc(out, s.typ.as_bytes());
        out.push(b',');
        esc(out, &s.name);
        out.extend_from_slice(
            format!(",{},{},{},{},{},", s.start_line, s.end_line, s.start_byte, s.end_byte, s.parent_index).as_bytes(),
        );
        esc(out, &s.receiver);
        out.push(b']');
    }
    out.extend_from_slice(b"],\"i\":[");
    match imports(lang, src) {
        Some(b) => {
            out.extend_from_slice(&b);
            out.extend_from_slice(b"]}");
        }
        None => out.extend_from_slice(b"],\"panic\":true}"),
    }
    out.push(b'\n');
}

/// Go grows goroutine stacks up to 1 GiB; the TS parser recurses (template
/// `${`, JSX, patterns) as deep as the input nests. Run on a thread with the
/// same budget so deep input degrades like Go instead of aborting at 8 MiB.
fn main() {
    std::thread::Builder::new().stack_size(1 << 30).spawn(real_main).unwrap().join().unwrap();
}

fn real_main() {
    let args: Vec<String> = std::env::args().collect();
    let mut bench = 0usize;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "-bench" {
            bench = args[i + 1].parse().unwrap();
            i += 1;
        } else if let Some(v) = args[i].strip_prefix("-bench=") {
            bench = v.parse().unwrap();
        }
        i += 1;
    }
    if std::env::var_os("RNAV_DEBUG").is_none() {
        std::panic::set_hook(Box::new(|_| {}));
    }
    let stdin = std::io::stdin();
    let paths: Vec<String> =
        stdin.lock().lines().map(|l| l.unwrap()).filter(|p| !p.is_empty() && lang_for_path(p).is_some()).collect();
    let stdout = std::io::stdout();
    let mut w = std::io::BufWriter::with_capacity(1 << 16, stdout.lock());
    if bench > 0 {
        run_bench(&mut w, &paths, bench);
        return;
    }
    let mut out = Vec::with_capacity(1 << 16);
    for p in &paths {
        out.clear();
        match std::fs::read(p) {
            Ok(src) => dump(&mut out, p, &src),
            Err(_) => out.extend_from_slice(format!("{{\"f\":{:?},\"err\":true}}\n", p).as_bytes()),
        }
        w.write_all(&out).unwrap();
    }
}

fn run_bench(w: &mut impl Write, paths: &[String], n: usize) {
    let mut by_lang: std::collections::BTreeMap<&str, Vec<(Lang, Vec<u8>)>> = Default::default();
    for p in paths {
        if let Ok(src) = std::fs::read(p) {
            let l = lang_for_path(p).unwrap();
            let key = match l {
                Lang::Go => "go",
                Lang::Python => "py",
                Lang::TS | Lang::TSX => "ts",
                Lang::Ruby => "rb",
                Lang::ERB => "erb",
                Lang::Java => "java",
                Lang::Kotlin => "kotlin",
                Lang::Scala => "scala",
                Lang::Lua => "lua",
                Lang::Yaml => "yaml",
                Lang::CSharp => "cs",
                Lang::Swift => "swift",
                Lang::Php => "php",
                Lang::Cpp => "cpp",
                Lang::Zig => "zig",
                Lang::Rust => "rs",
            };
            by_lang.entry(key).or_default().push((l, src));
        }
    }
    for (key, files) in by_lang {
        let total: usize = files.iter().map(|f| f.1.len()).sum();
        let mut times = Vec::new();
        let mut nsyms = 0;
        for _ in 0..n {
            nsyms = 0;
            let t0 = Instant::now();
            for (l, src) in &files {
                nsyms += parse_lang(*l, src).len();
            }
            times.push(t0.elapsed().as_secs_f64());
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let med = times[times.len() / 2];
        writeln!(
            w,
            "rust {} files={} bytes={} syms={} median_s={:.4} min_s={:.4} MB/s={:.1}",
            key,
            files.len(),
            total,
            nsyms,
            med,
            times[0],
            total as f64 / 1e6 / med
        )
        .unwrap();
    }
}
