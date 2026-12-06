//! Routing around the generated splice's quadratic close-gap path
//! (docs/port/README.md known issues, SPIKE-editcore.md; SPIKE-step4c-rename.md
//! has the argument and the benchmark).
//!
//! leanto's Rust backend turns Splice.lean's `fwd` recursion into a loop
//! that, for every edit that closes a gap, evaluates `nextStart` on
//! `x.clone().skip(i + 1)`: a copy of the rest of the edit list. A file with
//! k close-gap deletions (a `drop --match` sweep) costs O(k²) edit clones
//! (50k: ~36 s). Generated code is never edited by hand, so rnav calls the
//! generated `splice` on pieces of the file instead, each with a bounded
//! number of edits, and concatenates the pieces. The generated function and
//! its proved properties are used unchanged; what this module adds is the
//! decomposition, valid under conditions it checks first:
//!
//! 1. The edits are valid for the whole file: every span in range and no
//!    two conflicting (Splice.lean's `inRange` and `conflicts`, checked on
//!    the start-sorted list; for equal starts `conflicts` is symmetric, so
//!    the verdict does not depend on their order). Otherwise the whole call
//!    goes to the generated splice, which reports Go's error.
//! 2. A piece boundary b is the start of an edit, strictly after the
//!    previous edit's start (equal starts, insertions at one point, stay in
//!    one piece, in their original relative order: the generated merge sort
//!    is stable, so it orders them as it would in the whole list), and b is
//!    0 or follows a '\n' (`closesAt` looks at the byte before an edit and,
//!    at a piece's offset 0, takes "line start" for granted; with this
//!    condition that is the same answer the whole file gives).
//!
//! Under 1 and 2 the whole-file `fwd` and the per-piece runs see the same
//! bytes: every edit's span, and the byte before it, lie inside its piece
//! (validity: an edit stops at or before the next one's start); the gap
//! skip after a piece's last edit is bounded by `nextStart`, which is the
//! next piece's first start, the piece's end, in both; and the bytes between
//! edits are copied by the piece that holds them. The pieces' outputs
//! therefore concatenate to the whole-file output. `tests` checks this
//! against the unsplit splice on random edit lists (close gaps, blank runs,
//! CRLF, insertions at one point, edits at 0 and at the end, invalid lists).

/// The most edits one call to the generated splice gets.
pub const PIECE: usize = 64;

/// (start, stop, replacement, close_gap): txn's edit tuple.
pub type Edit = (u32, u32, Vec<u8>, bool);

/// Splice.lean's `conflicts e next` for e before next in start order.
fn conflicts(e: &Edit, next: &Edit) -> bool {
    next.0 < e.1 || (e.0 == next.0 && (e.0 < e.1 || next.0 < next.1))
}

/// The pieces to splice separately: (byte range of the file, its edits
/// rebased to the range, in their original relative order). None when the
/// whole list should go to the generated splice in one call: few edits,
/// fewer than two close-gap edits (only those take the quadratic path), or
/// a list the splice refuses (it reports the error itself).
pub fn pieces(data: &[u8], edits: &[Edit], piece: usize) -> Option<Vec<(usize, usize, Vec<Edit>)>> {
    if edits.len() <= piece || edits.iter().filter(|e| e.3).count() < 2 {
        return None;
    }
    let len = data.len() as u64;
    if edits.iter().any(|e| !(e.0 <= e.1 && e.1 as u64 <= len)) {
        return None;
    }
    let mut order: Vec<usize> = (0..edits.len()).collect();
    order.sort_by_key(|&i| edits[i].0); // stable
    if order.windows(2).any(|w| conflicts(&edits[w[0]], &edits[w[1]])) {
        return None;
    }
    // Cut before order[j] when the piece is full and the cut is allowed.
    let mut cuts = vec![0usize]; // indices into order where a piece starts
    let mut last = 0;
    for j in 1..order.len() {
        let b = edits[order[j]].0 as usize;
        let ok = edits[order[j - 1]].0 < edits[order[j]].0 && (b == 0 || data[b - 1] == b'\n');
        if ok && j - last >= piece {
            cuts.push(j);
            last = j;
        }
    }
    if cuts.len() == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(cuts.len());
    for (k, &c) in cuts.iter().enumerate() {
        let end_j = cuts.get(k + 1).copied().unwrap_or(order.len());
        let lo = if k == 0 { 0 } else { edits[order[c]].0 as usize };
        let hi = if k + 1 < cuts.len() { edits[order[end_j]].0 as usize } else { data.len() };
        let mut idx: Vec<usize> = order[c..end_j].to_vec();
        idx.sort_unstable(); // original relative order
        let es = idx
            .into_iter()
            .map(|i| {
                let e = &edits[i];
                (e.0 - lo as u32, e.1 - lo as u32, e.2.clone(), e.3)
            })
            .collect();
        out.push((lo, hi, es));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::txn::splice_file;

    /// A small deterministic PRNG (xorshift).
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> u64 {
            if n == 0 {
                0
            } else {
                self.next() % n
            }
        }
    }

    fn line_starts(d: &[u8]) -> Vec<usize> {
        let mut v = vec![0];
        v.extend(d.iter().enumerate().filter(|(_, &c)| c == b'\n').map(|(i, _)| i + 1));
        v.retain(|&s| s <= d.len());
        v
    }

    fn random_case(r: &mut Rng) -> (Vec<u8>, Vec<Edit>) {
        let mut data = Vec::new();
        let nlines = r.below(120) + 1;
        let crlf = r.below(4) == 0;
        for _ in 0..nlines {
            match r.below(5) {
                0 | 1 => {} // blank line
                _ => {
                    for _ in 0..r.below(6) + 1 {
                        data.push(b'a' + r.below(3) as u8);
                    }
                }
            }
            if crlf && r.below(3) != 0 {
                data.push(b'\r');
            }
            data.push(b'\n');
        }
        if r.below(3) == 0 {
            data.extend_from_slice(b"tail"); // no final newline
        }
        let starts = line_starts(&data);
        let mut edits: Vec<Edit> = Vec::new();
        let n = r.below(200) + 1;
        for _ in 0..n {
            let kind = r.below(10);
            if kind < 6 {
                // a whole-line close-gap deletion (drop)
                let a = r.below(starts.len() as u64) as usize;
                let b = (a + 1 + r.below(2) as usize).min(starts.len());
                let s = starts[a];
                let e = if b < starts.len() { starts[b] } else { data.len() };
                edits.push((s as u32, e as u32, Vec::new(), true));
            } else if kind == 7 {
                // a close-gap deletion from mid-line through the end of a line
                let a = r.below(starts.len() as u64) as usize;
                if a + 1 < starts.len() && starts[a + 1] > starts[a] + 1 {
                    let s = starts[a] + 1 + r.below((starts[a + 1] - starts[a] - 1) as u64) as usize;
                    edits.push((s as u32, starts[a + 1] as u32, Vec::new(), true));
                }
            } else if kind < 8 {
                // an insertion at a line start (zero length)
                let s = starts[r.below(starts.len() as u64) as usize];
                edits.push((s as u32, s as u32, vec![b'0' + r.below(10) as u8], false));
            } else if kind == 8 {
                // a mid-line replacement
                let s = r.below(data.len() as u64 + 1) as usize;
                let e = (s + r.below(3) as usize).min(data.len());
                edits.push((s as u32, e as u32, b"R".to_vec(), r.below(2) == 0));
            } else {
                // out of range now and then
                edits.push((data.len() as u32, data.len() as u32 + r.below(2) as u32, Vec::new(), true));
            }
        }
        // Mostly keep a valid subset, so the pieces path runs.
        if r.below(5) != 0 {
            let mut keep: Vec<Edit> = Vec::new();
            let mut sorted = edits.clone();
            sorted.sort_by_key(|e| e.0);
            for e in sorted {
                if e.1 as usize > data.len() {
                    continue;
                }
                // keep is start-sorted and e starts at or after each k
                if keep.iter().all(|k| !conflicts(k, &e)) {
                    keep.push(e);
                }
            }
            // shuffle
            for i in (1..keep.len()).rev() {
                let j = r.below(i as u64 + 1) as usize;
                keep.swap(i, j);
            }
            edits = keep;
        }
        (data, edits)
    }

    fn by_pieces(data: &[u8], edits: &[Edit], piece: usize) -> Option<Result<Vec<u8>, String>> {
        let ps = pieces(data, edits, piece)?;
        let mut out = Vec::new();
        for (lo, hi, es) in ps {
            match splice_file("f", data[lo..hi].to_vec(), &es) {
                Ok(o) => out.extend(o),
                Err(e) => return Some(Err(e)),
            }
        }
        Some(Ok(out))
    }

    #[test]
    fn pieces_equal_the_whole_splice() {
        let mut r = Rng(0x9e37_79b9_7f4a_7c15);
        let (mut split, mut total) = (0, 0);
        for _ in 0..4000 {
            let (data, edits) = random_case(&mut r);
            let whole = splice_file("f", data.clone(), &edits);
            for piece in [1, 2, 3, 7] {
                total += 1;
                if let Some(got) = by_pieces(&data, &edits, piece) {
                    split += 1;
                    assert_eq!(got, whole, "piece {piece}, data {data:?}, edits {edits:?}");
                }
            }
        }
        assert!(split > total / 3, "the pieces path ran {split} of {total} times");
    }

    #[test]
    fn invalid_lists_are_not_split() {
        let data = b"a\nb\nc\nd\n".to_vec();
        let ok: Vec<Edit> = vec![(0, 2, vec![], true), (2, 4, vec![], true), (4, 6, vec![], true)];
        assert!(pieces(&data, &ok, 1).is_some());
        let overlap: Vec<Edit> = vec![(0, 3, vec![], true), (2, 4, vec![], true), (4, 6, vec![], true)];
        assert!(pieces(&data, &overlap, 1).is_none());
        let out_of_range: Vec<Edit> = vec![(0, 2, vec![], true), (2, 4, vec![], true), (6, 9, vec![], true)];
        assert!(pieces(&data, &out_of_range, 1).is_none());
    }
}
