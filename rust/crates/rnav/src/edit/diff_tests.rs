//! internal/edit's diff tests, ported (spans_test.go, diff_test.go). Go's
//! DiffPreview had no caller outside its tests and has no Rust twin; its
//! header and hunk checks are made on UnifiedDiff, which every diff uses.
use super::*;

fn spans(v: &[(usize, usize)]) -> Vec<LineSpan> {
    v.iter().map(|&(lo, hi)| LineSpan { lo, hi }).collect()
}

#[test]
fn changed_line_spans_cases() {
    let base = "a\nb\nc\nd\ne\nf\ng\n";
    let appended = format!("{base}h\n");
    for (name, after, want) in [
        ("unchanged", base, vec![]),
        ("one line", "a\nB\nc\nd\ne\nf\ng\n", vec![(2, 2)]),
        ("two separate edits", "A\nb\nc\nd\ne\nf\nG\n", vec![(1, 1), (7, 7)]),
        ("insert", "a\nb\nx\ny\nc\nd\ne\nf\ng\n", vec![(3, 4)]),
        ("delete", "a\nb\nd\ne\nf\ng\n", vec![(3, 3)]),
        ("adjacent merge", "a\nB\nC\nd\ne\nf\ng\n", vec![(2, 3)]),
        ("append", appended.as_str(), vec![(8, 8)]),
        ("final newline dropped", base.trim_end_matches('\n'), vec![(7, 7)]),
    ] {
        assert_eq!(changed_line_spans(base.as_bytes(), after.as_bytes()), spans(&want), "{name}");
    }
}

/// Repeated lines (every Go function's `}`) must not smear two edits into one span.
#[test]
fn changed_line_spans_repeated_lines() {
    let before = "func f() {\n\treturn\n}\n".repeat(50);
    let mut lines: Vec<String> = before.split_inclusive('\n').map(str::to_string).collect();
    lines[1] = "\treturn 1\n".into();
    lines[148] = "\treturn 2\n".into();
    let after = lines.concat();
    assert_eq!(changed_line_spans(before.as_bytes(), after.as_bytes()), spans(&[(2, 2), (149, 149)]));
}

#[test]
fn changed_line_spans_rewrite_falls_back() {
    let n = MAX_SPAN_D + 10;
    let got = changed_line_spans("x\n".repeat(n).as_bytes(), "y\n".repeat(n).as_bytes());
    assert_eq!(got, spans(&[(1, n)]));
}

#[test]
fn unified_diff_headers_and_hunks() {
    let d = String::from_utf8(unified_diff(
        "f.go",
        b"line1\nline2\nline3\nline4\nline5\n",
        b"line1\nline2\nLINE_THREE\nline4\nline5\n",
    ))
    .unwrap();
    assert!(d.starts_with("--- a/f.go\n+++ b/f.go\n"), "{d}");
    assert!(d.contains("@@") && d.contains("-line3") && d.contains("+LINE_THREE"), "{d}");
    assert!(unified_diff("f", b"same\n", b"same\n").is_empty());
}

/// A small edit in a large, repetitive file diffs as that edit alone.
#[test]
fn unified_diff_large_file_small_edit() {
    let old: String = (0..3000).map(|i| format!("line {}\n", i % 50)).collect();
    let new = old.replacen("line 7\nline 8\n", "line 7\nline 8 changed\n", 1);
    let d = String::from_utf8(unified_diff("f", old.as_bytes(), new.as_bytes())).unwrap();
    let (mut minus, mut plus) = (0, 0);
    for l in d.split('\n') {
        if l.starts_with("---") || l.starts_with("+++") {
            continue;
        }
        if l.starts_with('-') {
            minus += 1;
        } else if l.starts_with('+') {
            plus += 1;
        }
    }
    assert_eq!((minus, plus), (1, 1), "{d}");
}

#[test]
fn changed_runs_cases() {
    let runs = changed_runs(b"a\nb\nc\nd\ne\n", b"a\nB\nc\nd\nd2\ne\n").expect("runs");
    assert_eq!(runs.len(), 2);
    assert_eq!(
        (runs[0].at, runs[0].removed.clone(), runs[0].added.clone()),
        (2, vec![b"b".to_vec()], vec![b"B".to_vec()])
    );
    assert_eq!((runs[1].at, runs[1].removed.len(), runs[1].added.clone()), (5, 0, vec![b"d2".to_vec()]));
}
