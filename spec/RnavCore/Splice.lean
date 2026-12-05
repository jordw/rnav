import Leanto

/-!
# Splicing one file

The pure core of `edit.Transaction.Commit` for one file: sort the file's
edits, validate their spans, and splice them into the file's bytes. Reading,
hashing, writing, fsync and rollback stay in Go.

The Go loop this replaces sorts the edits by descending start and splices
them one by one (`spliceRef` below models it exactly: `stepRef` is one
iteration). A closing whole-line deletion also consumes the blank lines
after it, LF (`"\n"`) or CRLF (`"\r\n"`), judged on the bytes as they are
when it is spliced (later edits already in). `splice` computes the same
bytes in one forward pass; since a `"\r"` and its `"\n"` may sit on either
side of an edit, it can hold a `"\r"` back until it sees what follows.
Replacements reach it already in the file's line ending (Go converts them).
-/

namespace RnavCore.Splice

/-- One edit: replace bytes `[start, stop)` with `repl`. `closeGap` marks a
whole-line deletion that also consumes the blank lines (`"\n"` or
`"\r\n"`) after it. -/
@[leanto] structure Edit where
  start : Nat
  stop : Nat
  repl : Array UInt8
  closeGap : Bool
  deriving Inhabited

/-- Why a file's edits are refused; nothing is written. -/
@[leanto] inductive SpliceError where
  /-- the span `[start, stop)` is reversed or past the end (`len` bytes) -/
  | outOfRange (start stop len : Nat)
  /-- `[start, stop)` overlaps the edit `[nextStart, nextStop)` after it -/
  | overlap (start stop nextStart nextStop : Nat)
  deriving Repr, DecidableEq

/-- The newline byte. -/
def nl : UInt8 := 10

/-- The carriage return byte (a CRLF line ends in `cr`, `nl`). -/
def cr : UInt8 := 13

/-! ## Order and validation -/

/-- Descending by start; stable, so edits with one start keep their order. -/
def sortDesc (es : List Edit) : List Edit :=
  es.mergeSort (fun a b => decide (b.start ≤ a.start))

/-- Two neighbours in descending order (`e` starts no later than `next`)
conflict: `e` runs past `next`'s start, or they start together and either
removes bytes (two pure insertions at one offset don't conflict). -/
def conflicts (e next : Edit) : Bool :=
  decide (e.stop > next.start) ||
    (e.start == next.start && (decide (e.stop > e.start) || decide (next.stop > next.start)))

/-- `[start, stop)` is a span of a `len`-byte file. -/
def inRange (e : Edit) (len : Nat) : Bool := decide (e.start ≤ e.stop) && decide (e.stop ≤ len)

/-- Validate edits sorted descending, as the Go loop does: for each edit,
its range, then its overlap with the one before it in the list. -/
def validate (len : Nat) : Option Edit → List Edit → Option SpliceError
  | _, [] => none
  | prev, e :: es =>
    if !inRange e len then some (.outOfRange e.start e.stop len)
    else match prev with
      | some next =>
        if conflicts e next then some (.overlap e.start e.stop next.start next.stop)
        else validate len (some e) es
      | none => validate len (some e) es

/-! ## The reference: the Go loop -/

/-- The span `[sb, eb)` is whole lines of `d`. -/
def wholeLines (d : List UInt8) (sb eb : Nat) : Bool :=
  (sb == 0 || d.getD (sb - 1) 0 == nl) && decide (eb > sb) && d.getD (eb - 1) 0 == nl

/-- Whether the edit's gap rule applies to `d`. -/
def closes (d : List UInt8) (e : Edit) : Bool :=
  e.closeGap && e.repl.isEmpty && wholeLines d e.start e.stop

/-- How many bytes at the front of `l` are blank lines, each `"\n"` or
`"\r\n"`: the Go loop's gap scan (`data[eb]=='\n'`: one byte; else
`data[eb]=='\r' && data[eb+1]=='\n'`: two; else stop). -/
def gapLen : List UInt8 → Nat
  | [] => 0
  | b :: r =>
    if b == nl then gapLen r + 1
    else match r with
      | c :: r' => if b == cr && c == nl then gapLen r' + 2 else 0
      | [] => 0

/-- One iteration of the Go loop: splice `e` into the current bytes, a
closing whole-line deletion also consuming the blank lines after it. -/
def stepRef (d : List UInt8) (e : Edit) : List UInt8 :=
  let eb := if closes d e then e.stop + gapLen (d.drop e.stop) else e.stop
  d.take e.start ++ e.repl.toList ++ d.drop eb

/-- The Go `Commit` loop for one file: sort descending, validate, splice
each in turn. -/
def spliceRef (d : List UInt8) (es : List Edit) : Except SpliceError (List UInt8) :=
  let s := sortDesc es
  match validate d.length none s with
  | some err => .error err
  | none => .ok (s.foldl stepRef d)

/-! ## The implementation: one forward pass -/

/-- Where the forward pass stands on blank lines. -/
@[leanto] inductive Gap where
  /-- copying bytes -/
  | copy
  /-- after a closing deletion: dropping blank lines -/
  | skip
  /-- dropping blank lines, with a `"\r"` held back: dropped if a `"\n"`
  comes next, kept otherwise -/
  | held
  deriving Inhabited, DecidableEq

/-- From `lo`, past the blank lines (`"\n"` or `"\r\n"`) below `hi`: the
first index that starts none (or `hi`). A `"\r"` at `hi - 1` is not passed:
its `"\n"` may come after `hi`. -/
def skipGap (src : Array UInt8) (lo hi : Nat) : Nat :=
  if lo < hi then
    if src.getD lo 0 == nl then skipGap src (lo + 1) hi
    else if src.getD lo 0 == cr && decide (lo + 1 < hi) && src.getD (lo + 1) 0 == nl then
      skipGap src (lo + 2) hi
    else lo
  else lo
termination_by hi - lo

/-- What the forward pass keeps of a segment `[lo, hi)`: a held `"\r"`
first (`crFirst`), then the bytes from `start` to `hi`; `next` is the state
after it. -/
@[leanto] structure Cut where
  crFirst : Bool
  start : Nat
  next : Gap
  deriving Inhabited

/-- `src[lo, hi)` in state `skip`: the bytes from the first that is no blank
line, or nothing (still `skip`), or nothing with a lone `"\r"` at the end
held back (`held`). -/
def cutSkip (src : Array UInt8) (lo hi : Nat) : Cut :=
  let p := skipGap src lo hi
  if p < hi then
    if p + 1 == hi && src.getD p 0 == cr then ⟨false, hi, .held⟩
    else ⟨false, p, .copy⟩
  else ⟨false, hi, .skip⟩

/-- What is kept of `src[lo, hi)` in state `g`. -/
def cut (src : Array UInt8) (g : Gap) (lo hi : Nat) : Cut :=
  match g with
  | .copy => ⟨false, lo, .copy⟩
  | .skip => cutSkip src lo hi
  | .held =>
    if lo < hi then
      if src.getD lo 0 == nl then cutSkip src (lo + 1) hi
      else ⟨true, lo, .copy⟩
    else ⟨false, hi, .held⟩

/-- Whether `e` is a whole-line deletion that closes the gap after it,
judged on the original bytes. -/
def closesAt (data : Array UInt8) (e : Edit) : Bool :=
  e.closeGap && e.repl.isEmpty &&
    ((e.start == 0 || data.getD (e.start - 1) 0 == nl) && decide (e.stop > e.start) &&
      data.getD (e.stop - 1) 0 == nl)

/-- The forward pass over edits in ascending order: copy the gap before each
edit, then its replacement. After a closing deletion, blank lines are
dropped (`Gap`) until a byte is kept. A held `"\r"` before another closing
deletion is kept: what follows that deletion never starts with `"\n"`. -/
def fwd (data : Array UInt8) (out : Array UInt8) (g : Gap) (pos : Nat) : List Edit → Array UInt8
  | [] =>
    let c := cut data g pos data.size
    let o := (if c.crFirst then out.push cr else out) ++ data.extract c.start data.size
    if c.next == .held then o.push cr else o
  | e :: es =>
    let c1 := cut data g pos e.start
    let o1 := (if c1.crFirst then out.push cr else out) ++ data.extract c1.start e.start
    let c2 := cut e.repl c1.next 0 e.repl.size
    let o2 := (if c2.crFirst then o1.push cr else o1) ++ e.repl.extract c2.start e.repl.size
    if closesAt data e then
      fwd data (if c2.next == .held then o2.push cr else o2) .skip e.stop es
    else fwd data o2 c2.next e.stop es

/-- Splice a file's edits into its bytes, or say why they are refused. -/
@[leanto] def splice (data : Array UInt8) (es : Array Edit) : Except SpliceError (Array UInt8) :=
  let s := sortDesc es.toList
  match validate data.size none s with
  | some err => .error err
  | none => .ok (fwd data (Array.emptyWithCapacity data.size) .copy 0 s.reverse)

end RnavCore.Splice
