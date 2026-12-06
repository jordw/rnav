import Leanto

namespace Examples.Cart

@[leanto] inductive Tier
  | basic | silver | gold

@[leanto] structure LineItem where
  sku       : String
  unitCents : Nat
  qty       : Nat

@[leanto] def subtotal (items : List LineItem) : Nat :=
  items.foldl (fun acc i => acc + i.unitCents * i.qty) 0

@[leanto] def tierPct : Tier → Nat
  | .gold => 15
  | .silver => 5
  | .basic => 0

end Examples.Cart
