import Leanto

/-!
# Validators: Luhn and IBAN check digits

* **Luhn** (credit card numbers, IMEIs): from the rightmost digit, double
  every second digit (subtracting 9 when that exceeds 9) and sum; the
  number is valid when the sum is a multiple of 10. `luhnCheckDigit` is the
  digit to append to make a number valid.
* **IBAN** (ISO 13616): two letters (the country), two check digits, then
  up to 30 letters and digits. Spaces are ignored and lower case is read as
  upper case. The check moves the first four characters to the end, reads
  letters as 10..35 (`A` = 10), and requires the resulting number to be 1
  modulo 97. Lengths per country are not checked.
-/

namespace Examples.Validators

/-- The value of a decimal digit character. -/
@[leanto] def digitVal (c : Char) : Nat := c.toNat - '0'.toNat

/-- A decimal digit as a character (`d < 10`). -/
@[leanto] def digitChar (d : Nat) : Char := Char.ofNat ('0'.toNat + d)

/-! ## Luhn -/

/-- Luhn's doubling: `2d`, minus 9 when that has two digits. -/
@[leanto] def luhnDouble (d : Nat) : Nat :=
  if 2 * d > 9 then 2 * d - 9 else 2 * d

/-- The Luhn sum of digits given rightmost first; `double` says whether the
first of them is doubled. -/
@[leanto] def luhnSum : List Nat → Bool → Nat
  | [], _ => 0
  | d :: ds, double => (if double then luhnDouble d else d) + luhnSum ds (!double)

/-- A nonempty string of decimal digits whose Luhn sum is a multiple of 10. -/
@[leanto] def luhnValid (s : String) : Bool :=
  let cs := s.toList
  !cs.isEmpty && cs.all Char.isDigit && luhnSum (cs.reverse.map digitVal) false % 10 == 0

/-- The digit that makes `s ++ [d]` Luhn-valid (for a string of digits). -/
@[leanto] def luhnCheckDigit (s : String) : Char :=
  digitChar ((10 - luhnSum (s.toList.reverse.map digitVal) true % 10) % 10)

/-! ## IBAN -/

/-- A letter or digit's value in the IBAN check: `0`–`9` are 0–9, `A`–`Z` are 10–35. -/
@[leanto] def ibanValue (c : Char) : Nat :=
  if c.isDigit then digitVal c else c.toNat - 'A'.toNat + 10

/-- The number spelled by the characters (each letter two decimal digits)
modulo 97, computed digit group by digit group. -/
@[leanto] def mod97 (cs : List Char) : Nat :=
  cs.foldl (fun r c => if c.isDigit then (r * 10 + digitVal c) % 97 else (r * 100 + ibanValue c) % 97) 0

/-- Upper case, without spaces. -/
@[leanto] def normalize (s : String) : List Char :=
  (s.toList.filter (· != ' ')).map Char.toUpper

/-- Is `s` an IBAN with correct check digits? -/
@[leanto] def ibanValid (s : String) : Bool :=
  match normalize s with
  | c1 :: c2 :: d1 :: d2 :: bban =>
    c1.isUpper && c2.isUpper && d1.isDigit && d2.isDigit &&
    !bban.isEmpty && bban.length ≤ 30 && bban.all (fun c => c.isDigit || c.isUpper) &&
    mod97 (bban ++ [c1, c2, d1, d2]) == 1
  | _ => false

/-- The two check digits for a country code and a BBAN (both upper case). -/
@[leanto] def ibanCheckDigits (country bban : String) : String :=
  let r := mod97 (bban.toList ++ country.toList ++ ['0', '0'])
  let d := 98 - r
  String.ofList [digitChar (d / 10), digitChar (d % 10)]

end Examples.Validators
