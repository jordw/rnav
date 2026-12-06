//! The classifier dump: classified ranges and occurrences of the files named
//! on stdin, in the classifier goldens' format. Runs on a 1 GiB-stack
//! thread, as the classifier recurses as deep as its input nests.
use std::io::{BufRead, Write};

use refs::{classified_ranges, lang_for, scan_file, scan_file_substring, Occurrence};

fn main() {
    let mut occ = 0usize;
    let mut occ_max = 0usize;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-occ" | "--occ" => {
                occ = args[i + 1].parse().expect("-occ N");
                i += 2;
            }
            "-occmax" | "--occmax" => {
                occ_max = args[i + 1].parse().expect("-occmax N");
                i += 2;
            }
            a if a.starts_with("-occ=") => {
                occ = a[5..].parse().expect("-occ=N");
                i += 1;
            }
            a => panic!("unknown arg {a}"),
        }
    }
    let t = std::thread::Builder::new().stack_size(1 << 30).spawn(move || run(occ, occ_max)).expect("thread");
    t.join().expect("dump thread");
}

fn run(occ: usize, occ_max: usize) {
    let stdin = std::io::stdin();
    let out = std::io::stdout();
    let mut w = std::io::BufWriter::with_capacity(1 << 20, out.lock());
    for line in stdin.lock().split(b'\n') {
        let p = line.expect("stdin");
        if p.is_empty() {
            continue;
        }
        let path = path_of(&p);
        let src = match std::fs::read(&path) {
            Ok(s) => s,
            Err(_) => {
                writeln!(w, "{{\"f\":{},\"err\":1}}", q(&p)).unwrap();
                continue;
            }
        };
        let lg = lang_for(&p);
        let rs = classified_ranges(&src, lg);
        write!(w, "{{\"f\":{},\"l\":{},\"k\":{},\"r\":[", q(&p), q(lg.name.as_bytes()), lg.known as u8).unwrap();
        for (i, r) in rs.iter().enumerate() {
            if i > 0 {
                w.write_all(b",").unwrap();
            }
            write!(w, "[{},{},{},{}]", r.start, r.end, r.class as u8, r.open as u8).unwrap();
        }
        w.write_all(b"]}\n").unwrap();
        if occ > 0 && (occ_max == 0 || src.len() <= occ_max) {
            let mut names = pick_names(&src, occ);
            names.push(Vec::new());
            names.push(b"zz9_absent".to_vec());
            for n in names {
                write!(w, "{{\"f\":{},\"n\":{},\"w\":", q(&p), q(&n)).unwrap();
                dump_occ(&mut w, &scan_file(lg, &src, &n));
                let sub = &n[..n.len().min(3)];
                write!(w, ",\"sp\":{},\"s\":", q(sub)).unwrap();
                dump_occ(&mut w, &scan_file_substring(lg, &src, sub));
                w.write_all(b"}\n").unwrap();
            }
        }
    }
    w.flush().unwrap();
}

#[cfg(unix)]
fn path_of(p: &[u8]) -> std::path::PathBuf {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::OsStr::from_bytes(p).into()
}
#[cfg(not(unix))]
fn path_of(p: &[u8]) -> std::path::PathBuf {
    String::from_utf8_lossy(p).into_owned().into()
}

fn dump_occ<W: Write>(w: &mut W, os: &[Occurrence]) {
    w.write_all(b"[").unwrap();
    for (i, o) in os.iter().enumerate() {
        if i > 0 {
            w.write_all(b",").unwrap();
        }
        write!(w, "[{},{},{},{},{},{}]", o.line, o.col, o.byte, o.class as u8, o.suspect as u8, q(&o.text)).unwrap();
    }
    w.write_all(b"]").unwrap();
}

fn pick_names(src: &[u8], n: usize) -> Vec<Vec<u8>> {
    let mut all: Vec<Vec<u8>> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let is_id = |c: u8| c == b'_' || c.is_ascii_alphanumeric();
    let mut i = 0;
    while i < src.len() {
        if !is_id(src[i]) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < src.len() && is_id(src[j]) {
            j += 1;
        }
        if !src[i].is_ascii_digit() {
            let s = src[i..j].to_vec();
            if seen.insert(s.clone()) {
                all.push(s);
            }
        }
        i = j;
    }
    if all.len() <= n {
        return all;
    }
    (0..n).map(|k| all[k * all.len() / n].clone()).collect()
}

fn q(s: &[u8]) -> String {
    let mut b = String::from("\"");
    for &c in s {
        match c {
            b'"' | b'\\' => {
                b.push('\\');
                b.push(c as char);
            }
            0x20..=0x7e => b.push(c as char),
            _ => b.push_str(&format!("\\u{:04x}", c)),
        }
    }
    b.push('"');
    b
}
