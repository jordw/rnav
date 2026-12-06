import Leanto

/-!
# Semantic versioning

[Semver 2.0.0](https://semver.org): parsing, precedence, and npm-style
ranges.

- `Version.parse` accepts exactly the grammar of semver 2.0.0:
  `MAJOR.MINOR.PATCH`, then optionally `-` and a dot-separated pre-release,
  then optionally `+` and dot-separated build metadata. Numbers (and numeric
  pre-release identifiers) have no leading zeros; identifiers are non-empty
  and made of `[0-9A-Za-z-]`.
- `Version.compare` is semver precedence (§11): major, minor and patch
  numerically, then a version without a pre-release ranks above one with a
  pre-release, then the pre-release identifier by identifier (numeric ones
  numerically, below alphanumeric ones, which compare in ASCII order; with
  equal prefixes, the longer one ranks higher). Build metadata is ignored.
- `satisfies range v`: a range is one or more comparator sets separated by
  `||`; a set is comparators separated by spaces, all of which must hold.
  A comparator is `>=V`, `>V`, `<=V`, `<V`, `=V` or a bare `V` (precedence
  equal to `V`), `^V` (caret: `>=V`, below the next major, or below the next
  minor when the major is 0, or below the next patch when major and minor
  are 0) or `~V` (tilde: `>=V`, below the next minor). `V` is always a full
  version (no `1.2`, `1.x` or `*`). Pre-releases compare by precedence:
  npm's extra rule that excludes pre-releases of other `major.minor.patch`
  tuples is not applied.
-/

namespace Examples.Semver

/-- A pre-release identifier. -/
@[leanto] inductive Ident where
  | num (n : Nat)
  | alnum (s : String)
  deriving BEq, DecidableEq, Repr, Inhabited

@[leanto] structure Version where
  major : Nat
  minor : Nat
  patch : Nat
  pre : List Ident := []
  /-- Build metadata: kept for printing, ignored by precedence. -/
  build : List String := []
  deriving BEq, DecidableEq, Repr, Inhabited

/-! ## Parsing -/

def isIdentChar (c : Char) : Bool := c.isAlphanum || c == '-'

/-- A number without leading zeros. -/
def parseNum (s : String) : Option Nat :=
  let cs := s.toList
  match cs with
  | [] => none
  | '0' :: _ :: _ => none
  | _ => if cs.all Char.isDigit then some (cs.foldl (fun n c => n * 10 + (c.toNat - '0'.toNat)) 0) else none

def parseIdent (s : String) : Option Ident :=
  let cs := s.toList
  if cs.isEmpty || !cs.all isIdentChar then none
  else if cs.all Char.isDigit then (parseNum s).map .num
  else some (.alnum s)

def parseBuild (s : String) : Option String :=
  if s.isEmpty || !s.toList.all isIdentChar then none else some s

/-- `MAJOR.MINOR.PATCH` with optional `-PRE` and `+BUILD`. -/
@[leanto] def Version.parse (s : String) : Option Version := do
  let (rest, build) ← match s.splitOn "+" with
    | [r] => pure (r, [])
    | [r, b] => pure (r, ← (b.splitOn ".").mapM parseBuild)
    | _ => none
  -- the core has no `-`; everything after the first `-` is the pre-release
  let (core, pre) ← match rest.splitOn "-" with
    | [] => none
    | [c] => pure (c, [])
    | c :: ps => pure (c, ← ("-".intercalate ps |>.splitOn ".").mapM parseIdent)
  match core.splitOn "." with
  | [a, b, c] => pure { major := ← parseNum a, minor := ← parseNum b, patch := ← parseNum c, pre, build }
  | _ => none

/-! ## Printing -/

def Ident.toString : Ident → String
  | .num n => s!"{n}"
  | .alnum s => s

@[leanto] def Version.toString (v : Version) : String :=
  let core := s!"{v.major}.{v.minor}.{v.patch}"
  let core := if v.pre.isEmpty then core else core ++ "-" ++ ".".intercalate (v.pre.map Ident.toString)
  if v.build.isEmpty then core else core ++ "+" ++ ".".intercalate v.build

instance : ToString Version := ⟨Version.toString⟩

/-! ## Precedence -/

/-- Numeric identifiers rank below alphanumeric ones. -/
def Ident.compare : Ident → Ident → Ordering
  | .num a, .num b => Ord.compare a b
  | .num _, .alnum _ => .lt
  | .alnum _, .num _ => .gt
  | .alnum a, .alnum b => Ord.compare a b

/-- Identifier by identifier; with equal prefixes the longer list ranks higher. -/
def comparePre : List Ident → List Ident → Ordering
  | [], [] => .eq
  | [], _ :: _ => .lt
  | _ :: _, [] => .gt
  | a :: as, b :: bs => (a.compare b).then (comparePre as bs)

/-- Semver precedence. A version without a pre-release ranks above every
pre-release of the same `major.minor.patch`. -/
@[leanto] def Version.compare (a b : Version) : Ordering :=
  (Ord.compare a.major b.major).then <| (Ord.compare a.minor b.minor).then <|
    (Ord.compare a.patch b.patch).then <|
      match a.pre, b.pre with
      | [], [] => .eq
      | [], _ :: _ => .gt
      | _ :: _, [] => .lt
      | p, q => comparePre p q

instance : Ord Version := ⟨Version.compare⟩

/-! ## Ranges -/

@[leanto] inductive Op where
  | lt | le | gt | ge | eq
  deriving BEq, Repr, Inhabited

@[leanto] structure Comparator where
  op : Op
  version : Version
  deriving BEq, Repr, Inhabited

/-- A range: any of the sets (`||`), each satisfied when all its comparators are. -/
abbrev Range := List (List Comparator)

def Comparator.test (c : Comparator) (v : Version) : Bool :=
  let o := v.compare c.version
  match c.op with
  | .lt => o.isLT
  | .le => o.isLE
  | .gt => o.isGT
  | .ge => o.isGE
  | .eq => o.isEq

/-- `>=v <upper` with an upper bound whose pre-release and build are empty. -/
def between (v : Version) (major minor patch : Nat) : List Comparator :=
  [⟨.ge, v⟩, ⟨.lt, { major, minor, patch }⟩]

def parseComparator (s : String) : Option (List Comparator) :=
  match s.toList with
  | '>' :: '=' :: r => (Version.parse (String.ofList r)).map fun v => [⟨.ge, v⟩]
  | '<' :: '=' :: r => (Version.parse (String.ofList r)).map fun v => [⟨.le, v⟩]
  | '>' :: r => (Version.parse (String.ofList r)).map fun v => [⟨.gt, v⟩]
  | '<' :: r => (Version.parse (String.ofList r)).map fun v => [⟨.lt, v⟩]
  | '=' :: r => (Version.parse (String.ofList r)).map fun v => [⟨.eq, v⟩]
  | '^' :: r => (Version.parse (String.ofList r)).map fun v =>
    if v.major > 0 then between v (v.major + 1) 0 0
    else if v.minor > 0 then between v 0 (v.minor + 1) 0
    else between v 0 0 (v.patch + 1)
  | '~' :: r => (Version.parse (String.ofList r)).map fun v => between v v.major (v.minor + 1) 0
  | _ => (Version.parse s).map fun v => [⟨.eq, v⟩]

/-- Comparators separated by spaces (at least one). -/
def parseSet (set : String) : Option (List Comparator) := do
  let words := (set.splitOn " ").filter (· ≠ "")
  if words.isEmpty then none
  return (← words.mapM parseComparator).flatten

@[leanto] def Range.parse (s : String) : Option Range :=
  (s.splitOn "||").mapM parseSet

@[leanto] def Range.test (r : Range) (v : Version) : Bool :=
  r.any fun set => set.all (·.test v)

/-- Does `v` satisfy `range`? A range that does not parse matches nothing. -/
@[leanto] def satisfies (range : String) (v : Version) : Bool :=
  match Range.parse range with
  | some r => r.test v
  | none => false

end Examples.Semver
