import Leanto

/-! Nested `Option`s: `Option (Option α)`, `Option Unit`, and the generic
primitives (`find?`, `head?`, `getLast?`, `filterMap`, `Option.map`,
`getD`, `HashMap.get?`, `alter`) instantiated with an `Option`. TypeScript,
Ruby and Python box the value of such an `Option` (`some none` is
`{ some: null }`, `Some(None)`), so that `some none` and `none` stay apart
(IR.lean, "Nested `Option`"). `Fixtures.Cases.run` replays them (through `runNested`) as
`nested.*`. -/

namespace Fixtures.NestedOption

open Std

/-- `-` is `none`, anything else a number. -/
def parseOpt (s : String) : Option Nat := if s == "-" then none else s.toNat?

/-- `x` is `none`, `-` is `some none`, `5` is `some (some 5)`. -/
@[leanto] def parseNested (s : String) : Option (Option Nat) := if s == "x" then none else some (parseOpt s)

def showOpt : Option Nat → String
  | some n => toString n
  | none => "-"

@[leanto] def showNested : Option (Option Nat) → String
  | some o => s!"some {showOpt o}"
  | none => "none"

def showUnit : Option Unit → String
  | some () => "some ()"
  | none => "none"

/-- Every operation on one `Option (Option Nat)`. -/
@[leanto] def nestedOps (o : Option (Option Nat)) : String :=
  let d := o.getD (some 99)
  let inc := o.map (·.map (· + 1))
  let len := o.map fun i => i.getD 0
  let wrap := (o.getD none).map fun n => some n
  let b := o.bind fun i => i.map (· * 2)
  let j := o.join
  s!"show={showNested o} getD={showOpt d} isSome={o.isSome} isNone={o.isNone} map={showNested inc} mapOut={showOpt len} mapIn={showNested wrap} bind={showOpt b} join={showOpt j}"

/-- `some none` and `none` compared. -/
@[leanto] def nestedEq (a b : Option (Option Nat)) : Bool :=
  match a, b with
  | none, none => true
  | some none, some none => true
  | some (some x), some (some y) => x == y
  | _, _ => false

/-- `Option Unit`: `some ()` is not `none`. -/
@[leanto] def unitOps (b : Bool) (xs : List Unit) : String :=
  let o : Option Unit := if b then some () else none
  s!"guard={showUnit o} head={showUnit xs.head?} last={showUnit xs.getLast?} find={showUnit (xs.find? fun _ => true)} getD={(o.getD ()) == ()} isSome={o.isSome}"

/-- The list primitives on a `List (Option Nat)`: their results are
`Option (Option Nat)`. -/
@[leanto] def listOps (xs : List (Option Nat)) : String :=
  let firstNone := xs.find? (·.isNone)
  let firstBig := xs.find? fun o => o.getD 0 > 5
  let fm := xs.filterMap fun o => if o == some 0 then none else some (o.map (· + 1))
  s!"head={showNested xs.head?} last={showNested xs.getLast?} findNone={showNested firstNone} findBig={showNested firstBig} filterMap={(fm.map showOpt)} arrayBack={showNested xs.toArray.back?}"

/-- A map whose values are `Option`s: `get?` is an `Option (Option Nat)`. -/
@[leanto] def mapOps (entries : List (String × Option Nat)) (k : String) : String :=
  let m : HashMap String (Option Nat) := HashMap.ofList entries
  let bumped := m.alter k fun
    | none => some none
    | some none => some (some 0)
    | some (some n) => if n == 0 then none else some (some (n + 1))
  s!"get={showNested m[k]?} get?={showNested (m.get? k)} getD={showOpt (m.getD k (some 7))} contains={m.contains k} alter={showNested bumped[k]?} size={bumped.size}"

/-- A structure with nested `Option` fields (JSON codecs: `{"some": null}`). -/
structure Slots where
  nested : Option (Option Nat)
  unit : Option Unit
  values : List (Option (Option String))
  deriving Repr

@[leanto] def mkSlots (o : Option (Option Nat)) (b : Bool) : Slots :=
  { nested := o, unit := if b then some () else none, values := [none, some none, some (some "s")] }

@[leanto] def describeSlots (s : Slots) : String :=
  s!"{showNested s.nested} {showUnit s.unit} {s.values.length}"

/-- `runNested w arg` for `Fixtures.Cases`: `ops`/`eq` take nested options as
`parseNested` writes them, `list` and `map` comma-separated `parseOpt`s
(`map`'s keys are `k0`, `k1`, …, and the last item is the key looked up). -/
@[leanto] def runNested (w arg : String) : String :=
  let items := arg.splitOn ","
  if w == "ops" then nestedOps (parseNested arg)
  else if w == "eq" then
    match items with
    | [a, b] => toString (nestedEq (parseNested a) (parseNested b))
    | _ => "bad arg"
  else if w == "unit" then
    match items with
    | b :: n :: _ => unitOps (b == "t") (List.replicate (n.toNat?.getD 0) ())
    | _ => "bad arg"
  else if w == "list" then listOps (if arg.isEmpty then [] else items.map parseOpt)
  else if w == "map" then
    let vs := items.take (items.length - 1)
    mapOps (vs.zipIdx.map fun (v, i) => (s!"k{i}", parseOpt v)) (items.getLast?.getD "")
  else if w == "slots" then
    match items with
    | [o, b] => describeSlots (mkSlots (parseNested o) (b == "t"))
    | _ => "bad arg"
  else "unknown"

end Fixtures.NestedOption
