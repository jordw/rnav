import Specs.Splice

/-!
# Proofs: splicing one file

The Go loop splices edits from the last to the first. Under validation
the edits sit in ascending order without overlap (`Fits`), and the loop's
result has a closed form, `take pos d ++ tailRef d pos L` (`foldr_stepRef`):
the bytes up to each edit, its replacement, and — after a closing deletion —
the rest with its leading blank lines (`"\n"` or `"\r\n"`) dropped
(`dropGap`). `fwd` computes the same closed form front to back, in a state
`Gap` that says whether it is dropping blank lines and whether it holds back
a `"\r"` whose `"\n"` may come in the next segment (`cut_spec`,
`fwd_toList`). The other specs follow from the closed form.
-/

namespace RnavCore.Splice
open Spec

/-! ## Lists -/

/-- Bytes `[lo, hi)`. -/
abbrev seg (d : List UInt8) (lo hi : Nat) : List UInt8 := (d.drop lo).take (hi - lo)

/-- The bytes after the leading blank lines: what the Go loop keeps after a
closing deletion. -/
def dropGap (l : List UInt8) : List UInt8 := l.drop (gapLen l)

/-- Drop leading blank lines when `c`. -/
def dropC (c : Bool) (l : List UInt8) : List UInt8 := if c then dropGap l else l

/-- What the forward pass keeps of the bytes still to come, in state `g`. -/
def dropG : Gap → List UInt8 → List UInt8
  | .copy, l => l
  | .skip, l => dropGap l
  | .held, l => dropGap (cr :: l)

theorem cr_ne_nl : cr ≠ nl := by decide

theorem gapLen_nl (l : List UInt8) : gapLen (nl :: l) = gapLen l + 1 := by
  cases l <;> simp [gapLen]

theorem gapLen_crnl (l : List UInt8) : gapLen (cr :: nl :: l) = gapLen l + 2 := by
  simp [gapLen, show (cr == nl) = false by decide]

theorem gapLen_stop (x : UInt8) (l : List UInt8) (h1 : x ≠ nl) (h2 : x = cr → l.head? ≠ some nl) :
    gapLen (x :: l) = 0 := by
  have hx : (x == nl) = false := by simpa using h1
  cases l with
  | nil => simp [gapLen, hx]
  | cons c r =>
    have : (x == cr && c == nl) = false := by
      by_cases hc : x = cr
      · have := h2 hc; simp_all
      · simp [hc]
    simp [gapLen, hx, this]

theorem dropGap_nl (l : List UInt8) : dropGap (nl :: l) = dropGap l := by
  simp [dropGap, gapLen_nl]

theorem dropGap_crnl (l : List UInt8) : dropGap (cr :: nl :: l) = dropGap l := by
  simp [dropGap, gapLen_crnl]

theorem dropGap_nil : dropGap [] = [] := rfl

theorem dropGap_cr_nil : dropGap [cr] = [cr] := by
  simp [dropGap, gapLen, show (cr == nl) = false by decide]

theorem dropGap_stop (x : UInt8) (l : List UInt8) (h1 : x ≠ nl) (h2 : x = cr → l.head? ≠ some nl) :
    dropGap (x :: l) = x :: l := by
  simp [dropGap, gapLen_stop x l h1 h2]

/-- Blank lines at the front, as the Go loop counts them: they are whole
blank lines, within the list, and the last of them ends with a newline. -/
theorem gapLen_facts : ∀ l : List UInt8,
    Spec.BlankLines (l.take (gapLen l)) ∧ gapLen l ≤ l.length ∧
      (0 < gapLen l → l[gapLen l - 1]? = some nl)
  | [] => ⟨by simpa [gapLen] using Spec.BlankLines.nil, by simp [gapLen], by simp [gapLen]⟩
  | b :: r => by
    by_cases hb : b = nl
    · subst hb
      obtain ⟨h1, h2, h3⟩ := gapLen_facts r
      refine ⟨?_, ?_, ?_⟩
      · rw [gapLen_nl, List.take_succ_cons]; exact Spec.BlankLines.lf h1
      · rw [gapLen_nl]; simp; omega
      · intro _; rw [gapLen_nl]
        by_cases h0 : gapLen r = 0
        · simp [h0]
        · have := h3 (by omega)
          have e : gapLen r + 1 - 1 = (gapLen r - 1) + 1 := by omega
          rw [e, List.getElem?_cons_succ]; exact this
    · cases r with
      | nil => rw [gapLen_stop b [] hb (by simp)]; simpa using Spec.BlankLines.nil
      | cons c r' =>
        by_cases hc : b = cr ∧ c = nl
        · obtain ⟨rfl, rfl⟩ := hc
          obtain ⟨h1, h2, h3⟩ := gapLen_facts r'
          refine ⟨?_, ?_, ?_⟩
          · rw [gapLen_crnl, List.take_succ_cons, List.take_succ_cons]; exact Spec.BlankLines.crlf h1
          · rw [gapLen_crnl]; simp; omega
          · intro _; rw [gapLen_crnl]
            by_cases h0 : gapLen r' = 0
            · simp [h0]
            · have := h3 (by omega)
              have e : gapLen r' + 2 - 1 = (gapLen r' - 1) + 1 + 1 := by omega
              rw [e, List.getElem?_cons_succ, List.getElem?_cons_succ]; exact this
        · have h2 : b = cr → (c :: r').head? ≠ some nl := by
            intro h; simp only [List.head?_cons, ne_eq, Option.some.injEq]; intro h'; exact hc ⟨h, h'⟩
          rw [gapLen_stop b _ hb h2]; simpa using Spec.BlankLines.nil
termination_by l => l.length

/-- `dropGap` leaves nothing that starts a blank line. -/
theorem dropGap_cases : ∀ l : List UInt8,
    dropGap l = [] ∨ ∃ x r, dropGap l = x :: r ∧ x ≠ nl ∧ (x = cr → r.head? ≠ some nl)
  | [] => Or.inl rfl
  | b :: r => by
    by_cases hb : b = nl
    · subst hb; rw [dropGap_nl]; exact dropGap_cases r
    · cases r with
      | nil => exact Or.inr ⟨b, [], dropGap_stop b [] hb (by simp), hb, by simp⟩
      | cons c r' =>
        by_cases hc : b = cr ∧ c = nl
        · obtain ⟨rfl, rfl⟩ := hc; rw [dropGap_crnl]; exact dropGap_cases r'
        · have h2 : b = cr → (c :: r').head? ≠ some nl := by
            intro h; simp only [List.head?_cons, ne_eq, Option.some.injEq]; intro h'; exact hc ⟨h, h'⟩
          exact Or.inr ⟨b, c :: r', dropGap_stop b _ hb h2, hb, h2⟩
termination_by l => l.length

theorem dropGap_dropGap (l : List UInt8) : dropGap (dropGap l) = dropGap l := by
  rcases dropGap_cases l with h | ⟨x, r, h, h1, h2⟩
  · rw [h]; rfl
  · rw [h]; exact dropGap_stop x r h1 h2

theorem dropGap_cr_dropGap (l : List UInt8) : dropGap (cr :: dropGap l) = cr :: dropGap l := by
  apply dropGap_stop cr _ cr_ne_nl
  intro _
  rcases dropGap_cases l with h | ⟨x, r, h, h1, _⟩
  · simp [h]
  · simp [h, h1]

theorem getD_take_append (d X : List UInt8) (n i : Nat) (hn : n ≤ d.length) (hi : i < n) :
    (d.take n ++ X).getD i 0 = d.getD i 0 := by
  simp only [List.getD_eq_getElem?_getD]
  rw [List.getElem?_append_left (by simp; omega), List.getElem?_take]
  simp [hi]

/-! ## The closed form of the Go loop -/

/-- Edits in ascending order, without overlap, within `[pos, len]`. -/
def Fits (len : Nat) : Nat → List Edit → Prop
  | pos, [] => pos ≤ len
  | pos, e :: es => pos ≤ e.start ∧ e.start ≤ e.stop ∧ Fits len e.stop es

theorem Fits.le_len : ∀ {len pos L}, Fits len pos L → pos ≤ len
  | _, _, [], h => h
  | _, _, _ :: _, ⟨h1, h2, h3⟩ => Nat.le_trans h1 (Nat.le_trans h2 h3.le_len)

/-- The result from `pos` on of splicing `L` (ascending) into `d`. -/
def tailRef (d : List UInt8) : Nat → List Edit → List UInt8
  | pos, [] => d.drop pos
  | pos, e :: es => seg d pos e.start ++ e.repl.toList ++ dropC (closes d e) (tailRef d e.stop es)

theorem closes_take_append (d X : List UInt8) (e : Edit) (h : e.stop ≤ d.length) :
    closes (d.take e.stop ++ X) e = closes d e := by
  unfold closes wholeLines
  by_cases hc : e.closeGap && e.repl.isEmpty
  · simp only [hc, Bool.true_and]
    by_cases hlt : e.stop > e.start
    · have h1 : e.stop - 1 < e.stop := by omega
      rw [getD_take_append d X e.stop (e.stop - 1) h h1]
      by_cases h0 : e.start = 0
      · simp [h0]
      · rw [getD_take_append d X e.stop (e.start - 1) h (by omega)]
    · simp [hlt]
  · simp only [Bool.not_eq_true] at hc; simp [hc]

/-- One step of the Go loop on a file whose bytes from `e.stop` on are
already spliced (`X`). -/
theorem stepRef_take_append (d X : List UInt8) (e : Edit) (h1 : e.start ≤ e.stop) (h2 : e.stop ≤ d.length) :
    stepRef (d.take e.stop ++ X) e = d.take e.start ++ e.repl.toList ++ dropC (closes d e) X := by
  have hlen : (d.take e.stop).length = e.stop := by simp; omega
  have htake : (d.take e.stop ++ X).take e.start = d.take e.start := by
    rw [List.take_append_of_le_length (by omega), List.take_take]; simp; omega
  have hdrop : (d.take e.stop ++ X).drop e.stop = X := by
    rw [List.drop_append_of_le_length (by omega)]; simp
  have hdropk : ∀ k, (d.take e.stop ++ X).drop (e.stop + k) = X.drop k := by
    intro k; rw [List.drop_append, List.drop_eq_nil_of_le (by omega)]; simp [hlen]
  unfold stepRef
  rw [closes_take_append d X e h2]
  by_cases hc : closes d e
  · simp only [hc, ↓reduceIte, htake, hdropk, hdrop, dropC, dropGap]
  · simp only [hc, Bool.false_eq_true, ↓reduceIte, htake, hdrop, dropC]

theorem foldr_stepRef (d : List UInt8) :
    ∀ (pos : Nat) (L : List Edit), Fits d.length pos L →
      L.foldr (fun e acc => stepRef acc e) d = d.take pos ++ tailRef d pos L
  | pos, [], _ => by simp [tailRef]
  | pos, e :: es, ⟨h0, h1, h2⟩ => by
    simp only [List.foldr_cons]
    rw [foldr_stepRef d e.stop es h2, stepRef_take_append d _ e h1 h2.le_len, tailRef]
    have : d.take e.start = d.take pos ++ seg d pos e.start := by
      rw [← List.take_add]; congr 1; omega
    rw [this]; simp

/-! ## The forward pass -/

theorem seg_cons (d : List UInt8) (lo hi : Nat) (h1 : lo < hi) (h2 : hi ≤ d.length) :
    seg d lo hi = d[lo] :: seg d (lo + 1) hi := by
  simp only [seg]
  rw [List.drop_eq_getElem_cons (by omega)]
  have : hi - lo = (hi - (lo + 1)) + 1 := by omega
  rw [this, List.take_succ_cons]

theorem seg_nil (d : List UInt8) (lo hi : Nat) (h : hi ≤ lo) : seg d lo hi = [] := by
  simp [seg, Nat.sub_eq_zero_of_le h]

theorem length_seg (d : List UInt8) (lo hi : Nat) (h : hi ≤ d.length) :
    (seg d lo hi).length = hi - lo := by
  simp [seg]; omega

theorem toList_extract (a : Array UInt8) (lo hi : Nat) : (a.extract lo hi).toList = seg a.toList lo hi := by
  simp [Array.toList_extract, List.extract_eq_take_drop]

theorem getD_toList (a : Array UInt8) (i : Nat) : a.getD i 0 = a.toList.getD i 0 := by
  simp [Array.getD_eq_getD_getElem?, List.getD_eq_getElem?_getD]

theorem getD_eq_getElem (a : Array UInt8) (i : Nat) (h : i < a.size) :
    a.getD i 0 = a.toList[i]'(by simpa using h) := by
  rw [getD_toList, List.getD_eq_getElem?_getD, List.getElem?_eq_getElem (by simpa using h)]; rfl

/-- `skipGap` passes blank lines only, and stops where none starts within
the segment. -/
theorem skipGap_spec (src : Array UInt8) (lo hi : Nat) (hhi : hi ≤ src.size) (hle : lo ≤ hi) :
    lo ≤ skipGap src lo hi ∧ skipGap src lo hi ≤ hi ∧
      (∀ B, dropGap (seg src.toList lo hi ++ B) = dropGap (seg src.toList (skipGap src lo hi) hi ++ B)) ∧
      (skipGap src lo hi < hi → src.getD (skipGap src lo hi) 0 ≠ nl ∧
        (src.getD (skipGap src lo hi) 0 = cr → skipGap src lo hi + 1 < hi →
          src.getD (skipGap src lo hi + 1) 0 ≠ nl)) := by
  unfold skipGap
  by_cases hlt : lo < hi
  · have hc := seg_cons src.toList lo hi hlt (by simpa using hhi)
    rw [← getD_eq_getElem src lo (by omega)] at hc
    by_cases hn : src.getD lo 0 == nl
    · simp only [hlt, ↓reduceIte, hn]
      obtain ⟨i1, i2, i3, i4⟩ := skipGap_spec src (lo + 1) hi hhi (by omega)
      refine ⟨by omega, i2, fun B => ?_, i4⟩
      rw [← i3, hc, beq_iff_eq.mp hn, List.cons_append, dropGap_nl]
    · by_cases hm : src.getD lo 0 == cr && decide (lo + 1 < hi) && src.getD (lo + 1) 0 == nl
      · simp only [hlt, ↓reduceIte, hn, hm, Bool.false_eq_true]
        simp only [Bool.and_eq_true, beq_iff_eq, decide_eq_true_eq] at hm
        obtain ⟨⟨hcr, hlt2⟩, hnl⟩ := hm
        obtain ⟨i1, i2, i3, i4⟩ := skipGap_spec src (lo + 2) hi hhi (by omega)
        refine ⟨by omega, i2, fun B => ?_, i4⟩
        have hc2 := seg_cons src.toList (lo + 1) hi hlt2 (by simpa using hhi)
        rw [← getD_eq_getElem src (lo + 1) (by omega)] at hc2
        rw [← i3, hc, hc2, hcr, hnl]; simp only [List.cons_append]; rw [dropGap_crnl]
      · simp only [hlt, ↓reduceIte, hn, hm, Bool.false_eq_true]
        simp only [beq_iff_eq] at hn
        simp only [Bool.and_eq_true, beq_iff_eq, decide_eq_true_eq, not_and] at hm
        exact ⟨Nat.le_refl _, hle, fun _ => trivial, fun _ => ⟨hn, fun h1 h2 => hm ⟨h1, h2⟩⟩⟩
  · simp only [hlt, ↓reduceIte]
    exact ⟨Nat.le_refl _, hle, fun _ => trivial, fun h => by simp_all⟩
termination_by hi - lo

/-- The bytes a `Cut` keeps of a segment ending at `hi`. -/
def kept (src : Array UInt8) (c : Cut) (hi : Nat) : List UInt8 :=
  (if c.crFirst then [cr] else []) ++ seg src.toList c.start hi

theorem cutSkip_spec (src : Array UInt8) (lo hi : Nat) (hhi : hi ≤ src.size) (hle : lo ≤ hi) (B : List UInt8) :
    dropGap (seg src.toList lo hi ++ B) =
      kept src (cutSkip src lo hi) hi ++ dropG (cutSkip src lo hi).next B := by
  obtain ⟨i1, i2, i3, i4⟩ := skipGap_spec src lo hi hhi hle
  rw [i3]
  unfold cutSkip
  generalize hp : skipGap src lo hi = p at i1 i2 i4
  by_cases hlt : p < hi
  · have hc := seg_cons src.toList p hi hlt (by simpa using hhi)
    rw [← getD_eq_getElem src p (by omega)] at hc
    obtain ⟨n1, n2⟩ := i4 hlt
    by_cases hh : p + 1 == hi && src.getD p 0 == cr
    · simp only [hlt, ↓reduceIte, hh, kept, Bool.false_eq_true, List.nil_append, dropG]
      simp only [Bool.and_eq_true, beq_iff_eq] at hh
      rw [seg_nil _ _ _ (Nat.le_refl _), hc, seg_nil _ _ _ (by omega), hh.2]; rfl
    · simp only [hlt, ↓reduceIte, hh, kept, Bool.false_eq_true, List.nil_append, dropG]
      rw [hc, List.cons_append]
      apply dropGap_stop _ _ n1
      intro hcr
      simp only [Bool.and_eq_true, beq_iff_eq, not_and] at hh
      have hlt2 : p + 1 < hi := by
        by_cases h : p + 1 = hi
        · exact absurd hcr (hh h)
        · omega
      have hc2 := seg_cons src.toList (p + 1) hi hlt2 (by simpa using hhi)
      rw [← getD_eq_getElem src (p + 1) (by omega)] at hc2
      rw [hc2]; simpa using n2 hcr hlt2
  · have : p = hi := by omega
    subst this
    simp only [hlt, ↓reduceIte, kept, Bool.false_eq_true, List.nil_append, dropG,
      seg_nil _ _ _ (Nat.le_refl _)]

/-- What `cut` keeps of a segment, followed by what the state it ends in
keeps of the rest, is what the state it started in keeps of both. -/
theorem cut_spec (src : Array UInt8) (g : Gap) (lo hi : Nat) (hle : lo ≤ hi) (hhi : hi ≤ src.size)
    (B : List UInt8) :
    dropG g (seg src.toList lo hi ++ B) = kept src (cut src g lo hi) hi ++ dropG (cut src g lo hi).next B := by
  cases g with
  | copy => simp [cut, kept, dropG]
  | skip => exact cutSkip_spec src lo hi hhi hle B
  | held =>
    unfold cut
    by_cases hlt : lo < hi
    · have hc := seg_cons src.toList lo hi hlt (by simpa using hhi)
      rw [← getD_eq_getElem src lo (by omega)] at hc
      by_cases hn : src.getD lo 0 == nl
      · simp only [hlt, ↓reduceIte, hn]
        show dropGap (cr :: _) = _
        rw [← cutSkip_spec src (lo + 1) hi hhi (by omega) B, hc, beq_iff_eq.mp hn, List.cons_append,
          dropGap_crnl]
      · simp only [hlt, ↓reduceIte, hn, Bool.false_eq_true, dropG, kept]
        rw [hc, List.cons_append, dropGap_stop cr _ cr_ne_nl (by simpa using hn)]
        simp
    · have : lo = hi := by omega
      subst this
      simp [hlt, kept, dropG]

theorem closesAt_eq (data : Array UInt8) (e : Edit) : closesAt data e = closes data.toList e := by
  simp only [closesAt, closes, wholeLines, getD_toList]

/-- A closing deletion after state `g`: what `g` keeps of the rest with its
blank lines dropped. A held `"\r"` is kept: the rest no longer starts with
`"\n"`. -/
theorem dropG_dropGap (g : Gap) (T : List UInt8) :
    dropG g (dropGap T) = (if g == .held then [cr] else []) ++ dropGap T := by
  cases g
  · rfl
  · simp [dropG, dropGap_dropGap]
  · simp [dropG, dropGap_cr_dropGap]

theorem fwd_toList (data : Array UInt8) :
    ∀ (out : Array UInt8) (g : Gap) (pos : Nat) (L : List Edit), Fits data.size pos L →
      (fwd data out g pos L).toList = out.toList ++ dropG g (tailRef data.toList pos L)
  | out, g, pos, [], h => by
    have hspec := cut_spec data g pos data.size h (Nat.le_refl _) []
    rw [List.append_nil] at hspec
    have hd : data.toList.drop pos = seg data.toList pos data.size :=
      (List.take_of_length_le (by simp)).symm
    simp only [fwd, tailRef, hd, hspec]
    generalize cut data g pos data.size = c
    obtain ⟨b, st, n⟩ := c
    cases b <;> cases n <;>
      simp [kept, dropG, List.append_assoc, dropGap_nil, dropGap_cr_nil]
  | out, g, pos, e :: es, ⟨h0, h1, h2⟩ => by
    have hs : e.start ≤ data.size := Nat.le_trans h1 h2.le_len
    have hr : seg e.repl.toList 0 e.repl.size = e.repl.toList := List.take_of_length_le (by simp)
    simp only [fwd, tailRef]
    rw [List.append_assoc, cut_spec data g pos e.start h0 hs]
    have hspec2 := cut_spec e.repl (cut data g pos e.start).next 0 e.repl.size (Nat.zero_le _) (Nat.le_refl _)
    rw [hr] at hspec2
    rw [hspec2]
    generalize cut data g pos e.start = c1
    generalize cut e.repl c1.next 0 e.repl.size = c2
    obtain ⟨b1, st1, n1⟩ := c1
    obtain ⟨b2, st2, n2⟩ := c2
    rw [closesAt_eq]
    cases hc : closes data.toList e
    · simp only [Bool.false_eq_true, ↓reduceIte, dropC]
      rw [fwd_toList data _ _ e.stop es h2]
      cases b1 <;> cases b2 <;> simp [kept, List.append_assoc]
    · simp only [↓reduceIte, dropC]
      rw [fwd_toList data _ _ e.stop es h2, dropG_dropGap]
      cases b1 <;> cases b2 <;> cases n2 <;> simp [kept, dropG, List.append_assoc]

/-! ## Validation -/

/-- Edits in descending order, without overlap, all ending by `hi`. -/
def FitsDesc : Nat → List Edit → Prop
  | _, [] => True
  | hi, e :: es => e.start ≤ e.stop ∧ e.stop ≤ hi ∧ FitsDesc e.start es

theorem validate_fitsDesc (len : Nat) :
    ∀ (prev : Option Edit) (s : List Edit), validate len prev s = none →
      FitsDesc (match prev with | some n => n.start | none => len) s
  | _, [], _ => trivial
  | prev, e :: es, h => by
    unfold validate at h
    by_cases hr : inRange e len
    · simp only [hr, Bool.not_true, Bool.false_eq_true, ↓reduceIte] at h
      simp only [inRange, Bool.and_eq_true, decide_eq_true_eq] at hr
      have ih := fun h' => validate_fitsDesc len (some e) es h'
      cases prev with
      | none => exact ⟨hr.1, hr.2, ih h⟩
      | some n =>
        simp only at h
        by_cases hc : conflicts e n
        · simp [hc] at h
        · simp only [hc, Bool.false_eq_true, ↓reduceIte] at h
          simp only [conflicts, Bool.or_eq_true, decide_eq_true_eq, not_or] at hc
          exact ⟨hr.1, show e.stop ≤ n.start by omega, ih h⟩
    · simp [hr] at h

theorem fits_append_single (len : Nat) (e : Edit) :
    ∀ (pos : Nat) (L : List Edit),
      Fits len pos (L ++ [e]) ↔ (Fits e.start pos L ∧ e.start ≤ e.stop ∧ e.stop ≤ len)
  | pos, [] => by simp [Fits]
  | pos, a :: L => by
    simp only [List.cons_append, Fits, fits_append_single len e a.stop L, and_assoc]

theorem fitsDesc_reverse : ∀ (hi : Nat) (s : List Edit), FitsDesc hi s → Fits hi 0 s.reverse
  | hi, [], _ => Nat.zero_le _
  | hi, e :: es, ⟨h1, h2, h3⟩ => by
    rw [List.reverse_cons, fits_append_single]
    exact ⟨fitsDesc_reverse e.start es h3, h1, h2⟩

theorem validate_fits (len : Nat) (s : List Edit) (h : validate len none s = none) :
    Fits len 0 s.reverse :=
  fitsDesc_reverse len s (validate_fitsDesc len none s h)

/-- The Go loop's result, in closed form. -/
theorem foldl_stepRef (d : List UInt8) (s : List Edit) (h : validate d.length none s = none) :
    s.foldl stepRef d = tailRef d 0 s.reverse := by
  have := foldr_stepRef d 0 s.reverse (validate_fits _ s h)
  rw [← List.reverse_reverse s, List.foldl_reverse, List.reverse_reverse]
  simpa using this

/-- The generated splice's result, in closed form. -/
theorem splice_ok (data : Array UInt8) (es : Array Edit)
    (h : validate data.size none (sortDesc es.toList) = none) :
    splice data es = .ok (fwd data (Array.emptyWithCapacity data.size) .copy 0 (sortDesc es.toList).reverse) := by
  simp only [splice, h]

theorem sameAsGoLoop : Spec.sameAsGoLoop := by
  intro data es
  unfold splice spliceRef
  simp only [Array.length_toList]
  cases h : validate data.size none (sortDesc es.toList) with
  | some err => rfl
  | none =>
    simp only [Except.map]
    rw [fwd_toList data _ .copy 0 _ (validate_fits _ _ h)]
    rw [foldl_stepRef data.toList _ (by simpa using h)]
    simp [dropG]

/-! ## Closing the gap -/

theorem noCloseExactSpan : Spec.noCloseExactSpan := by
  intro d e h
  simp [stepRef, h]

theorem closeGapJoinsNoLines : Spec.closeGapJoinsNoLines := by
  intro d e hstop hc
  have hc' := hc
  simp only [closes, wholeLines, Bool.and_eq_true, Bool.or_eq_true, beq_iff_eq,
    decide_eq_true_eq, and_assoc] at hc'
  obtain ⟨_, hrepl, hstart, hlt, hend⟩ := hc'
  have hrepl : e.repl.toList = [] := by
    simpa [Array.isEmpty, List.isEmpty_iff] using hrepl
  obtain ⟨b1, b2, b3⟩ := gapLen_facts (d.drop e.stop)
  refine ⟨gapLen (d.drop e.stop), ?_, b1, ?_, ?_, ?_⟩
  · simp [stepRef, hc, hrepl]
  · simp at b2; omega
  · rcases hstart with h0 | h1
    · exact Or.inl h0
    · right
      rw [List.getD_eq_getElem?_getD] at h1
      rw [List.getElem?_eq_getElem (by omega)] at h1 ⊢
      simpa using h1
  · by_cases hk0 : gapLen (d.drop e.stop) = 0
    · rw [List.getD_eq_getElem?_getD, List.getElem?_eq_getElem (by omega)] at hend
      rw [hk0, Nat.add_zero, List.getElem?_eq_getElem (by omega)]
      simpa using hend
    · have := b3 (by omega)
      rw [List.getElem?_drop] at this
      have e1 : e.stop + gapLen (d.drop e.stop) - 1 = e.stop + (gapLen (d.drop e.stop) - 1) := by omega
      rw [e1]; exact this

theorem sortDesc_single (e : Edit) : sortDesc [e] = [e] := by
  simp [sortDesc]

theorem deleteLinesNeverJoins : Spec.deleteLinesNeverJoins := by
  intro data e hcg hrepl hlt hstop hstart hend
  have hval : validate data.size none (sortDesc #[e].toList) = none := by
    simp [sortDesc_single, validate, inRange]; omega
  have hcl : closes data.toList e = true := by
    have h1 : (e.start == 0 || data.toList.getD (e.start - 1) 0 == nl) = true := by
      rcases hstart with h0 | h1
      · simp [h0]
      · simp [List.getD_eq_getElem?_getD, Array.getElem?_toList, h1]
    have h2 : (data.toList.getD (e.stop - 1) 0 == nl) = true := by
      simp [List.getD_eq_getElem?_getD, Array.getElem?_toList, hend]
    have h3 : e.repl.isEmpty = true := by simp [Array.isEmpty, hrepl]
    simp only [closes, wholeLines, hcg, h1, h2, h3, Bool.true_and, Bool.and_true, decide_eq_true_eq]
    omega
  obtain ⟨k, k1, k2, k3, _, k5⟩ := closeGapJoinsNoLines data.toList e (by simpa using hstop) hcl
  have hsame := sameAsGoLoop data #[e]
  rw [splice_ok data #[e] hval] at hsame ⊢
  refine ⟨k, _, rfl, ?_, k2, by simpa using k3, by simpa using k5⟩
  simp only [Except.map, spliceRef, sortDesc_single, Array.length_toList] at hsame
  simp only [sortDesc_single, List.reverse_singleton] at hval hsame ⊢
  have hv : validate data.size none [e] = none := by simpa [sortDesc_single] using hval
  rw [hv] at hsame
  simpa [k1] using hsame

/-! ## Literal edits: the interleaving, front to back -/

theorem tailRef_literal (d : List UInt8) :
    ∀ (pos : Nat) (L : List Edit), (∀ e ∈ L, e.closeGap = false) → tailRef d pos L = interleave d pos L
  | pos, [], _ => rfl
  | pos, e :: es, h => by
    have hc : closes d e = false := by simp [closes, h e (by simp)]
    simp only [tailRef, interleave, hc, dropC, Bool.false_eq_true, ↓reduceIte,
      tailRef_literal d e.stop es (fun x hx => h x (by simp [hx]))]

theorem ascending_fits (len : Nat) : ∀ (pos : Nat) (L : List Edit), Ascending len pos L → Fits len pos L
  | _, [], h => h
  | _, _ :: es, ⟨h1, h2, h3⟩ => ⟨h1, h2, ascending_fits len _ es h3⟩

theorem take_len_add (P Q : List α) (i : Nat) : (P ++ Q).take (P.length + i) = P ++ Q.take i := by
  simp [List.take_append, List.take_of_length_le]

theorem drop_len_add (P Q : List α) (i : Nat) : (P ++ Q).drop (P.length + i) = Q.drop i := by
  simp [List.drop_append]

theorem sequential_gen (d : List UInt8) :
    ∀ (pos : Nat) (L : List Edit) (P : List UInt8) (delta : Int),
      Fits d.length pos L → (∀ e ∈ L, e.closeGap = false) → (P.length : Int) = pos + delta →
        sequential (P ++ d.drop pos) delta L = P ++ interleave d pos L
  | pos, [], P, delta, _, _, _ => by simp [sequential, interleave]
  | pos, e :: es, P, delta, ⟨h0, h1, h2⟩, hcg, hlen => by
    have hstop := h2.le_len
    have hs : (shift e delta).start = P.length + (e.start - pos) := by
      simp only [shift]; omega
    have ht : (shift e delta).stop = P.length + (e.stop - pos) := by
      simp only [shift]; omega
    have hcl : closes (P ++ d.drop pos) (shift e delta) = false := by
      simp [closes, shift, hcg e (by simp)]
    have hstep : stepRef (P ++ d.drop pos) (shift e delta) =
        (P ++ seg d pos e.start ++ e.repl.toList) ++ d.drop e.stop := by
      simp only [stepRef, hcl, Bool.false_eq_true, ↓reduceIte, hs, ht, take_len_add, drop_len_add,
        List.drop_drop]
      have : pos + (e.stop - pos) = e.stop := by omega
      simp [this, shift, List.append_assoc]
    simp only [sequential]
    rw [hstep, sequential_gen d e.stop es _ _ h2 (fun x hx => hcg x (by simp [hx]))]
    · simp [interleave, List.append_assoc]
    · have := length_seg d pos e.start (by omega)
      simp only [List.length_append, this, Array.length_toList]
      have s1 : ((e.stop - e.start : Nat) : Int) = (e.stop : Int) - e.start := by omega
      have s2 : ((e.start - pos : Nat) : Int) = (e.start : Int) - pos := by omega
      push_cast [s1, s2]; omega

theorem reverseIsSequential : Spec.reverseIsSequential := by
  intro d L hasc hcg
  have hf := ascending_fits _ _ _ hasc
  rw [List.foldl_reverse, foldr_stepRef d 0 L hf, tailRef_literal d 0 L hcg]
  have := sequential_gen d 0 L [] 0 hf hcg (by simp)
  simpa using this.symm

theorem sortDesc_perm (es : List Edit) : (sortDesc es).reverse.Perm es :=
  (List.reverse_perm _).trans (List.mergeSort_perm _ _)

theorem sortDesc_pairwise (es : List Edit) : (sortDesc es).Pairwise (fun a b => b.start ≤ a.start) := by
  have := List.pairwise_mergeSort (le := fun a b : Edit => decide (b.start ≤ a.start))
    (by intro a b c h1 h2; simp only [decide_eq_true_eq] at *; omega)
    (by intro a b; simp only [Bool.or_eq_true, decide_eq_true_eq]; omega) es
  simpa [sortDesc] using this

theorem changesOnlyEdits : Spec.changesOnlyEdits := by
  intro data es out hcg hok
  cases h : validate data.size none (sortDesc es.toList) with
  | some err => simp [splice, h] at hok
  | none =>
    rw [splice_ok data es h] at hok
    cases hok
    refine ⟨(sortDesc es.toList).reverse, sortDesc_perm _, ?_, ?_⟩
    · exact List.pairwise_reverse.mpr (sortDesc_pairwise _)
    · rw [fwd_toList data _ .copy 0 _ (validate_fits _ _ h)]
      have hcg' : ∀ e ∈ (sortDesc es.toList).reverse, e.closeGap = false := by
        intro e he
        exact hcg e (by simpa [sortDesc] using he)
      simp [dropG, tailRef_literal _ 0 _ hcg']

/-! ## What is refused -/

theorem overlap_symm {a b : Edit} : Overlap a b → Overlap b a := by
  unfold Overlap; omega

/-- `x` comes before `y` in the descending list without overlap. -/
def Rel (x y : Edit) : Prop :=
  y.stop ≤ x.start ∧ (y.start = x.start → y.stop = y.start ∧ x.stop = x.start)

theorem validate_inRange (len : Nat) :
    ∀ (prev : Option Edit) (s : List Edit), validate len prev s = none → ∀ y ∈ s, inRange y len = true
  | _, [], _ => by simp
  | prev, e :: es, h => by
    unfold validate at h
    by_cases hr : inRange e len
    · simp only [hr, Bool.not_true, Bool.false_eq_true, ↓reduceIte] at h
      have ih : validate len (some e) es = none → ∀ y ∈ es, inRange y len = true :=
        validate_inRange len (some e) es
      intro y hy
      rcases List.mem_cons.mp hy with rfl | hy
      · exact hr
      · cases prev with
        | none => exact ih h y hy
        | some n =>
          simp only at h
          by_cases hc : conflicts e n
          · simp [hc] at h
          · simp only [hc, Bool.false_eq_true, ↓reduceIte] at h; exact ih h y hy
    · simp [hr] at h

theorem validate_tail (len : Nat) (prev : Option Edit) (e : Edit) (es : List Edit)
    (h : validate len prev (e :: es) = none) :
    validate len (some e) es = none ∧ inRange e len = true ∧
      ∀ n, prev = some n → conflicts e n = false := by
  unfold validate at h
  by_cases hr : inRange e len
  · simp only [hr, Bool.not_true, Bool.false_eq_true, ↓reduceIte] at h
    cases prev with
    | none => exact ⟨h, hr, by simp⟩
    | some n =>
      simp only at h
      by_cases hc : conflicts e n
      · simp [hc] at h
      · simp only [hc, Bool.false_eq_true, ↓reduceIte] at h
        exact ⟨h, hr, by simp_all⟩
  · simp [hr] at h

theorem validate_rel (len : Nat) :
    ∀ (n : Edit) (s : List Edit), validate len (some n) s = none → n.start ≤ n.stop → ∀ y ∈ s, Rel n y
  | _, [], _, _ => by simp
  | n, e :: es, h, hn => by
    obtain ⟨ht, hr, hc⟩ := validate_tail len _ e es h
    have hc := hc n rfl
    simp only [inRange, Bool.and_eq_true, decide_eq_true_eq] at hr
    simp only [conflicts, Bool.or_eq_false_iff, decide_eq_false_iff_not, Bool.and_eq_false_iff,
      beq_eq_false_iff_ne, ne_eq] at hc
    have hne : Rel n e := by unfold Rel; omega
    intro y hy
    rcases List.mem_cons.mp hy with rfl | hy
    · exact hne
    · have hey := validate_rel len e es ht hr.1 y hy
      have hyr := validate_inRange len _ es ht y hy
      simp only [inRange, Bool.and_eq_true, decide_eq_true_eq] at hyr
      unfold Rel at *; omega

theorem validate_pairwise (len : Nat) :
    ∀ (prev : Option Edit) (s : List Edit), validate len prev s = none → s.Pairwise Rel
  | _, [], _ => List.Pairwise.nil
  | prev, e :: es, h => by
    obtain ⟨ht, hr, _⟩ := validate_tail len prev e es h
    simp only [inRange, Bool.and_eq_true, decide_eq_true_eq] at hr
    exact List.Pairwise.cons (validate_rel len e es ht hr.1) (validate_pairwise len _ es ht)

theorem validate_of (len : Nat) :
    ∀ (prev : Option Edit) (s : List Edit),
      s.Pairwise (fun a b => b.start ≤ a.start) → s.Pairwise (fun a b => ¬ Overlap a b) →
      (∀ y ∈ s, inRange y len = true) →
      (∀ n, prev = some n → ∀ y ∈ s, ¬ Overlap n y ∧ y.start ≤ n.start) →
      validate len prev s = none
  | _, [], _, _, _, _ => rfl
  | prev, e :: es, hs, ho, hr, hp => by
    rw [List.pairwise_cons] at hs ho
    have hre : inRange e len = true := hr e (by simp)
    unfold validate
    simp only [hre, Bool.not_true, Bool.false_eq_true, ↓reduceIte]
    have rest : validate len (some e) es = none :=
      validate_of len (some e) es hs.2 ho.2 (fun y hy => hr y (by simp [hy]))
        (fun n hn y hy => by cases hn; exact ⟨ho.1 y hy, hs.1 y hy⟩)
    cases prev with
    | none => exact rest
    | some n =>
      obtain ⟨hno, hle⟩ := hp n rfl e (by simp)
      have hc : conflicts e n = false := by
        simp only [conflicts, Bool.or_eq_false_iff, decide_eq_false_iff_not, Bool.and_eq_false_iff,
          beq_eq_false_iff_ne, ne_eq]
        unfold Overlap at hno; omega
      simp only [hc, Bool.false_eq_true, ↓reduceIte, rest]

theorem splice_ok_iff (data : Array UInt8) (es : Array Edit) :
    (∃ out, splice data es = .ok out) ↔ validate data.size none (sortDesc es.toList) = none := by
  cases h : validate data.size none (sortDesc es.toList) with
  | some err => simp [splice, h]
  | none => simp [splice, h]

theorem appliedIffValid : Spec.appliedIffValid := by
  intro data es
  rw [splice_ok_iff]
  have hperm := (List.mergeSort_perm es.toList (fun a b : Edit => decide (b.start ≤ a.start)))
  have hmem : ∀ e, e ∈ sortDesc es.toList ↔ e ∈ es := by
    intro e; simp [sortDesc]
  have hsymm : ∀ {x y : Edit}, ¬ Overlap x y → ¬ Overlap y x := fun h h' => h (overlap_symm h')
  constructor
  · intro h
    have hr := validate_inRange _ _ _ h
    refine ⟨fun e he => ?_, ?_⟩
    · have := hr e ((hmem e).mpr he)
      simpa [inRange] using this
    · have hp := validate_pairwise _ _ _ h
      have hno : (sortDesc es.toList).Pairwise (fun a b => ¬ Overlap a b) := by
        refine hp.imp_of_mem ?_
        intro a b ha hb hab
        have hbr := hr b hb
        simp only [inRange, Bool.and_eq_true, decide_eq_true_eq] at hbr
        unfold Rel at hab; unfold Overlap; omega
      exact hno.perm hperm hsymm
  · rintro ⟨hr, hp⟩
    apply validate_of
    · exact sortDesc_pairwise _
    · exact hp.perm hperm.symm hsymm
    · intro y hy
      have := hr y ((hmem y).mp hy)
      simpa [inRange] using this
    · simp

theorem overlapRefused : Spec.overlapRefused := by
  intro data es i j hi hj hne hov
  cases h : splice data es with
  | error err => exact ⟨err, rfl⟩
  | ok out =>
    exfalso
    obtain ⟨_, hp⟩ := (appliedIffValid data es).mp ⟨out, h⟩
    rw [List.pairwise_iff_getElem] at hp
    rcases Nat.lt_or_gt_of_ne hne with hlt | hlt
    · exact hp i j (by simpa) (by simpa) hlt (by simpa using hov)
    · exact hp j i (by simpa) (by simpa) hlt (by simpa using overlap_symm hov)

end RnavCore.Splice
