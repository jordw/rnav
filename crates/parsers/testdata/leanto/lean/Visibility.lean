import Leanto

/-! What host code sees: `@[leanto]` declarations are public; `@[leanto
private]` ones, untagged ones a public one reaches, and Lean `private` ones
are generated private. A type in a public signature is public. bin/test
checks each language's generated exports against this file. -/

namespace Fixtures.Visibility

/-- Untagged, but in the signature of `price`: public. -/
structure Quote where
  cents : Nat
  note : String

/-- Untagged and only used inside: private. -/
structure Scratch where
  acc : Nat

/-- Untagged helper reached from `price`: private. -/
def addTax (n : Nat) : Nat := n + n / 10

/-- Checked like `@[leanto]`, but private. -/
@[leanto private] def roundUp (n : Nat) : Nat := (n + 9) / 10 * 10

/-- Private and reached by nothing: not generated. -/
@[leanto private] def unused (n : Nat) : Nat := n + 1

/-- A Lean `private` definition: private. -/
@[leanto] private def label (n : Nat) : String := s!"{n} cents"

def total (xs : List Nat) : Nat := (xs.foldl (fun s x => { acc := s.acc + x : Scratch }) ⟨0⟩).acc

/-- The public API. -/
@[leanto] def price (xs : List Nat) : Quote :=
  let c := roundUp (addTax (total xs))
  { cents := c, note := label c }

/-- `leanto` is still an ordinary identifier. -/
def leanto : Nat := 3

@[leanto] def usesLeanto : Nat := leanto

end Fixtures.Visibility
