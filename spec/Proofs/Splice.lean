import Specs.Splice

/-!
# Proofs: splicing one file

The reference loop splices edits from the last to the first, each closing
deletion's gap stopping at the edit spliced before it. Under validation the
edits sit in ascending order without overlap (`Fits`), and the loop's
result has a closed form, `take pos d ++ tailRef d pos L` (`foldR_closed`,
`loopRef_reverse`): the bytes up to each edit, its replacement, and — after
a closing deletion — the rest from past the blank lines (`"\n"` or
`"\r\n"`) of the original bytes up to the next edit (`gapK`). `fwd`
computes the same closed form front to back (`fwd_toList`). The other specs
follow from the closed form.
-/

namespace RnavCore.Splice
open Spec

/-! ## Lists -/

/-- Bytes `[lo, hi)`. -/
abbrev seg (d : List UInt8) (lo hi : Nat) : List UInt8 := (d.drop lo).take (hi - lo)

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

/-- Blank lines at the front, as the reference loop counts them: they are whole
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

theorem getD_take_append (d X : List UInt8) (n i : Nat) (hn : n ≤ d.length) (hi : i < n) :
    (d.take n ++ X).getD i 0 = d.getD i 0 := by
  simp only [List.getD_eq_getElem?_getD]
  rw [List.getElem?_append_left (by simp; omega), List.getElem?_take]
  simp [hi]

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

theorem seg_drop (d : List UInt8) (lo hi k : Nat) : (seg d lo hi).drop k = seg d (lo + k) hi := by
  simp only [seg, List.drop_take, List.drop_drop]
  congr 1; omega

/-! ## The closed form of the reference loop -/

/-- Edits in ascending order, without overlap, within `[pos, len]`. -/
def Fits (len : Nat) : Nat → List Edit → Prop
  | pos, [] => pos ≤ len
  | pos, e :: es => pos ≤ e.start ∧ e.start ≤ e.stop ∧ Fits len e.stop es

theorem Fits.le_len : ∀ {len pos L}, Fits len pos L → pos ≤ len
  | _, _, [], h => h
  | _, _, _ :: _, ⟨h1, h2, h3⟩ => Nat.le_trans h1 (Nat.le_trans h2 h3.le_len)

theorem Fits.le_next : ∀ {len pos L}, Fits len pos L → pos ≤ nextStart len L
  | _, _, [], h => h
  | _, _, _ :: _, ⟨h1, _, _⟩ => h1

theorem Fits.next_le_len : ∀ {len pos L}, Fits len pos L → nextStart len L ≤ len
  | _, _, [], _ => Nat.le_refl _
  | _, _, _ :: _, ⟨_, h2, h3⟩ => Nat.le_trans h2 h3.le_len

theorem Fits.mono : ∀ {len p q L}, Fits len p L → q ≤ nextStart len L → Fits len q L
  | _, _, _, [], _, hq => hq
  | _, _, _, _ :: _, ⟨_, h2, h3⟩, hq => ⟨hq, h2, h3⟩

/-- How many bytes after `e` the gap takes: after a closing deletion, the
blank lines of `d` from its end up to the next edit. -/
def gapK (d : List UInt8) (e : Edit) (es : List Edit) : Nat :=
  if closes d e then gapLen (seg d e.stop (nextStart d.length es)) else 0

/-- The result from `pos` on of splicing `L` (ascending) into `d`. -/
def tailRef (d : List UInt8) : Nat → List Edit → List UInt8
  | pos, [] => d.drop pos
  | pos, e :: es => seg d pos e.start ++ e.repl.toList ++ tailRef d (e.stop + gapK d e es) es

theorem gapK_le (d : List UInt8) (e : Edit) (es : List Edit) (h : Fits d.length e.stop es) :
    e.stop + gapK d e es ≤ nextStart d.length es := by
  have h1 := h.le_next
  have h2 := h.next_le_len
  unfold gapK
  split
  · have := (gapLen_facts (seg d e.stop (nextStart d.length es))).2.1
    rw [length_seg d _ _ h2] at this
    omega
  · omega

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

/-- One step of the reference loop on a file whose bytes from `e.stop` on are
already spliced (`X`). -/
theorem stepRef_take_append (lim : Nat) (d X : List UInt8) (e : Edit) (h1 : e.start ≤ e.stop)
    (h2 : e.stop ≤ d.length) :
    stepRef lim (d.take e.stop ++ X) e =
      d.take e.start ++ e.repl.toList ++
        X.drop (if closes d e then gapLen (X.take (lim - e.stop)) else 0) := by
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
  · simp only [hc, ↓reduceIte, htake, hdropk, hdrop]
  · simp only [hc, Bool.false_eq_true, ↓reduceIte, htake, hdrop, List.drop_zero]

/-- The next `nextStart - q` bytes of the spliced rest are the file's own. -/
theorem tailRef_take (d : List UInt8) (q : Nat) (es : List Edit) (h : Fits d.length q es) :
    (tailRef d q es).take (nextStart d.length es - q) = seg d q (nextStart d.length es) := by
  cases es with
  | nil => rfl
  | cons n r =>
    obtain ⟨h0, h1, h2⟩ := h
    simp only [tailRef, nextStart, List.append_assoc]
    exact List.take_left' (length_seg d q n.start (Nat.le_trans h1 h2.le_len))

/-- Dropping bytes of the file before the next edit from the spliced rest. -/
theorem tailRef_drop (d : List UInt8) (q k : Nat) (es : List Edit) (h : Fits d.length q es)
    (hk : k ≤ nextStart d.length es - q) :
    (tailRef d q es).drop k = tailRef d (q + k) es := by
  cases es with
  | nil => simp [tailRef]
  | cons n r =>
    obtain ⟨h0, h1, h2⟩ := h
    have hl := length_seg d q n.start (Nat.le_trans h1 h2.le_len)
    simp only [nextStart] at hk
    simp only [tailRef, List.append_assoc]
    rw [List.drop_append_of_le_length (by omega), seg_drop]

/-- The reference loop's splicing, written over the ascending list: each edit's
gap stops at the start of the next. -/
def foldR (d : List UInt8) : List Edit → List UInt8
  | [] => d
  | e :: es => stepRef (nextStart d.length es) (foldR d es) e

theorem foldR_closed (d : List UInt8) :
    ∀ (pos : Nat) (L : List Edit), Fits d.length pos L → foldR d L = d.take pos ++ tailRef d pos L
  | pos, [], _ => by simp [foldR, tailRef]
  | pos, e :: es, ⟨h0, h1, h2⟩ => by
    simp only [foldR]
    rw [foldR_closed d e.stop es h2, stepRef_take_append _ d _ e h1 h2.le_len, tailRef_take d e.stop es h2]
    have hk : gapK d e es ≤ nextStart d.length es - e.stop := by
      have := gapK_le d e es h2; omega
    have hg : (if closes d e then gapLen (seg d e.stop (nextStart d.length es)) else 0) = gapK d e es := rfl
    rw [hg, tailRef_drop d e.stop _ es h2 hk, tailRef]
    have : d.take e.start = d.take pos ++ seg d pos e.start := by
      rw [← List.take_add]; congr 1; omega
    rw [this]; simp

/-- Where the loop's last splice stood: the start of the last edit. -/
def lastStart : Nat → List Edit → Nat
  | lim, [] => lim
  | _, e :: es => lastStart e.start es

theorem loopRef_append_single :
    ∀ (lim : Nat) (d : List UInt8) (A : List Edit) (e : Edit),
      loopRef lim d (A ++ [e]) = stepRef (lastStart lim A) (loopRef lim d A) e
  | lim, d, [], e => by simp [loopRef, lastStart]
  | lim, d, a :: A, e => by
    simp only [List.cons_append, loopRef, lastStart]
    exact loopRef_append_single a.start _ A e

theorem lastStart_append_single : ∀ (lim : Nat) (A : List Edit) (n : Edit), lastStart lim (A ++ [n]) = n.start
  | _, [], _ => rfl
  | _, a :: A, n => lastStart_append_single a.start A n

theorem lastStart_reverse (len : Nat) : ∀ es : List Edit, lastStart len es.reverse = nextStart len es
  | [] => rfl
  | n :: r => by rw [List.reverse_cons, lastStart_append_single]; rfl

/-- The reference loop over the descending list is `foldR` over the ascending one. -/
theorem loopRef_reverse (d : List UInt8) : ∀ L : List Edit, loopRef d.length d L.reverse = foldR d L
  | [] => rfl
  | e :: es => by
    rw [List.reverse_cons, loopRef_append_single, loopRef_reverse d es, lastStart_reverse]; rfl

/-! ## The forward pass -/

theorem toList_extract (a : Array UInt8) (lo hi : Nat) : (a.extract lo hi).toList = seg a.toList lo hi := by
  simp [Array.toList_extract, List.extract_eq_take_drop]

theorem getD_toList (a : Array UInt8) (i : Nat) : a.getD i 0 = a.toList.getD i 0 := by
  simp [Array.getD_eq_getD_getElem?, List.getD_eq_getElem?_getD]

theorem getD_eq_getElem (a : Array UInt8) (i : Nat) (h : i < a.size) :
    a.getD i 0 = a.toList[i]'(by simpa using h) := by
  rw [getD_toList, List.getD_eq_getElem?_getD, List.getElem?_eq_getElem (by simpa using h)]; rfl

theorem skipGapAux_eq (src : Array UInt8) (rem lo : Nat) (hhi : lo + rem ≤ src.size) :
    skipGapAux src lo rem = lo + gapLen (seg src.toList lo (lo + rem)) := by
  match rem with
  | 0 => simp [skipGapAux, gapLen]
  | rem + 1 =>
    have hc := seg_cons src.toList lo (lo + (rem + 1)) (by omega) (by simpa using hhi)
    rw [← getD_eq_getElem src lo (by omega)] at hc
    unfold skipGapAux
    by_cases hn : src.getD lo 0 == nl
    · simp only [hn, ↓reduceIte]
      have h1 : lo + 1 + rem = lo + (rem + 1) := by omega
      rw [skipGapAux_eq src rem (lo + 1) (by omega), h1, hc, beq_iff_eq.mp hn, gapLen_nl]; omega
    · simp only [hn, Bool.false_eq_true, ↓reduceIte]
      match rem with
      | 0 =>
        simp only [beq_iff_eq] at hn
        rw [hc, seg_nil _ _ _ (by omega), gapLen_stop _ _ hn (by simp)]; simp
      | rem' + 1 =>
        by_cases hm : src.getD lo 0 == cr && src.getD (lo + 1) 0 == nl
        · simp only [hm, ↓reduceIte]
          simp only [Bool.and_eq_true, beq_iff_eq] at hm
          obtain ⟨hcr, hnl⟩ := hm
          have hc2 := seg_cons src.toList (lo + 1) (lo + (rem' + 1 + 1)) (by omega) (by simpa using hhi)
          rw [← getD_eq_getElem src (lo + 1) (by omega)] at hc2
          have h2 : lo + 2 + rem' = lo + (rem' + 1 + 1) := by omega
          have h12 : lo + 1 + 1 = lo + 2 := by omega
          rw [skipGapAux_eq src rem' (lo + 2) (by omega), h2, hc, hc2, hcr, hnl, gapLen_crnl, h12]; omega
        · simp only [hm, Bool.false_eq_true, ↓reduceIte]
          simp only [beq_iff_eq] at hn
          simp only [Bool.and_eq_true, beq_iff_eq, not_and] at hm
          have hc2 := seg_cons src.toList (lo + 1) (lo + (rem' + 1 + 1)) (by omega) (by simpa using hhi)
          rw [← getD_eq_getElem src (lo + 1) (by omega)] at hc2
          rw [hc, gapLen_stop _ _ hn]
          · simp
          · intro hcr; rw [hc2]; simpa using hm hcr
termination_by rem

/-- `skipGap` passes exactly the blank lines the reference loop's scan counts. -/
theorem skipGap_eq (src : Array UInt8) (lo hi : Nat) (hhi : hi ≤ src.size) (hle : lo ≤ hi) :
    skipGap src lo hi = lo + gapLen (seg src.toList lo hi) := by
  unfold skipGap
  have := skipGapAux_eq src (hi - lo) lo (by omega)
  rwa [show lo + (hi - lo) = hi by omega] at this

theorem closesAt_eq (data : Array UInt8) (e : Edit) : closesAt data e = closes data.toList e := by
  simp only [closesAt, closes, wholeLines, getD_toList]

theorem fwd_toList (data : Array UInt8) :
    ∀ (out : Array UInt8) (pos : Nat) (L : List Edit), Fits data.size pos L →
      (fwd data out pos L).toList = out.toList ++ tailRef data.toList pos L
  | out, pos, [], h => by
    have hd : data.toList.drop pos = seg data.toList pos data.size :=
      (List.take_of_length_le (by simp)).symm
    simp only [fwd, tailRef]
    rw [Array.toList_append, toList_extract, hd]
  | out, pos, e :: es, ⟨h0, h1, h2⟩ => by
    have h2' : Fits data.toList.length e.stop es := by simpa using h2
    have hp : (if closesAt data e then skipGap data e.stop (nextStart data.size es) else e.stop) =
        e.stop + gapK data.toList e es := by
      rw [closesAt_eq]; unfold gapK; simp only [Array.length_toList]
      split
      · exact skipGap_eq data _ _ h2.next_le_len h2.le_next
      · simp
    have hf : Fits data.size (e.stop + gapK data.toList e es) es :=
      h2.mono (by have := gapK_le data.toList e es h2'; simpa using this)
    simp only [fwd]
    rw [hp, fwd_toList data _ _ es hf]
    simp [tailRef]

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

/-- The reference loop's result, in closed form. -/
theorem loopRef_closed (d : List UInt8) (s : List Edit) (h : validate d.length none s = none) :
    loopRef d.length d s = tailRef d 0 s.reverse := by
  have := foldR_closed d 0 s.reverse (validate_fits _ s h)
  rw [← loopRef_reverse, List.reverse_reverse] at this
  simpa using this

/-- The generated splice's result, in closed form. -/
theorem splice_ok (data : Array UInt8) (es : Array Edit)
    (h : validate data.size none (sortDesc es.toList.reverse) = none) :
    splice data es = .ok (fwd data #[] 0 (sortDesc es.toList.reverse).reverse) := by
  simp only [splice, h]

theorem sameAsGoLoop : Spec.sameAsGoLoop := by
  intro data es
  unfold splice spliceRef
  simp only [Array.length_toList]
  cases h : validate data.size none (sortDesc es.toList.reverse) with
  | some err => rfl
  | none =>
    simp only [Except.map]
    rw [fwd_toList data _ 0 _ (validate_fits _ _ h)]
    have hl := loopRef_closed data.toList _ (by simpa using h)
    simp only [Array.length_toList] at hl
    rw [hl]
    simp

/-! ## Closing the gap -/

theorem noCloseExactSpan : Spec.noCloseExactSpan := by
  intro lim d e h
  simp [stepRef, h]

/-- What the gap after a closing deletion takes, `gapLen (seg d e.stop lim)`
bytes: whole blank lines that end by `lim`, cut right after a newline. -/
theorem gap_facts (lim : Nat) (d : List UInt8) (e : Edit) (hlim : e.stop ≤ lim) (hlen : lim ≤ d.length)
    (hc : closes d e = true) :
    BlankLines ((d.drop e.stop).take (gapLen (seg d e.stop lim))) ∧
      e.stop + gapLen (seg d e.stop lim) ≤ lim ∧
      d[e.stop + gapLen (seg d e.stop lim) - 1]? = some nl ∧
      e.closeGap = true ∧ e.repl.size = 0 ∧ e.start < e.stop ∧
      (e.start = 0 ∨ d[e.start - 1]? = some nl) ∧ d[e.stop - 1]? = some nl := by
  have hc' := hc
  simp only [closes, wholeLines, Bool.and_eq_true, Bool.or_eq_true, beq_iff_eq,
    decide_eq_true_eq, and_assoc] at hc'
  obtain ⟨hcg, hrepl, hstart, hlt, hend⟩ := hc'
  have hrepl : e.repl.size = 0 := by simpa [Array.isEmpty] using hrepl
  have hend' : d[e.stop - 1]? = some nl := by
    rw [List.getD_eq_getElem?_getD, List.getElem?_eq_getElem (by omega)] at hend
    rw [List.getElem?_eq_getElem (by omega)]; simpa using hend
  obtain ⟨b1, b2, b3⟩ := gapLen_facts (seg d e.stop lim)
  generalize hk : gapLen (seg d e.stop lim) = k at b1 b2 b3
  have hl := length_seg d e.stop lim hlen
  refine ⟨?_, by omega, ?_, hcg, hrepl, hlt, ?_, hend'⟩
  · have : (d.drop e.stop).take k = (seg d e.stop lim).take k := by
      simp only [seg, List.take_take]; congr 1; omega
    rw [this]; exact b1
  · by_cases hk0 : k = 0
    · rw [hk0, Nat.add_zero]; exact hend'
    · have hb := b3 (by omega)
      simp only [seg, List.getElem?_take, List.getElem?_drop] at hb
      have e1 : e.stop + k - 1 = e.stop + (k - 1) := by omega
      rw [e1]
      have hk1 : k - 1 < lim - e.stop := by omega
      simpa [hk1] using hb
  · rcases hstart with h0 | h1
    · exact Or.inl h0
    · right
      rw [List.getD_eq_getElem?_getD] at h1
      rw [List.getElem?_eq_getElem (by omega)] at h1 ⊢
      simpa using h1

theorem closeGapJoinsNoLines : Spec.closeGapJoinsNoLines := by
  intro lim d e hlim hlen hc
  obtain ⟨b1, b2, b3, _, hrepl, _, hstart, _⟩ := gap_facts lim d e hlim hlen hc
  have hrepl : e.repl.toList = [] := by simpa using hrepl
  refine ⟨gapLen (seg d e.stop lim), ?_, b1, b2, hstart, b3⟩
  simp [stepRef, hc, hrepl]

theorem deleteLinesNeverJoins : Spec.deleteLinesNeverJoins := by
  intro data e hcg hrepl hlt hstop hstart hend
  have hs : sortDesc (#[e].toList.reverse) = [e] := by simp [sortDesc]
  have hval : validate data.size none (sortDesc #[e].toList.reverse) = none := by
    rw [hs]; simp [validate, inRange]; omega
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
  obtain ⟨k, k1, k2, k3, _, k5⟩ :=
    closeGapJoinsNoLines data.toList.length data.toList e (by simpa using hstop) (Nat.le_refl _) hcl
  have hsame := sameAsGoLoop data #[e]
  rw [splice_ok data #[e] hval] at hsame ⊢
  refine ⟨k, _, rfl, ?_, k2, by simpa using k3, by simpa using k5⟩
  have hv : validate data.toList.length none [e] = none := by
    rw [← hs]; simpa using hval
  simp only [Except.map, spliceRef, hs, hv, loopRef, Except.ok.injEq] at hsame
  simp only [hs] at hsame ⊢
  rw [hsame, k1]

/-! ## Whole-line deletions: the gaps stay before the next edit -/

/-- The gap counts of the closed form, one per edit. -/
def ksOf (d : List UInt8) : List Edit → List Nat
  | [] => []
  | e :: es => gapK d e es :: ksOf d es

theorem tailRef_gaps (d : List UInt8) :
    ∀ (pos : Nat) (L : List Edit), tailRef d pos L = interleaveGaps d pos L (ksOf d L)
  | _, [] => rfl
  | pos, e :: es => by
    simp only [tailRef, interleaveGaps, ksOf, List.headD_cons, List.tail_cons, tailRef_gaps d _ es]

theorem gapOK_of (d : List UInt8) (e : Edit) (es : List Edit) (h : Fits d.length e.stop es) :
    GapOK d e (nextStart d.length es) (gapK d e es) := by
  unfold gapK
  split
  · rename_i hc
    obtain ⟨b1, b2, _, hcg, hrepl, hlt, hstart, hend⟩ :=
      gap_facts (nextStart d.length es) d e h.le_next h.next_le_len hc
    exact Or.inr ⟨hcg, hrepl, hlt, hstart, hend, b2, b1⟩
  · exact Or.inl rfl

theorem gapsOK_ksOf (d : List UInt8) : ∀ (pos : Nat) (L : List Edit), Fits d.length pos L → GapsOK d L (ksOf d L)
  | _, [], _ => trivial
  | _, [e], ⟨_, _, h2⟩ => gapOK_of d e [] h2
  | _, e :: n :: es, ⟨_, _, h2⟩ => ⟨gapOK_of d e (n :: es) h2, gapsOK_ksOf d e.stop (n :: es) h2⟩

/-! ## Literal edits: the interleaving, front to back -/

theorem tailRef_literal (d : List UInt8) :
    ∀ (pos : Nat) (L : List Edit), (∀ e ∈ L, e.closeGap = false) → tailRef d pos L = interleave d pos L
  | pos, [], _ => rfl
  | pos, e :: es, h => by
    have hc : gapK d e es = 0 := by simp [gapK, closes, h e (by simp)]
    simp only [tailRef, interleave, hc, Nat.add_zero,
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
    have hstep : stepRef (P ++ d.drop pos).length (P ++ d.drop pos) (shift e delta) =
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
  rw [loopRef_reverse, foldR_closed d 0 L hf, tailRef_literal d 0 L hcg]
  have := sequential_gen d 0 L [] 0 hf hcg (by simp)
  simpa using this.symm

theorem sortDesc_perm (es : List Edit) : (sortDesc es).reverse.Perm es :=
  (List.reverse_perm _).trans (List.mergeSort_perm _ _)

theorem sortDesc_pairwise (es : List Edit) : (sortDesc es).Pairwise (fun a b => b.start ≤ a.start) := by
  have := List.pairwise_mergeSort (le := fun a b : Edit => decide (b.start ≤ a.start))
    (by intro a b c h1 h2; simp only [decide_eq_true_eq] at *; omega)
    (by intro a b; simp only [Bool.or_eq_true, decide_eq_true_eq]; omega) es
  simpa [sortDesc] using this

/-- The splice's order: sorted by start, edits at one offset in the order
given (the sort is stable, and runs on the reversed list in descending
order). -/
theorem inOrder_sortDesc (es : List Edit) : InOrder (sortDesc es.reverse).reverse es := by
  refine ⟨(sortDesc_perm es.reverse).trans (List.reverse_perm es),
    List.pairwise_reverse.mpr (sortDesc_pairwise _), fun n => ?_⟩
  let p := fun e : Edit => e.start == n
  have hpw : (es.reverse.filter p).Pairwise (fun a b => decide (b.start ≤ a.start)) := by
    apply List.pairwise_of_forall_mem_list
    intro a ha b hb
    simp only [List.mem_filter, p, beq_iff_eq] at ha hb
    simp [ha.2, hb.2]
  have hsub : List.Sublist (es.reverse.filter p) (sortDesc es.reverse) :=
    List.sublist_mergeSort
      (by intro a b c h1 h2; simp only [decide_eq_true_eq] at *; omega)
      (by intro a b; simp only [Bool.or_eq_true, decide_eq_true_eq]; omega) hpw (List.filter_sublist)
  have hsub2 : List.Sublist (es.reverse.filter p) ((sortDesc es.reverse).filter p) := by
    have := hsub.filter p
    simpa [List.filter_filter, Bool.and_self] using this
  have hperm : ((sortDesc es.reverse).filter p).Perm (es.reverse.filter p) :=
    (List.mergeSort_perm _ _).filter p
  have heq := hsub2.eq_of_length hperm.length_eq.symm
  show (sortDesc es.reverse).reverse.filter p = es.filter p
  rw [List.filter_reverse, ← heq, List.filter_reverse, List.reverse_reverse]

theorem changesOnlyEdits : Spec.changesOnlyEdits := by
  intro data es out hcg hok
  cases h : validate data.size none (sortDesc es.toList.reverse) with
  | some err => simp [splice, h] at hok
  | none =>
    rw [splice_ok data es h] at hok
    cases hok
    refine ⟨(sortDesc es.toList.reverse).reverse, inOrder_sortDesc _, ?_⟩
    rw [fwd_toList data _ 0 _ (validate_fits _ _ h)]
    have hcg' : ∀ e ∈ (sortDesc es.toList.reverse).reverse, e.closeGap = false := by
      intro e he
      exact hcg e (by simpa [sortDesc] using he)
    simp [tailRef_literal _ 0 _ hcg']

theorem changesOnlyEditsAndGaps : Spec.changesOnlyEditsAndGaps := by
  intro data es out hok
  cases h : validate data.size none (sortDesc es.toList.reverse) with
  | some err => simp [splice, h] at hok
  | none =>
    rw [splice_ok data es h] at hok
    cases hok
    have hf := validate_fits _ _ h
    refine ⟨_, ksOf data.toList (sortDesc es.toList.reverse).reverse, inOrder_sortDesc _,
      gapsOK_ksOf _ 0 _ (by simpa using hf), ?_⟩
    rw [fwd_toList data _ 0 _ hf, ← tailRef_gaps]
    simp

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
    (∃ out, splice data es = .ok out) ↔ validate data.size none (sortDesc es.toList.reverse) = none := by
  cases h : validate data.size none (sortDesc es.toList.reverse) with
  | some err => simp [splice, h]
  | none => simp [splice, h]

theorem appliedIffValid : Spec.appliedIffValid := by
  intro data es
  rw [splice_ok_iff]
  have hperm : (sortDesc es.toList.reverse).Perm es.toList :=
    (List.mergeSort_perm _ _).trans (List.reverse_perm _)
  have hmem : ∀ e, e ∈ sortDesc es.toList.reverse ↔ e ∈ es := by
    intro e; simp [sortDesc]
  have hsymm : ∀ {x y : Edit}, ¬ Overlap x y → ¬ Overlap y x := fun h h' => h (overlap_symm h')
  constructor
  · intro h
    have hr := validate_inRange _ _ _ h
    refine ⟨fun e he => ?_, ?_⟩
    · have := hr e ((hmem e).mpr he)
      simpa [inRange] using this
    · have hp := validate_pairwise _ _ _ h
      have hno : (sortDesc es.toList.reverse).Pairwise (fun a b => ¬ Overlap a b) := by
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
