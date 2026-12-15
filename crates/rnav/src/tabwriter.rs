//! Aligned-column writer: rows are lines of tab-separated cells. Each column
//! is padded to the widest cell in its contiguous block plus two spaces; a
//! line without a tab ends the block for its columns.

use crate::textutil::rune_count;

#[derive(Default)]
pub struct TabWriter {
    buf: Vec<u8>,
}

impl TabWriter {
    pub fn new() -> Self {
        TabWriter::default()
    }

    pub fn write(&mut self, buf: &[u8]) {
        self.buf.extend_from_slice(buf);
    }

    pub fn finish(self) -> Vec<u8> {
        if self.buf.is_empty() {
            return Vec::new();
        }
        // Split into lines (keeping whether each was newline-terminated) and
        // split each line into tab-separated cells.
        let mut lines: Vec<(&[u8], bool)> = Vec::new();
        let mut start = 0;
        for (i, &c) in self.buf.iter().enumerate() {
            if c == b'\n' {
                lines.push((&self.buf[start..i], true));
                start = i + 1;
            }
        }
        if start < self.buf.len() {
            lines.push((&self.buf[start..], false));
        }
        let cells: Vec<Vec<&[u8]>> = lines.iter().map(|(l, _)| l.split(|&b| b == b'\t').collect()).collect();

        // pad[j][i] = total column width for row i's cell j (only while cell j
        // is a non-final cell, i.e. followed by a tab).
        let mut pad: Vec<Vec<Option<usize>>> = cells.iter().map(|c| vec![None; c.len()]).collect();
        let max_cols = cells.iter().map(Vec::len).max().unwrap_or(0);
        for col in 0..max_cols.saturating_sub(1) {
            let mut i = 0;
            while i < cells.len() {
                if cells[i].len() <= col + 1 {
                    i += 1;
                    continue;
                }
                let lo = i;
                let mut width = 0;
                while i < cells.len() && cells[i].len() > col + 1 {
                    width = width.max(rune_count(cells[i][col]));
                    i += 1;
                }
                let width = width + 2;
                for row in &mut pad[lo..i] {
                    row[col] = Some(width);
                }
            }
        }

        let mut out = Vec::with_capacity(self.buf.len() + 64);
        for (i, line) in cells.iter().enumerate() {
            for (j, cell) in line.iter().enumerate() {
                out.extend_from_slice(cell);
                if let Some(w) = pad[i].get(j).copied().flatten() {
                    let n = w.saturating_sub(rune_count(cell));
                    out.extend(std::iter::repeat_n(b' ', n));
                }
            }
            if lines[i].1 {
                out.push(b'\n');
            }
        }
        out
    }
}
