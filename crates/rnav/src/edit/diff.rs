//! Unified diffs and changed-line spans and runs (Myers matching). Lines
//! are byte strings.

type Line<'a> = &'a [u8];

#[derive(Clone, Copy)]
struct Match {
    old: usize,
    new: usize,
}

fn lcs_lines(old: &[Line], new: &[Line]) -> Vec<Match> {
    let (m, n) = (old.len(), new.len());
    if m == 0 || n == 0 {
        return Vec::new();
    }
    if m * n > 1_000_000 {
        let mut p = 0;
        while p < m && p < n && old[p] == new[p] {
            p += 1;
        }
        let mut s = 0;
        while s < m - p && s < n - p && old[m - 1 - s] == new[n - 1 - s] {
            s += 1;
        }
        let mid = lcs_middle(&old[p..m - s], &new[p..n - s]);
        let mid = match mid {
            None if m - s - p > 0 && n - s - p > 0 => return lcs_greedy(old, new),
            None => Vec::new(),
            Some(v) => v,
        };
        let mut out = Vec::new();
        for i in 0..p {
            out.push(Match { old: i, new: i });
        }
        for mt in mid {
            out.push(Match { old: mt.old + p, new: mt.new + p });
        }
        for i in 0..s {
            out.push(Match { old: m - s + i, new: n - s + i });
        }
        return out;
    }
    let w = n + 1;
    let mut dp = vec![0u32; (m + 1) * w];
    for i in 1..=m {
        for j in 1..=n {
            dp[i * w + j] = if old[i - 1] == new[j - 1] {
                dp[(i - 1) * w + j - 1] + 1
            } else if dp[(i - 1) * w + j] >= dp[i * w + j - 1] {
                dp[(i - 1) * w + j]
            } else {
                dp[i * w + j - 1]
            };
        }
    }
    let mut result = Vec::new();
    let (mut i, mut j) = (m, n);
    while i > 0 && j > 0 {
        if old[i - 1] == new[j - 1] {
            result.push(Match { old: i - 1, new: j - 1 });
            i -= 1;
            j -= 1;
        } else if dp[(i - 1) * w + j] >= dp[i * w + j - 1] {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    result.reverse();
    result
}

fn lcs_greedy(old: &[Line], new: &[Line]) -> Vec<Match> {
    let mut result = Vec::new();
    let (m, n) = (old.len(), new.len());
    let mut prefix = 0;
    while prefix < m && prefix < n && old[prefix] == new[prefix] {
        result.push(Match { old: prefix, new: prefix });
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < m - prefix && suffix < n - prefix && old[m - 1 - suffix] == new[n - 1 - suffix] {
        suffix += 1;
    }
    if prefix < m - suffix && prefix < n - suffix {
        let mut ni = prefix;
        for (oi, o) in old.iter().enumerate().take(m - suffix).skip(prefix) {
            if let Some(k) = new[ni..n - suffix].iter().position(|x| x == o) {
                result.push(Match { old: oi, new: ni + k });
                ni += k + 1;
            }
        }
    }
    for i in 0..suffix {
        result.push(Match { old: m - suffix + i, new: n - suffix + i });
    }
    result
}

fn lcs_middle(old: &[Line], new: &[Line]) -> Option<Vec<Match>> {
    if old.is_empty() || new.is_empty() {
        return Some(Vec::new());
    }
    if old.len() * new.len() <= 1_000_000 {
        return Some(lcs_lines(old, new));
    }
    let pairs = myers_matches(old, new)?;
    Some(pairs.into_iter().map(|(a, b)| Match { old: a, new: b }).collect())
}

struct DiffLine<'a> {
    prefix: u8,
    text: Line<'a>,
}

fn build_hunks(old: &[Line], new: &[Line], lcs: &[Match], ctx: usize) -> Vec<Vec<u8>> {
    let mut all: Vec<DiffLine> = Vec::new();
    let mut pos: Vec<(usize, usize)> = Vec::new();
    let (mut oi, mut ni) = (0, 0);
    for m in lcs {
        while oi < m.old {
            all.push(DiffLine { prefix: b'-', text: old[oi] });
            pos.push((oi, ni));
            oi += 1;
        }
        while ni < m.new {
            all.push(DiffLine { prefix: b'+', text: new[ni] });
            pos.push((oi, ni));
            ni += 1;
        }
        all.push(DiffLine { prefix: b' ', text: old[oi] });
        pos.push((oi, ni));
        oi += 1;
        ni += 1;
    }
    while oi < old.len() {
        all.push(DiffLine { prefix: b'-', text: old[oi] });
        pos.push((oi, ni));
        oi += 1;
    }
    while ni < new.len() {
        all.push(DiffLine { prefix: b'+', text: new[ni] });
        pos.push((oi, ni));
        ni += 1;
    }
    if all.is_empty() || all.iter().all(|d| d.prefix == b' ') {
        return Vec::new();
    }
    let mut hunks = Vec::new();
    let mut in_hunk = false;
    let mut start = 0usize;
    let mut last_change: isize = -(ctx as isize) - 1;
    for (i, dl) in all.iter().enumerate() {
        if dl.prefix != b' ' {
            if !in_hunk {
                start = i.saturating_sub(ctx);
                in_hunk = true;
            }
            last_change = i as isize;
        } else if in_hunk && i as isize - last_change > ctx as isize {
            let end = ((last_change + ctx as isize + 1) as usize).min(all.len());
            hunks.push(format_hunk(&all[start..end], pos[start].0, pos[start].1));
            in_hunk = false;
        }
    }
    if in_hunk {
        let end = ((last_change + ctx as isize + 1) as usize).min(all.len());
        hunks.push(format_hunk(&all[start..end], pos[start].0, pos[start].1));
    }
    hunks
}

fn format_hunk(lines: &[DiffLine], old_start: usize, new_start: usize) -> Vec<u8> {
    let oc = lines.iter().filter(|d| d.prefix != b'+').count();
    let nc = lines.iter().filter(|d| d.prefix != b'-').count();
    let mut b = format!("@@ -{},{} +{},{} @@\n", old_start + 1, oc, new_start + 1, nc).into_bytes();
    for d in lines {
        b.push(d.prefix);
        b.extend_from_slice(d.text);
        b.push(b'\n');
    }
    b
}

/// Split on '\n', dropping one trailing empty element.
fn split_lines(s: &[u8]) -> Vec<Line<'_>> {
    if s.is_empty() {
        return Vec::new();
    }
    let mut v: Vec<Line> = s.split(|&c| c == b'\n').collect();
    if v.last().is_some_and(|l| l.is_empty()) {
        v.pop();
    }
    v
}

/// The unified diff of old and new, labelled `label`.
pub fn unified_diff(label: &str, old: &[u8], new: &[u8]) -> Vec<u8> {
    let ol = split_lines(old);
    let nl = split_lines(new);
    let lcs = lcs_lines(&ol, &nl);
    let hunks = build_hunks(&ol, &nl, &lcs, 3);
    if hunks.is_empty() {
        return Vec::new();
    }
    let mut b = crate::bstr::dec(&format!("--- a/{label}\n+++ b/{label}\n")).into_owned();
    for h in hunks {
        b.extend_from_slice(&h);
    }
    b
}

const MAX_SPAN_D: usize = 400;

fn split_keep(b: &[u8]) -> Vec<Line<'_>> {
    let mut out = Vec::new();
    let mut rest = b;
    while !rest.is_empty() {
        match rest.iter().position(|&c| c == b'\n') {
            None => {
                out.push(rest);
                break;
            }
            Some(i) => {
                out.push(&rest[..i + 1]);
                rest = &rest[i + 1..];
            }
        }
    }
    out
}

/// The matching lines of a and b (Myers); None past MAX_SPAN_D.
fn myers_matches(a: &[Line], b: &[Line]) -> Option<Vec<(usize, usize)>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let max = n + m;
    if max == 0 {
        return Some(Vec::new());
    }
    let off = max + 1;
    let mut v = vec![0isize; (2 * max + 3) as usize];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    for d in 0..=max {
        if d > MAX_SPAN_D as isize {
            return None;
        }
        trace.push(v[(off - d - 1) as usize..(off + d + 2) as usize].to_vec());
        let mut k = -d;
        while k <= d {
            let mut x = if k == -d || (k != d && v[(off + k - 1) as usize] < v[(off + k + 1) as usize]) {
                v[(off + k + 1) as usize]
            } else {
                v[(off + k - 1) as usize] + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[(off + k) as usize] = x;
            if x >= n && y >= m {
                return Some(backtrack(a, b, &trace, d));
            }
            k += 2;
        }
    }
    None
}

fn backtrack(a: &[Line], b: &[Line], trace: &[Vec<isize>], dd: isize) -> Vec<(usize, usize)> {
    let mut rev = Vec::new();
    let (mut x, mut y) = (a.len() as isize, b.len() as isize);
    let mut d = dd;
    while d > 0 {
        let tv = &trace[d as usize];
        let at = |k: isize| tv[(k + d + 1) as usize];
        let k = x - y;
        let prev_k = if k == -d || (k != d && at(k - 1) < at(k + 1)) { k + 1 } else { k - 1 };
        let prev_x = at(prev_k);
        let prev_y = prev_x - prev_k;
        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            rev.push((x as usize, y as usize));
        }
        x = prev_x;
        y = prev_y;
        d -= 1;
    }
    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        rev.push((x as usize, y as usize));
    }
    rev.reverse();
    rev
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineSpan {
    pub lo: usize,
    pub hi: usize,
}

fn common_ends(a: &[Line], b: &[Line]) -> (usize, usize) {
    let mut p = 0;
    while p < a.len() && p < b.len() && a[p] == b[p] {
        p += 1;
    }
    let mut s = 0;
    while s < a.len() - p && s < b.len() - p && a[a.len() - 1 - s] == b[b.len() - 1 - s] {
        s += 1;
    }
    (p, s)
}

/// The changed line spans of after against before.
pub fn changed_line_spans(before: &[u8], after: &[u8]) -> Vec<LineSpan> {
    if before == after {
        return Vec::new();
    }
    let (a, b) = (split_keep(before), split_keep(after));
    let (p, s) = common_ends(&a, &b);
    let (aa, bb) = (&a[p..a.len() - s], &b[p..b.len() - s]);
    let blen = b.len() as isize;
    let clamp = |l: isize| -> isize {
        let mut l = l;
        if l > blen {
            l = blen;
        }
        if l < 1 {
            l = 1;
        }
        l
    };
    let Some(matched) = myers_matches(aa, bb) else {
        let lo = clamp(p as isize + 1);
        let mut hi = blen - s as isize;
        if hi < lo {
            hi = lo;
        }
        return vec![LineSpan { lo: lo as usize, hi: hi as usize }];
    };
    let mut spans: Vec<LineSpan> = Vec::new();
    let mut add = |lo: isize, hi: isize| {
        let (lo, mut hi) = (clamp(lo), clamp(hi));
        if hi < lo {
            hi = lo;
        }
        if let Some(last) = spans.last_mut() {
            if lo <= last.hi as isize + 1 {
                if hi > last.hi as isize {
                    last.hi = hi as usize;
                }
                return;
            }
        }
        spans.push(LineSpan { lo: lo as usize, hi: hi as usize });
    };
    let (mut x, mut y) = (0usize, 0usize);
    let p = p as isize;
    for (m0, m1) in matched.into_iter().chain(std::iter::once((aa.len(), bb.len()))) {
        if m0 > x || m1 > y {
            if m1 > y {
                add(p + y as isize + 1, p + m1 as isize);
            } else {
                add(p + y as isize + 1, p + y as isize + 1);
            }
        }
        x = m0 + 1;
        y = m1 + 1;
    }
    spans
}

pub struct Run {
    pub at: usize,
    pub removed: Vec<Vec<u8>>,
    pub added: Vec<Vec<u8>>,
}

fn trim_right_crlf(l: &[u8]) -> Vec<u8> {
    let mut e = l.len();
    while e > 0 && (l[e - 1] == b'\r' || l[e - 1] == b'\n') {
        e -= 1;
    }
    l[..e].to_vec()
}

/// The changed runs (removed and added lines at one place); None when the
/// edit is too large to match.
pub fn changed_runs(before: &[u8], after: &[u8]) -> Option<Vec<Run>> {
    if before == after {
        return Some(Vec::new());
    }
    let (a, b) = (split_keep(before), split_keep(after));
    let (p, s) = common_ends(&a, &b);
    let (aa, bb) = (&a[p..a.len() - s], &b[p..b.len() - s]);
    let matched = myers_matches(aa, bb)?;
    let mut runs = Vec::new();
    let (mut x, mut y) = (0usize, 0usize);
    for (m0, m1) in matched.into_iter().chain(std::iter::once((aa.len(), bb.len()))) {
        if m0 > x || m1 > y {
            runs.push(Run {
                at: p + y + 1,
                removed: aa[x..m0].iter().map(|l| trim_right_crlf(l)).collect(),
                added: bb[y..m1].iter().map(|l| trim_right_crlf(l)).collect(),
            });
        }
        x = m0 + 1;
        y = m1 + 1;
    }
    Some(runs)
}

#[cfg(test)]
#[path = "diff_tests.rs"]
mod cases;
