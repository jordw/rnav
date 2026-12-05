import Leanto

/-!
# Splicing one file

The pure core of `edit.Transaction.Commit` for one file: sort the file's
edits, validate their spans, and splice them into the file's bytes. Reading,
hashing, writing, fsync and rollback stay in Go.

The Go loop this replaces sorts the edits by descending start and splices
them one by one (`spliceRef` below models it exactly: `stepRef` is one
iteration). `splice` computes the same bytes in one forward pass.
-/

namespace RnavCore.Splice

/-- One edit: replace bytes `[start, stop)` with `repl`. `closeGap` marks a
whole-line deletion that also consumes the blank lines after it. -/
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

/-- One iteration of the Go loop: splice `e` into the current bytes, a
closing whole-line deletion also consuming the newlines after it. -/
def stepRef (d : List UInt8) (e : Edit) : List UInt8 :=
  let eb := if closes d e then e.stop + ((d.drop e.stop).takeWhile (· == nl)).length else e.stop
  d.take e.start ++ e.repl.toList ++ d.drop eb

/-- The Go `Commit` loop for one file: sort descending, validate, splice
each in turn. -/
def spliceRef (d : List UInt8) (es : List Edit) : Except SpliceError (List UInt8) :=
  let s := sortDesc es
  match validate d.length none s with
  | some err => .error err
  | none => .ok (s.foldl stepRef d)

/-! ## The implementation: one forward pass -/

/-- From `lo`, the first index below `hi` whose byte is not a newline (or `hi`). -/
def skipNl (src : Array UInt8) (lo hi : Nat) : Nat :=
  if lo < hi then
    if src.getD lo 0 == nl then skipNl src (lo + 1) hi else lo
  else lo
termination_by hi - lo

/-- Whether `e` is a whole-line deletion that closes the gap after it,
judged on the original bytes. -/
def closesAt (data : Array UInt8) (e : Edit) : Bool :=
  e.closeGap && e.repl.isEmpty &&
    ((e.start == 0 || data.getD (e.start - 1) 0 == nl) && decide (e.stop > e.start) &&
      data.getD (e.stop - 1) 0 == nl)

/-- The forward pass over edits in ascending order: copy the gap before each
edit, then its replacement. While `skip` is set (after a closing deletion),
leading newlines are dropped; it stays set until a byte is kept. -/
def fwd (data : Array UInt8) (out : Array UInt8) (skip : Bool) (pos : Nat) : List Edit → Array UInt8
  | [] =>
    let lo := if skip then skipNl data pos data.size else pos
    out ++ data.extract lo data.size
  | e :: es =>
    let lo1 := if skip then skipNl data pos e.start else pos
    let out1 := out ++ data.extract lo1 e.start
    let skip1 := skip && decide (e.start ≤ lo1)
    let lo2 := if skip1 then skipNl e.repl 0 e.repl.size else 0
    let out2 := out1 ++ e.repl.extract lo2 e.repl.size
    let skip2 := skip1 && decide (e.repl.size ≤ lo2)
    fwd data out2 (skip2 || closesAt data e) e.stop es

/-- Splice a file's edits into its bytes, or say why they are refused. -/
@[leanto] def splice (data : Array UInt8) (es : Array Edit) : Except SpliceError (Array UInt8) :=
  let s := sortDesc es.toList
  match validate data.size none s with
  | some err => .error err
  | none => .ok (fwd data (Array.emptyWithCapacity data.size) false 0 s.reverse)

end RnavCore.Splice
