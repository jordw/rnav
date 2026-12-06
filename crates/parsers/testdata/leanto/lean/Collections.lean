import Leanto
import Std.Data.HashMap

/-!
# Collections

`Std.HashMap` with builtin keys (a native map), and `Array` library
functions that leanto maps natively because Lean writes them over `Id`
monads: `foldl`/`all`/`any`/`filter`/`extract` with `start`/`stop`,
`modify`, `eraseIdx!`, `back?`, `getD`; plus `List.mergeSort`.
-/

namespace Fixtures.Collections

open Std

@[leanto] def tally (xs : List String) : HashMap String Nat :=
  xs.foldl (fun m x => m.insert x (m.getD x 0 + 1)) {}

@[leanto] def countOf (xs : List String) (x : String) : Nat := (tally xs).getD x 0

@[leanto] def ofPairs (ps : List (Nat × Nat)) : HashMap Nat Nat :=
  ps.foldl (fun m (k, v) => m.insert k v) {}

@[leanto] def lookup (m : HashMap Nat Nat) (k : Nat) : Option Nat := m[k]?

/-- `∈` and `m[k]` with its proof of membership. -/
@[leanto] def lookupOr (m : HashMap Nat Nat) (k : Nat) : Nat := if h : k ∈ m then m[k] else 0

/-- Every update operation, then a summary. -/
@[leanto] def edit (m : HashMap Nat Nat) : Nat × Bool × Nat :=
  let m := m.erase 1 |>.insertIfNew 2 20 |>.insertIfNew 7 70 |>.modify 3 (· * 10)
    |>.alter 4 (fun | some v => some (v + 1) | none => none) |>.alter 5 (fun _ => none)
  (m.size, m.contains 1 || m.isEmpty, m.getD 2 0 + m.getD 7 0 + m.getD 3 0 + m.getD 4 0)

@[leanto] def sumRange (xs : Array Nat) (i j : Nat) : Nat := xs.foldl (· + ·) 0 i j
@[leanto] def sumAll (xs : Array Nat) : Nat := xs.foldl (· + ·) 0
@[leanto] def allPos (xs : Array Nat) (i j : Nat) : Bool := xs.all (· > 0) i j
@[leanto] def anyBig (xs : Array Nat) (i j : Nat) : Bool := xs.any (· > 9) i j
@[leanto] def evens (xs : Array Nat) (i j : Nat) : Array Nat := xs.filter (· % 2 == 0) i j
@[leanto] def slice (xs : Array Nat) (i j : Nat) : Array Nat := xs.extract i j
@[leanto] def bump (xs : Array Nat) (i : Nat) : Array Nat := xs.modify i (· + 1)
@[leanto] def dropAt (xs : Array Nat) (i : Nat) : Array Nat := xs.eraseIdx! i
@[leanto] def lastOf (xs : Array Nat) : Option Nat := xs.back?
@[leanto] def getOr (xs : Array Nat) (i : Nat) : Nat := xs.getD i 99

@[leanto] def sortDesc (xs : List Nat) : List Nat := xs.mergeSort (· ≥ ·)
/-- Stable: equal keys keep their order. -/
@[leanto] def sortByKey (xs : List (Nat × String)) : List (Nat × String) :=
  xs.mergeSort (fun a b => a.1 ≤ b.1)
/-- A strict order is not a total preorder: the result depends on the
algorithm, which the runtime copies. -/
@[leanto] def sortStrict (xs : List (Nat × String)) : List (Nat × String) :=
  xs.mergeSort (fun a b => a.1 < b.1)

end Fixtures.Collections
