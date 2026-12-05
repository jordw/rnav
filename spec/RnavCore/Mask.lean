import Leanto

/-!
# The vote mask

A ballot is the plan's ordered list of candidate hunks; a mask is the vote, one
byte per candidate. This is the pure logic behind `checkMask`
(internal/dispatch) and `accepted` (internal/plan): which masks are refused,
and which hunks a mask applies.

The mask is taken as its bytes, as the Go code indexes it (`mask[id]`,
`len(mask)`); a ballot is given by the class of each candidate.
-/

namespace RnavCore.Mask

/-- A vote byte: `0`, `1` or `?`. -/
@[leanto] def isVote (b : UInt8) : Bool := b == 48 || b == 49 || b == 63

/-- Code candidates lead the ballot. A hunk with no class counts as code. -/
@[leanto] def isCode (cls : String) : Bool := cls == "code" || cls == ""

/-- Why a mask is refused. Positions and counts are in bytes / candidates. -/
@[leanto] inductive MaskError where
  /-- the byte at `pos` is not `0`, `1` or `?` -/
  | badChar (pos : Nat)
  /-- more votes than candidates: voted on another ballot -/
  | tooLong (votes cands : Nat)
  /-- fewer votes than code candidates -/
  | shortOfCode (votes nCode : Nat)
  deriving Repr, DecidableEq

/-- The first byte that is not a vote, from position `i`. -/
def firstBad : List UInt8 → Nat → Option Nat
  | [], _ => none
  | b :: bs, i => if isVote b then firstBad bs (i + 1) else some i

/-- How many candidates are code. -/
def countCode (classes : List String) : Nat := (classes.filter isCode).length

/-- `checkMask`: `none` when the mask may be applied to a ballot whose
candidates have these classes. The empty mask (accept all) always may. -/
@[leanto] def checkMask (mask : Array UInt8) (classes : Array String) : Option MaskError :=
  if mask.isEmpty then none
  else match firstBad mask.toList 0 with
    | some pos => some (.badChar pos)
    | none =>
      if mask.size > classes.size then some (.tooLong mask.size classes.size)
      else
        let nCode := countCode classes.toList
        if mask.size < nCode then some (.shortOfCode mask.size nCode)
        else none

/-- `accepted`: whether the candidate `id` is applied. The empty mask
accepts all; otherwise only a `1` at its position does (`0`, `?` and a
position past the mask's end all reject). -/
@[leanto] def accepted (mask : Array UInt8) (id : Nat) : Bool :=
  mask.isEmpty || mask.getD id 0 == 49

end RnavCore.Mask
