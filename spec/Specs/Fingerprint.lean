import RnavCore.Fingerprint

/-!
# Spec: the plan fingerprint binds a vote to its ballot

The fingerprint is a digest of `preimage`. Being a function of the hunks,
it is deterministic; what matters is that different ballots digest
different bytes, so that a ballot that moved (a hunk added, dropped,
shifted or rewritten) cannot keep its fingerprint short of a hash
collision. That holds exactly when no file name or replacement contains a
NUL byte, the separator.
-/

namespace RnavCore.Fingerprint.Spec
open RnavCore.Fingerprint

/-- No NUL byte in a hunk's file name or replacement. -/
def NulFree (h : FpHunk) : Prop := 0 ∉ h.file ∧ 0 ∉ h.repl

/-- Two ballots with the same fingerprint input are the same ballot: the
same hunks (file, offset, length, replacement) in the same order. -/
def injective : Prop :=
  ∀ a b : Array FpHunk, (∀ h ∈ a, NulFree h) → (∀ h ∈ b, NulFree h) →
    preimage a = preimage b → a = b

/-- The input is the hunks' bytes, one after another. -/
def concatenates : Prop :=
  ∀ hunks : Array FpHunk, (preimage hunks).toList = hunks.toList.flatMap hunkBytes

/-- Without the NUL-free condition, two different ballots can share an
input: a replacement containing NULs can spell out a following hunk. -/
def nulCollides : Prop :=
  ∃ a b : Array FpHunk, a ≠ b ∧ preimage a = preimage b

end RnavCore.Fingerprint.Spec
