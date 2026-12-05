//! spike — benchmark driver; mirrors _gobench/main.go flag for flag.
//!
//!   spike walk  <root> [-n N] [--compiled] [--list]
//!   spike index <root> [-n N] [--counting]
//!
//! Prints one line per iteration (ms) and a summary line whose format matches
//! the Go harness, so `compare.sh` can diff them.
use rnav_spike::{trigram, walk};
use std::path::Path;
use std::time::Instant;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: spike walk|index <root> [-n N] [--compiled] [--counting] [--list]");
        std::process::exit(2);
    }
    let (cmd, root) = (args[0].as_str(), Path::new(&args[1]));
    let flag = |f: &str| args.iter().any(|a| a == f);
    let n: usize = args.iter().position(|a| a == "-n").map(|i| args[i + 1].parse().unwrap()).unwrap_or(5);
    let threads = walk::num_cpu();

    match cmd {
        "walk" => {
            let compiled = flag("--compiled");
            let mut times = Vec::new();
            let mut count = 0;
            for _ in 0..n {
                let t = Instant::now();
                let w = walk::Walker::new(root, compiled);
                let files = w.repo_files(threads);
                times.push(ms(t));
                count = files.len();
                if flag("--list") {
                    let mut files = files;
                    files.sort();
                    for f in files {
                        println!("{f}");
                    }
                    return;
                }
            }
            println!("rust walk{} files={count} med={:.1}ms min={:.1}ms", if compiled { "(compiled)" } else { "" }, median(times.clone()), times.iter().cloned().fold(f64::MAX, f64::min));
        }
        "index" => {
            let counting = flag("--counting");
            let mut paths = walk::Walker::new(root, false).repo_files(threads);
            paths.sort();
            let workers = threads.max(8);
            let (mut te, mut ti) = (Vec::new(), Vec::new());
            let mut summary = String::new();
            for _ in 0..n {
                // Phase 1: parallel read + extract, results kept in path order.
                let t = Instant::now();
                let next = std::sync::atomic::AtomicUsize::new(0);
                let slots: Vec<std::sync::Mutex<Vec<u32>>> = (0..paths.len()).map(|_| Default::default()).collect();
                std::thread::scope(|s| {
                    for _ in 0..workers {
                        s.spawn(|| {
                            let mut seen = vec![0u8; trigram::BITSET_BYTES];
                            let mut dirty = Vec::with_capacity(1024);
                            loop {
                                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                if i >= paths.len() {
                                    break;
                                }
                                let Ok(data) = std::fs::read(root.join(&paths[i])) else { continue };
                                if !trigram::is_binary(&data) {
                                    *slots[i].lock().unwrap() = trigram::extract_trigrams(&data, &mut seen, &mut dirty);
                                }
                            }
                        });
                    }
                });
                let per_file: Vec<Vec<u32>> = slots.into_iter().map(|m| m.into_inner().unwrap()).collect();
                te.push(ms(t));
                // Phase 2: invert + encode.
                let t = Instant::now();
                let (post, entries) = if counting { trigram::invert_counting(&per_file) } else { trigram::invert_map(&per_file) };
                ti.push(ms(t));
                let occ: usize = per_file.iter().map(|v| v.len()).sum();
                summary = format!(
                    "files={} occurrences={} trigrams={} postings={}B digest={:016x}",
                    paths.len(), occ, entries.len(), post.len(), trigram::digest(&post, &entries)
                );
            }
            println!(
                "rust index({}) {summary} extract_med={:.1}ms invert_med={:.1}ms",
                if counting { "counting" } else { "map" },
                median(te),
                median(ti)
            );
        }
        _ => {
            eprintln!("unknown command {cmd}");
            std::process::exit(2);
        }
    }
}
