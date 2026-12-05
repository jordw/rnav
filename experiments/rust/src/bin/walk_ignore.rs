//! Reference point, not a port: ripgrep's `ignore` crate walking the same tree
//! (parallel, full git semantics: .gitignore, .git/info/exclude, global
//! excludes; hidden files *included* to match rnav). Its file set differs from
//! rnav's (rnav's gitignore is a subset of git's rules), so compare counts.
//!
//!   walk_ignore <root> [-n N]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = &args[0];
    let n: usize = args.iter().position(|a| a == "-n").map(|i| args[i + 1].parse().unwrap()).unwrap_or(5);
    let mut times = Vec::new();
    let mut count = 0;
    for _ in 0..n {
        let t = Instant::now();
        let c = AtomicUsize::new(0);
        ignore::WalkBuilder::new(root)
            .hidden(false)
            .filter_entry(|e| !matches!(e.file_name().to_str(), Some(".git" | ".rnav" | ".claude")))
            .max_filesize(Some(1 << 20))
            .build_parallel()
            .run(|| {
                Box::new(|r| {
                    if let Ok(e) = r {
                        if e.file_type().map_or(false, |t| t.is_file()) {
                            c.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    ignore::WalkState::Continue
                })
            });
        times.push(t.elapsed().as_secs_f64() * 1e3);
        count = c.load(Ordering::Relaxed);
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!("rust ignore-crate files={count} med={:.1}ms min={:.1}ms", times[times.len() / 2], times[0]);
}
