//! Port of Go's text/tabwriter for the configuration rnav uses:
//! NewWriter(out, minwidth 0, tabwidth 4, padding 2, padchar ' ', flags 0).
//! Faithful to Go's algorithm (cells, column blocks, recursive format,
//! Escape '\xff' handling, '\f' flush, width in runes).

use crate::gocompat::rune_count;

#[derive(Clone, Copy, Default)]
struct Cell {
    size: usize,
    width: usize,
    htab: bool,
}

pub struct TabWriter {
    out: Vec<u8>,
    minwidth: usize,
    padding: usize,
    buf: Vec<u8>,
    pos: usize,
    cell: Cell,
    end_char: u8,
    lines: Vec<Vec<Cell>>,
    widths: Vec<usize>,
}

const ESCAPE: u8 = 0xff;

impl TabWriter {
    pub fn new() -> Self {
        let mut w = TabWriter {
            out: Vec::new(),
            minwidth: 0,
            padding: 2,
            buf: Vec::new(),
            pos: 0,
            cell: Cell::default(),
            end_char: 0,
            lines: Vec::new(),
            widths: Vec::new(),
        };
        w.reset();
        w
    }

    fn reset(&mut self) {
        self.buf.clear();
        self.pos = 0;
        self.cell = Cell::default();
        self.end_char = 0;
        self.lines.clear();
        self.widths.clear();
        self.lines.push(Vec::new());
    }

    fn write_padding(&mut self, textw: usize, cellw: usize) {
        if cellw > textw {
            self.out.extend(std::iter::repeat(b' ').take(cellw - textw));
        }
    }

    fn write_lines(&mut self, pos0: usize, line0: usize, line1: usize) -> usize {
        let mut pos = pos0;
        for i in line0..line1 {
            let line = std::mem::take(&mut self.lines[i]);
            for (j, c) in line.iter().enumerate() {
                if c.size == 0 {
                    if j < self.widths.len() {
                        let w = self.widths[j];
                        self.write_padding(c.width, w);
                    }
                } else {
                    self.out.extend_from_slice(&self.buf[pos..pos + c.size]);
                    pos += c.size;
                    if j < self.widths.len() {
                        let w = self.widths[j];
                        self.write_padding(c.width, w);
                    }
                }
            }
            self.lines[i] = line;
            if i + 1 == self.lines.len() {
                let sz = self.cell.size;
                self.out.extend_from_slice(&self.buf[pos..pos + sz]);
                pos += sz;
            } else {
                self.out.push(b'\n');
            }
        }
        pos
    }

    fn format(&mut self, pos0: usize, mut line0: usize, line1: usize) -> usize {
        let mut pos = pos0;
        let column = self.widths.len();
        let mut this = line0;
        while this < line1 {
            let ln = self.lines[this].len();
            if column + 1 >= ln {
                this += 1;
                continue;
            }
            pos = self.write_lines(pos, line0, this);
            line0 = this;
            let mut width = self.minwidth;
            while this < line1 {
                let line = &self.lines[this];
                if column + 1 >= line.len() {
                    break;
                }
                let c = line[column];
                let w = c.width + self.padding;
                if w > width {
                    width = w;
                }
                this += 1;
            }
            self.widths.push(width);
            pos = self.format(pos, line0, this);
            self.widths.pop();
            line0 = this;
        }
        self.write_lines(pos, line0, line1)
    }

    fn append(&mut self, text: &[u8]) {
        self.buf.extend_from_slice(text);
        self.cell.size += text.len();
    }

    fn update_width(&mut self) {
        self.cell.width += rune_count(&self.buf[self.pos..]);
        self.pos = self.buf.len();
    }

    fn terminate_cell(&mut self, htab: bool) -> usize {
        self.cell.htab = htab;
        let c = self.cell;
        let line = self.lines.last_mut().unwrap();
        line.push(c);
        self.cell = Cell::default();
        line.len()
    }

    fn end_escape(&mut self) {
        if self.end_char == ESCAPE {
            self.update_width();
            self.cell.width = self.cell.width.wrapping_sub(2);
        }
        self.pos = self.buf.len();
        self.end_char = 0;
    }

    fn flush_no_defers(&mut self) {
        if self.cell.size > 0 {
            if self.end_char != 0 {
                self.end_escape();
            }
            self.terminate_cell(false);
        }
        let n = self.lines.len();
        self.format(0, 0, n);
        self.reset();
    }

    pub fn write(&mut self, buf: &[u8]) {
        let mut n = 0;
        for (i, &ch) in buf.iter().enumerate() {
            if self.end_char == 0 {
                match ch {
                    b'\t' | 0x0b | b'\n' | 0x0c => {
                        self.append(&buf[n..i]);
                        self.update_width();
                        n = i + 1;
                        let ncells = self.terminate_cell(ch == b'\t');
                        if ch == b'\n' || ch == 0x0c {
                            self.lines.push(Vec::new());
                            if ch == 0x0c || ncells == 1 {
                                self.flush_no_defers();
                            }
                        }
                    }
                    ESCAPE => {
                        self.append(&buf[n..i]);
                        self.update_width();
                        n = i;
                        self.end_char = ESCAPE;
                    }
                    _ => {}
                }
            } else if ch == self.end_char {
                let j = i + 1;
                self.append(&buf[n..j]);
                n = i + 1;
                self.end_escape();
            }
        }
        self.append(&buf[n..]);
    }

    /// Flush and return everything written.
    pub fn finish(mut self) -> Vec<u8> {
        self.flush_no_defers();
        self.out
    }
}
