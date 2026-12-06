import Leanto

/-! Type classes: instances are dictionaries (structures), with native
shortcuts for common concrete instances. -/

namespace Fixtures.Classes

@[leanto] structure Money where
  cents : Nat
  deriving BEq

/-- `==` on a structure with a derived `BEq`. -/
@[leanto] def sameAmount (a b : Money) : Bool := a == b

/-- A generic function with a class argument. -/
@[leanto] def countEq {α : Type} [BEq α] (x : α) (xs : List α) : Nat :=
  xs.foldl (fun n y => if x == y then n + 1 else n) 0

@[leanto] def countMoney (m : Money) (ms : List Money) : Nat := countEq m ms

@[leanto] def countNat (n : Nat) (ns : List Nat) : Nat := countEq n ns

/-- `List.sum` over `Nat` (instances `Add Nat`, `Zero Nat`). -/
@[leanto] def total (xs : List Nat) : Nat := xs.sum

@[leanto] def larger (a b : Nat) : Nat := max a b

@[leanto] def order (a b : Nat) : Ordering := compare a b

@[leanto] def hasSku (skus : List String) (s : String) : Bool := skus.contains s

@[leanto] def double (n : Nat) : Nat := n + n

/-- `map` with a point-free user function, `sum`, and `::`. -/
@[leanto] def totals (items : List Nat) : Nat × List Nat :=
  let ys := items.map double
  (ys.sum, 0 :: ys)

end Fixtures.Classes
