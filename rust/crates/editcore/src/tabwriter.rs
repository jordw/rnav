//! Go's text/tabwriter as rnav configures it for `plan replace`:
//! `tabwriter.NewWriter(w, 0, 4, 2, ' ', 0)` (minwidth 0, padding 2, pad with
//! spaces, no flags), written to once and flushed once.
//!
//! Cells end at '\t' or '\v'; a line's last cell is not aligned. Columns are
//! aligned over blocks of consecutive lines that have a cell in that column
//! (Writer.format). Escape (0xff) brackets are passed through unsplit and
//! their two 0xff bytes are not counted. '\f' ends a line and flushes, so
//! blocks never span it; it is written as '\n' like Go does.

use crate::gostr::decode_rune;

#[derive(Clone, Default)]
struct Cell {
    text: Vec<u8>,
    width: usize,
    htab: bool,
}

fn rune_count(b: &[u8]) -> usize {
    let mut i = 0;
    let mut n = 0;
    while i < b.len() {
        let (_, w) = decode_rune(&b[i..]);
        i += w.max(1);
        n += 1;
    }
    n
}

pub fn tabwrite(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut lines: Vec<Vec<Cell>> = vec![Vec::new()];
    let mut cell = Cell::default();
    let mut escapes = 0usize; // escapes opened in this cell
    let mut in_escape = false;

    fn finish(cell: &mut Cell, escapes: &mut usize, htab: bool) -> Cell {
        let mut c = std::mem::take(cell);
        let w = rune_count(&c.text);
        c.width = w.saturating_sub(2 * *escapes);
        c.htab = htab;
        *escapes = 0;
        c
    }

    for &ch in input {
        if in_escape {
            cell.text.push(ch);
            if ch == 0xff {
                in_escape = false;
            }
            continue;
        }
        match ch {
            b'\t' | b'\x0b' => {
                let c = finish(&mut cell, &mut escapes, ch == b'\t');
                lines.last_mut().unwrap().push(c);
            }
            b'\n' | b'\x0c' => {
                let c = finish(&mut cell, &mut escapes, false);
                lines.last_mut().unwrap().push(c);
                lines.push(Vec::new());
                if ch == b'\x0c' {
                    flush(&mut out, &lines);
                    lines = vec![Vec::new()];
                }
            }
            0xff => {
                cell.text.push(ch);
                escapes += 1;
                in_escape = true;
            }
            _ => cell.text.push(ch),
        }
    }
    if !cell.text.is_empty() {
        let c = finish(&mut cell, &mut escapes, false);
        lines.last_mut().unwrap().push(c);
    }
    flush(&mut out, &lines);
    out
}

fn flush(out: &mut Vec<u8>, lines: &[Vec<Cell>]) {
    let mut widths = Vec::new();
    format(out, lines, &mut widths, 0, lines.len());
}

fn format(out: &mut Vec<u8>, lines: &[Vec<Cell>], widths: &mut Vec<usize>, mut line0: usize, line1: usize) {
    let column = widths.len();
    let mut this = line0;
    while this < line1 {
        if column + 1 >= lines[this].len() {
            this += 1;
            continue;
        }
        write_lines(out, lines, widths, line0, this);
        line0 = this;
        let mut width = 0usize;
        while this < line1 {
            let line = &lines[this];
            if column + 1 >= line.len() {
                break;
            }
            let w = line[column].width + 2;
            if w > width {
                width = w;
            }
            this += 1;
        }
        widths.push(width);
        format(out, lines, widths, line0, this);
        widths.pop();
        line0 = this;
    }
    write_lines(out, lines, widths, line0, line1);
}

fn write_lines(out: &mut Vec<u8>, lines: &[Vec<Cell>], widths: &[usize], line0: usize, line1: usize) {
    for i in line0..line1 {
        for (j, c) in lines[i].iter().enumerate() {
            out.extend_from_slice(&c.text);
            if j < widths.len() && widths[j] > c.width {
                out.extend(std::iter::repeat_n(b' ', widths[j] - c.width));
            }
        }
        if i + 1 != lines.len() {
            out.push(b'\n');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aligns() {
        let got = tabwrite(b"a:1\tx\nlonger:22\ty\tz\n");
        assert_eq!(String::from_utf8(got).unwrap(), "a:1        x\nlonger:22  y  z\n");
    }
}
