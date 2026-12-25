//! The leanto-generated edit core on line-format cases, for the core-level
//! golden check (difftest/core_diff.py).
use editcore::rnav_core::rnav_core::{self, Edit, Except, FpHunk, MaskError, SpliceError};
use editcore::rnav_core::rt::{Array, Nat};
use std::io::{BufRead, Write};

fn unhex(s: &str) -> Vec<u8> {
    if s == "-" {
        return Vec::new();
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn hx(b: &[u8]) -> String {
    if b.is_empty() {
        return "-".into();
    }
    b.iter().map(|c| format!("{c:02x}")).collect()
}

fn num(s: &str) -> Nat {
    Nat::from(s.parse::<u64>().unwrap())
}

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for line in stdin.lock().lines() {
        let line = line.unwrap();
        let f: Vec<&str> = line.split_whitespace().collect();
        match f[0] {
            "S" => {
                let data = Array::from(unhex(f[1]));
                let n: usize = f[2].parse().unwrap();
                let es: Vec<Edit> = (0..n)
                    .map(|i| {
                        let g = &f[3 + 4 * i..];
                        Edit {
                            start: num(g[0]),
                            stop: num(g[1]),
                            repl: Array::from(unhex(g[2])),
                            close_gap: g[3] == "1",
                        }
                    })
                    .collect();
                match rnav_core::splice(&data, &Array::from(es)) {
                    Except::Ok { a: v } => writeln!(out, "OK {}", hx(&v)),
                    Except::Error { a: SpliceError::OutOfRange { start, stop, len } } => {
                        writeln!(out, "RANGE {start} {stop} {len}")
                    }
                    Except::Error { a: SpliceError::Overlap { start, stop, next_start, next_stop } } => {
                        writeln!(out, "OVERLAP {start} {stop} {next_start} {next_stop}")
                    }
                }
                .unwrap();
            }
            "M" => {
                let m = Array::from(unhex(f[1]));
                let classes: Vec<String> =
                    if f[2] == "-" { Vec::new() } else { f[2].split(',').map(String::from).collect() };
                let s = match rnav_core::check_mask(&m, &Array::from(classes)) {
                    None => "NONE".to_string(),
                    Some(MaskError::BadChar { pos }) => format!("BADCHAR {pos}"),
                    Some(MaskError::TooLong { votes, cands }) => format!("TOOLONG {votes} {cands}"),
                    Some(MaskError::ShortOfCode { votes, n_code }) => format!("SHORT {votes} {n_code}"),
                };
                writeln!(out, "{s} {}", rnav_core::accepted(&m, &num(f[3]))).unwrap();
            }
            "F" => {
                let n: usize = f[1].parse().unwrap();
                let hs: Vec<FpHunk> = (0..n)
                    .map(|i| {
                        let g = &f[2 + 4 * i..];
                        FpHunk {
                            file: Array::from(unhex(g[0])),
                            offset: num(g[1]),
                            len: num(g[2]),
                            repl: Array::from(unhex(g[3])),
                        }
                    })
                    .collect();
                writeln!(out, "{}", hx(&rnav_core::preimage(&Array::from(hs)))).unwrap();
            }
            _ => panic!("bad line"),
        }
    }
}
