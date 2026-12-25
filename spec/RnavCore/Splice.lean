import Leanto

/-!
# Splicing one file

The pure core of a transaction's commit for one file: sort the file's
edits, validate their spans, and splice them into the file's bytes. Reading,
hashing, writing, fsync and rollback stay in the caller (crates/rnav).

The reference loop reverses the edits, stable-sorts them by
descending start and splices them one by one (`spliceRef` below models it
exactly: `stepRef` is one iteration), so edits at one offset land in the
order they were added. A closing whole-line deletion also consumes the
blank lines after it, LF (`"\n"`) or CRLF (`"\r\n"`), but only up to the
start of the next edit: past it are that edit's bytes, and a blank line it
inserts is kept. `splice` computes the same bytes in one forward pass.
Replacements reach it already in the file's line ending (the caller converts).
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

/-- Validate edits sorted descending, as the reference loop does: for each edit,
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

/-! ## The reference loop -/

/-- The span `[sb, eb)` is whole lines of `d`. -/
def wholeLines (d : List UInt8) (sb eb : Nat) : Bool :=
  (sb == 0 || d.getD (sb - 1) 0 == nl) && decide (eb > sb) && d.getD (eb - 1) 0 == nl

/-- Whether the edit's gap rule applies to `d`. -/
def closes (d : List UInt8) (e : Edit) : Bool :=
  e.closeGap && e.repl.isEmpty && wholeLines d e.start e.stop

/-- How many bytes at the front of `l` are blank lines, each `"\n"` or
`"\r\n"`: the reference loop's gap scan (`data[eb]=='\n'`: one byte; else
`data[eb]=='\r' && data[eb+1]=='\n'`: two; else stop). -/
def gapLen : List UInt8 → Nat
  | [] => 0
  | b :: r =>
    if b == nl then gapLen r + 1
    else match r with
      | c :: r' => if b == cr && c == nl then gapLen r' + 2 else 0
      | [] => 0

/-- One iteration of the reference loop: splice `e` into the current bytes, a
closing whole-line deletion also consuming the blank lines after it that
lie below `lim` (the start of the next edit, or the end of the file: past
it the bytes are another edit's, already spliced). -/
def stepRef (lim : Nat) (d : List UInt8) (e : Edit) : List UInt8 :=
  let eb := if closes d e then e.stop + gapLen ((d.drop e.stop).take (lim - e.stop)) else e.stop
  d.take e.start ++ e.repl.toList ++ d.drop eb

/-- The reference loop over edits sorted descending: each edit's gap stops at the
start of the edit spliced before it (`lim`; the file's length for the
first). -/
def loopRef : Nat → List UInt8 → List Edit → List UInt8
  | _, d, [] => d
  | lim, d, e :: es => loopRef e.start (stepRef lim d e) es

/-- The reference commit loop for one file: reverse the edits, sort them
descending (stably, so at one offset the edit added last comes first and
the edits land in the order they were added), validate, splice each in
turn. -/
def spliceRef (d : List UInt8) (es : List Edit) : Except SpliceError (List UInt8) :=
  let s := sortDesc es.reverse
  match validate d.length none s with
  | some err => .error err
  | none => .ok (loopRef d.length d s)

/-! ## The implementation: one forward pass -/

/-- Helper for `skipGap`, structurally recursive on the remaining distance `rem = hi - lo`. -/
def skipGapAux (src : Array UInt8) (lo : Nat) : Nat → Nat
  | 0 => lo
  | rem + 1 =>
    if src.getD lo 0 == nl then skipGapAux src (lo + 1) rem
    else match rem with
      | rem' + 1 =>
        if src.getD lo 0 == cr && src.getD (lo + 1) 0 == nl then
          skipGapAux src (lo + 2) rem'
        else lo
      | 0 => lo

/-- From `lo`, past the blank lines (`"\n"` or `"\r\n"`) below `hi`: the
first index that starts none (or `hi`). A `"\r"` at `hi - 1` is not passed:
its `"\n"` would be at or past `hi`. -/
def skipGap (src : Array UInt8) (lo hi : Nat) : Nat :=
  skipGapAux src lo (hi - lo)

/-- Whether `e` is a whole-line deletion that closes the gap after it,
judged on the original bytes. -/
def closesAt (data : Array UInt8) (e : Edit) : Bool :=
  e.closeGap && e.repl.isEmpty &&
    ((e.start == 0 || data.getD (e.start - 1) 0 == nl) && decide (e.stop > e.start) &&
      data.getD (e.stop - 1) 0 == nl)

/-- Where the gap after an edit must stop: the start of the next edit
(ascending), or `len`, the end of the file. -/
def nextStart (len : Nat) : List Edit → Nat
  | [] => len
  | n :: _ => n.start

/-- The forward pass over edits in ascending order: copy the bytes before
each edit, then its replacement; after a closing deletion, continue past
the blank lines of the original bytes up to the next edit. -/
def fwd (data : Array UInt8) (out : Array UInt8) (pos : Nat) : List Edit → Array UInt8
  | [] => out ++ data.extract pos data.size
  | e :: es =>
    let o := out ++ data.extract pos e.start ++ e.repl
    let p := if closesAt data e then skipGap data e.stop (nextStart data.size es) else e.stop
    fwd data o p es

/-- Splice a file's edits (in the order they were added) into its bytes, or
say why they are refused. -/
@[leanto] def splice (data : Array UInt8) (es : Array Edit) : Except SpliceError (Array UInt8) :=
  let s := sortDesc es.toList.reverse
  match validate data.size none s with
  | some err => .error err
  | none => .ok (fwd data #[] 0 s.reverse)

end RnavCore.Splice
