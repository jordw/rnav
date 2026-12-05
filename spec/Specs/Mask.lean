import RnavCore.Mask

/-!
# Spec: the vote mask

What a mask applies (`accepted`) and which masks `checkMask` refuses, over
every mask (any bytes) and every ballot (any classes).
-/

namespace RnavCore.Mask.Spec
open RnavCore.Mask

/-- The empty mask applies every candidate. -/
def emptyAcceptsAll : Prop := ∀ id : Nat, accepted #[] id = true

/-- A non-empty mask applies a candidate exactly when its byte is `1`. -/
def appliesExactlyOnes : Prop :=
  ∀ (mask : Array UInt8) (id : Nat), mask.size > 0 →
    (accepted mask id = true ↔ mask[id]? = some 49)

/-- `0` and `?` never apply. -/
def zeroAndQuestionNeverApply : Prop :=
  ∀ (mask : Array UInt8) (id : Nat), mask[id]? = some 48 ∨ mask[id]? = some 63 →
    accepted mask id = false

/-- A short mask leaves every candidate past its end unapplied. -/
def shortMaskLeavesTail : Prop :=
  ∀ (mask : Array UInt8) (id : Nat), mask.size > 0 → mask.size ≤ id → accepted mask id = false

/-- `checkMask` accepts exactly: the empty mask, or a mask of `0`/`1`/`?`
bytes no longer than the ballot and at least as long as its code candidates. -/
def checkMaskAccepts : Prop :=
  ∀ (mask : Array UInt8) (classes : Array String),
    checkMask mask classes = none ↔
      (mask.size = 0 ∨
        ((∀ b ∈ mask, b = 48 ∨ b = 49 ∨ b = 63) ∧ mask.size ≤ classes.size ∧
          (classes.toList.filter isCode).length ≤ mask.size))

/-- A refused byte is reported at the position of the first one. -/
def badCharIsFirst : Prop :=
  ∀ (mask : Array UInt8) (classes : Array String) (pos : Nat),
    checkMask mask classes = some (.badChar pos) →
      ∃ h : pos < mask.size, isVote mask[pos] = false ∧ ∀ i (hi : i < pos), isVote mask[i] = true

/-- On a ballot whose code candidates come first (as `plan` orders it), a
mask `checkMask` accepts votes every code candidate explicitly: none falls
in the unvoted tail. -/
def codeCandidatesVoted : Prop :=
  ∀ (mask : Array UInt8) (classes : Array String) (k : Nat),
    (∀ i (h : i < classes.size), isCode classes[i] = true ↔ i < k) →
    checkMask mask classes = none → mask.size > 0 →
      ∀ i (h : i < classes.size), isCode classes[i] = true → i < mask.size

end RnavCore.Mask.Spec
