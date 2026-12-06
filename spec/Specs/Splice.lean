import RnavCore.Splice

/-!
# Spec: splicing one file

What `splice` (the generated code) does with a file's bytes and its edits,
for every file and every list of edits:

- it computes exactly what the reference loop computed (`spliceRef`: reverse,
  stable-sort by descending start, validate, splice one by one from the
  end, a closing whole-line deletion also taking the blank lines after it,
  `"\n"` or `"\r\n"`, up to the next edit);
- it refuses exactly the edit lists with a span out of range or two
  overlapping edits;
- what it writes is the file's bytes outside the edits, in order, with each
  edit's replacement in its place, edits at one offset in the order they
  were given; a whole-line deletion may also take the blank lines after it,
  and only those of the file before the next edit (never another edit's
  text);
- splicing from the end equals splicing from the front with each later
  offset shifted by what the earlier edits added or removed;
- closing the gap after a deleted line removes only whole blank lines
  (`"\n"` or `"\r\n"`, never half of one) and never joins two lines, in the
  loop's step and in the generated splice.
-/

namespace RnavCore.Splice.Spec
open RnavCore.Splice

/-- Two edits overlap: the one starting first runs past the other's start,
or they start at the same offset and either removes bytes. (Two insertions
at one offset don't overlap, nor do edits that only touch.) -/
def Overlap (a b : Edit) : Prop :=
  (a.start ≤ b.start ∧ (b.start < a.stop ∨ (a.start = b.start ∧ (a.start < a.stop ∨ b.start < b.stop)))) ∨
  (b.start ≤ a.start ∧ (a.start < b.stop ∨ (b.start = a.start ∧ (b.start < b.stop ∨ a.start < a.stop))))

/-- The file's bytes from `pos` on, with the edits (in ascending order, from
`pos` on) spliced in: the bytes up to each edit, its replacement, and so on,
then the rest of the file. -/
def interleave (d : List UInt8) (pos : Nat) : List Edit → List UInt8
  | [] => d.drop pos
  | e :: es => (d.drop pos).take (e.start - pos) ++ e.repl.toList ++ interleave d e.stop es

/-- `e` with its offsets moved by `delta`. -/
def shift (e : Edit) (delta : Int) : Edit :=
  { e with start := (e.start + delta).toNat, stop := (e.stop + delta).toNat }

/-- Splice edits front to back, each at its original offsets moved by what
the edits before it added or removed. -/
def sequential (d : List UInt8) (delta : Int) : List Edit → List UInt8
  | [] => d
  | e :: es =>
    sequential (stepRef d.length d (shift e delta)) (delta + e.repl.size - (e.stop - e.start : Nat)) es

/-- Edits in ascending order with no two overlapping, all within a file of
`len` bytes: each starts at or after the end of the one before. -/
def Ascending (len : Nat) : Nat → List Edit → Prop
  | pos, [] => pos ≤ len
  | pos, e :: es => pos ≤ e.start ∧ e.start ≤ e.stop ∧ Ascending len e.stop es

/-- The generated splice is the reference loop (`spliceRef`), on every input:
the same bytes, or the same refusal. -/
def sameAsGoLoop : Prop :=
  ∀ (data : Array UInt8) (es : Array Edit),
    (splice data es).map Array.toList = spliceRef data.toList es.toList

/-- A file's edits are applied exactly when every span is in range and no
two overlap; otherwise nothing is (the result is an error, and rnav writes
nothing). -/
def appliedIffValid : Prop :=
  ∀ (data : Array UInt8) (es : Array Edit),
    (∃ out, splice data es = .ok out) ↔
      ((∀ e ∈ es, e.start ≤ e.stop ∧ e.stop ≤ data.size) ∧
        es.toList.Pairwise (fun a b => ¬ Overlap a b))

/-- Overlapping edits are refused. -/
def overlapRefused : Prop :=
  ∀ (data : Array UInt8) (es : Array Edit) (i j : Nat) (hi : i < es.size) (hj : j < es.size),
    i ≠ j → Overlap es[i] es[j] → ∃ err, splice data es = .error err

/-- `L` is the edits `es` sorted by start, those at one offset in the order
they were given in `es`. -/
def InOrder (L es : List Edit) : Prop :=
  L.Perm es ∧ L.Pairwise (fun a b => a.start ≤ b.start) ∧
    ∀ n, L.filter (fun e => e.start == n) = es.filter (fun e => e.start == n)

/-- Changes exactly what was voted: with no whole-line deletions, the result
is the file's bytes outside the edits, unchanged and in order, with each
edit's replacement in its place. The order is the edits sorted by start;
edits at one offset (insertions) in the order they were given. -/
def changesOnlyEdits : Prop :=
  ∀ (data : Array UInt8) (es : Array Edit) (out : Array UInt8),
    (∀ e ∈ es, e.closeGap = false) → splice data es = .ok out →
      ∃ L, InOrder L es.toList ∧ out.toList = interleave data.toList 0 L

/-- Splicing back to front (the reference loop, and so `splice`) equals splicing
front to back with shifted offsets, for ascending non-overlapping literal
edits. -/
def reverseIsSequential : Prop :=
  ∀ (d : List UInt8) (L : List Edit),
    Ascending d.length 0 L → (∀ e ∈ L, e.closeGap = false) →
      loopRef d.length d L.reverse = sequential d 0 L

/-- Blank lines: each a `"\n"` or a `"\r\n"`. -/
inductive BlankLines : List UInt8 → Prop
  | nil : BlankLines []
  | lf {r : List UInt8} : BlankLines r → BlankLines (nl :: r)
  | crlf {r : List UInt8} : BlankLines r → BlankLines (cr :: nl :: r)

/-- Closing the gap never joins two lines and stops at the next edit: when a
deletion closes, it removes its span and then only whole blank lines
(`"\n"` or `"\r\n"`, never the `"\r"` of a CRLF without its `"\n"`) that end
by `lim`, the start of the next edit (where that edit's own bytes begin),
and the kept bytes meet at a line boundary: before them the start of the
file or a newline, after them the rest of the file from the start of a
line. -/
def closeGapJoinsNoLines : Prop :=
  ∀ (lim : Nat) (d : List UInt8) (e : Edit), e.stop ≤ lim → lim ≤ d.length → closes d e = true →
    ∃ k, stepRef lim d e = d.take e.start ++ d.drop (e.stop + k) ∧
      BlankLines ((d.drop e.stop).take k) ∧ e.stop + k ≤ lim ∧
      (e.start = 0 ∨ d[e.start - 1]? = some nl) ∧
      d[e.stop + k - 1]? = some nl

/-- The same for the generated splice, stated without the model: a
whole-line deletion with `closeGap` (no replacement; it starts the file or
follows a newline and ends with one) applies, and the file comes out as the
bytes before it, then the bytes after it minus some whole blank lines, cut
right after a newline. -/
def deleteLinesNeverJoins : Prop :=
  ∀ (data : Array UInt8) (e : Edit),
    e.closeGap = true → e.repl.size = 0 → e.start < e.stop → e.stop ≤ data.size →
    (e.start = 0 ∨ data[e.start - 1]? = some nl) → data[e.stop - 1]? = some nl →
      ∃ k out, splice data #[e] = .ok out ∧
        out.toList = data.toList.take e.start ++ data.toList.drop (e.stop + k) ∧
        BlankLines ((data.toList.drop e.stop).take k) ∧ e.stop + k ≤ data.size ∧
        data[e.stop + k - 1]? = some nl

/-- A deletion that is not whole lines (or not a deletion) changes exactly
its span, keeping its line break. -/
def noCloseExactSpan : Prop :=
  ∀ (lim : Nat) (d : List UInt8) (e : Edit), closes d e = false →
    stepRef lim d e = d.take e.start ++ e.repl.toList ++ d.drop e.stop

/-- `interleave`, each edit also dropping the bytes of the file after it
that `ks` (one count per edit) says. -/
def interleaveGaps (d : List UInt8) (pos : Nat) : List Edit → List Nat → List UInt8
  | [], _ => d.drop pos
  | e :: es, ks =>
    (d.drop pos).take (e.start - pos) ++ e.repl.toList ++ interleaveGaps d (e.stop + ks.headD 0) es ks.tail

/-- The `k` bytes dropped after `e` are nothing, or `e` is a whole-line
deletion with `closeGap` (no replacement; it starts the file or follows a
newline and ends with one) and they are whole blank lines of the file that
end by `next`, where the next edit starts. -/
def GapOK (d : List UInt8) (e : Edit) (next k : Nat) : Prop :=
  k = 0 ∨
    (e.closeGap = true ∧ e.repl.size = 0 ∧ e.start < e.stop ∧
      (e.start = 0 ∨ d[e.start - 1]? = some nl) ∧ d[e.stop - 1]? = some nl ∧
      e.stop + k ≤ next ∧ BlankLines ((d.drop e.stop).take k))

/-- `GapOK` for each edit of an ascending list, `next` being the start of
the edit after it (the file's end for the last). -/
def GapsOK (d : List UInt8) : List Edit → List Nat → Prop
  | [], _ => True
  | [e], ks => GapOK d e d.length (ks.headD 0)
  | e :: n :: es, ks => GapOK d e n.start (ks.headD 0) ∧ GapsOK d (n :: es) ks.tail

/-- Changes exactly what was voted, whole-line deletions included: the
result is the file's bytes outside the edits, in order, with each edit's
replacement in its place, whole (the edits sorted by start, those at one
offset in the order they were given); after a whole-line deletion with
`closeGap` some blank lines of the file may be dropped too, but only before
the next edit starts, so no edit's replacement is ever consumed. -/
def changesOnlyEditsAndGaps : Prop :=
  ∀ (data : Array UInt8) (es : Array Edit) (out : Array UInt8),
    splice data es = .ok out →
      ∃ L ks, InOrder L es.toList ∧ GapsOK data.toList L ks ∧
        out.toList = interleaveGaps data.toList 0 L ks

end RnavCore.Splice.Spec
