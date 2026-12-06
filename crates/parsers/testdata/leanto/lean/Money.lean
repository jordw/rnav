import Leanto

/-!
# Money: formatting and parsing amounts in cents

`format` writes an amount of cents the way a US-dollar price is shown:
`-123456 ↦ "-$1,234.56"`, `0 ↦ "$0.00"`, `5 ↦ "$0.05"`. `parse` reads it
back. It accepts exactly two spellings of each amount (proved in
`Proofs/Money.lean`):

* what `format` writes, and
* the same without the thousands separators (`"$1234.56"`).

Everything else is rejected: a missing `$` or cents, one or three cent
digits, leading zeros (`"$01.00"`), misplaced separators (`"$12,34.56"`),
`"-$0.00"` (zero has no sign), spaces, `+`.
-/

namespace Examples.Money

/-- The decimal digits of `n`, most significant first, without leading zeros. -/
@[leanto] def digits (n : Nat) : List Char :=
  if n < 10 then [Char.ofNat (48 + n)]
  else digits (n / 10) ++ [Char.ofNat (48 + n % 10)]

/-- A separator before every third digit from the right: `1234567 ↦ 1,234,567`. -/
@[leanto] def groupThousands (ds : List Char) : List Char :=
  if ds.length ≤ 3 then ds
  else groupThousands (ds.take (ds.length - 3)) ++ ',' :: ds.drop (ds.length - 3)
termination_by ds.length

/-- `"$1,234.56"`, with a leading `-` for negative amounts. -/
@[leanto] def format (cents : Int) : String :=
  let n := cents.natAbs
  let sign := if cents < 0 then "-" else ""
  let frac := if n % 100 < 10 then '0' :: digits (n % 100) else digits (n % 100)
  sign ++ "$" ++ String.ofList (groupThousands (digits (n / 100)) ++ '.' :: frac)

/-- The value of a list of decimal digits. -/
@[leanto] def digitsValue (ds : List Char) : Nat :=
  ds.foldl (fun acc c => acc * 10 + (c.toNat - 48)) 0

/-- Digits without leading zeros (but `0` itself is fine). -/
@[leanto] def canonical (ds : List Char) : Bool :=
  match ds with
  | [] => false
  | ['0'] => true
  | d :: _ => d != '0' && ds.all Char.isDigit

/-- The amount after the sign: `1,234.56` or `1234.56`, in cents. -/
@[leanto] def parseUnsigned (cs : List Char) : Option Nat :=
  let whole := cs.takeWhile (· != '.')
  match cs.dropWhile (· != '.') with
  | ['.', a, b] =>
    let ds := whole.filter (· != ',')
    -- the separators, if any, must be exactly where `format` puts them
    if canonical ds && a.isDigit && b.isDigit && (whole == ds || whole == groupThousands ds) then
      some (digitsValue ds * 100 + digitsValue [a, b])
    else none
  | _ => none

/-- Read an amount written by `format` (or without its separators). -/
@[leanto] def parse (s : String) : Option Int :=
  match s.toList with
  | '-' :: '$' :: rest =>
    match parseUnsigned rest with
    | some n => if n == 0 then none else some (-(n : Int))
    | none => none
  | '$' :: rest => (parseUnsigned rest).map (Int.ofNat ·)
  | _ => none

end Examples.Money
