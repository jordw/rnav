//! Rust side of the core-level differential (difftest/core_diff.py): the
//! leanto-generated edit core on the same line format as tools/coredump.
use editcore::rnav_core::rnav_core::{fingerprint, mask, splice};
use editcore::rnav_core::rt::{List, Nat};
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
                let data = unhex(f[1]);
                let n: usize = f[2].parse().unwrap();
                let es: Vec<splice::Edit> = (0..n)
                    .map(|i| {
                        let g = &f[3 + 4 * i..];
                        splice::Edit {
                            start: num(g[0]),
                            stop: num(g[1]),
                            repl: List::from(unhex(g[2])),
                            close_gap: g[3] == "1",
                        }
                    })
                    .collect();
                match splice::splice(List::from(data), List::from(es)) {
                    Ok(v) => writeln!(out, "OK {}", hx(&v.iter().copied().collect::<Vec<u8>>())),
                    Err(splice::SpliceError::OutOfRange { start, stop, len }) => {
                        writeln!(out, "RANGE {start} {stop} {len}")
                    }
                    Err(splice::SpliceError::Overlap { start, stop, next_start, next_stop }) => {
                        writeln!(out, "OVERLAP {start} {stop} {next_start} {next_stop}")
                    }
                }
                .unwrap();
            }
            "M" => {
                let m = unhex(f[1]);
                let classes: Vec<String> =
                    if f[2] == "-" { Vec::new() } else { f[2].split(',').map(String::from).collect() };
                let s = match mask::check_mask(List::from(m.clone()), List::from(classes)) {
                    None => "NONE".to_string(),
                    Some(mask::MaskError::BadChar { pos }) => format!("BADCHAR {pos}"),
                    Some(mask::MaskError::TooLong { votes, cands }) => format!("TOOLONG {votes} {cands}"),
                    Some(mask::MaskError::ShortOfCode { votes, n_code }) => format!("SHORT {votes} {n_code}"),
                };
                writeln!(out, "{s} {}", mask::accepted(List::from(m), num(f[3]))).unwrap();
            }
            "F" => {
                let n: usize = f[1].parse().unwrap();
                let hs: Vec<fingerprint::FpHunk> = (0..n)
                    .map(|i| {
                        let g = &f[2 + 4 * i..];
                        fingerprint::FpHunk {
                            file: List::from(unhex(g[0])),
                            offset: num(g[1]),
                            len: num(g[2]),
                            repl: List::from(unhex(g[3])),
                        }
                    })
                    .collect();
                writeln!(out, "{}", hx(&fingerprint::preimage(List::from(hs)).iter().copied().collect::<Vec<u8>>()))
                    .unwrap();
            }
            _ => panic!("bad line"),
        }
    }
}
