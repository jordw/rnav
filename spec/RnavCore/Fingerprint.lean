import Leanto

/-!
# The plan fingerprint's input

`plan.Plan.Fingerprint` digests the ordered hunk sequence (sha256, first 12
hex digits) so that a positional vote binds to the ballot it was cast on.
This is the byte string it digests: per hunk the file, the offset and the
length in decimal, and the replacement, each followed by a NUL byte (Go's
`fmt.Fprintf(h, "%s\x00%d\x00%d\x00%s\x00", …)`). The hashing stays in Go.
-/

namespace RnavCore.Fingerprint

/-- What the fingerprint covers of a hunk. -/
@[leanto] structure FpHunk where
  file : Array UInt8
  offset : Nat
  len : Nat
  repl : Array UInt8

/-- `n` in decimal, as ASCII bytes. -/
def decimal (n : Nat) : List UInt8 :=
  if n < 10 then [(48 + n).toUInt8] else decimal (n / 10) ++ [(48 + n % 10).toUInt8]
termination_by n
decreasing_by omega

/-- One hunk's bytes, as a list (the spec's view). -/
def hunkBytes (h : FpHunk) : List UInt8 :=
  h.file.toList ++ 0 :: (decimal h.offset ++ 0 :: (decimal h.len ++ 0 :: (h.repl.toList ++ [0])))

/-- Append each hunk's bytes to `out`. -/
def go (out : Array UInt8) : List FpHunk → Array UInt8
  | [] => out
  | h :: hs =>
    go ((((((((out ++ h.file).push 0) ++ (decimal h.offset).toArray).push 0) ++
      (decimal h.len).toArray).push 0) ++ h.repl).push 0) hs

/-- The bytes the fingerprint digests. -/
@[leanto] def preimage (hunks : Array FpHunk) : Array UInt8 := go #[] hunks.toList

end RnavCore.Fingerprint
