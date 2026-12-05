import Specs.Mask

/-!
# Proofs: the vote mask
-/

namespace RnavCore.Mask

theorem isVote_iff (b : UInt8) : isVote b = true ↔ (b = 48 ∨ b = 49 ∨ b = 63) := by
  simp [isVote, or_assoc]

theorem isEmpty_eq {α} (a : Array α) : a.isEmpty = decide (a.size = 0) := by
  rcases a with ⟨l⟩; cases l <;> simp

theorem firstBad_none (l : List UInt8) (i : Nat) :
    firstBad l i = none ↔ ∀ b ∈ l, isVote b = true := by
  induction l generalizing i with
  | nil => simp [firstBad]
  | cons b bs ih =>
    simp only [firstBad]
    split <;> simp_all

theorem firstBad_some (l : List UInt8) (i p : Nat) (h : firstBad l i = some p) :
    ∃ j, p = i + j ∧ ∃ hj : j < l.length, isVote l[j] = false ∧
      ∀ k (hk : k < j), isVote (l[k]'(by omega)) = true := by
  induction l generalizing i with
  | nil => simp [firstBad] at h
  | cons b bs ih =>
    simp only [firstBad] at h
    split at h
    · obtain ⟨j, rfl, hj, hbad, hpre⟩ := ih (i + 1) h
      refine ⟨j + 1, by omega, by simp; omega, by simpa using hbad, ?_⟩
      intro k hk
      cases k with
      | zero => simpa
      | succ k => simpa using hpre k (by omega)
    · cases h
      exact ⟨0, by omega, by simp, by simp_all, fun k hk => by omega⟩

theorem emptyAcceptsAll : Spec.emptyAcceptsAll := by
  intro id; simp [accepted]

theorem appliesExactlyOnes : Spec.appliesExactlyOnes := by
  intro mask id hpos
  have hne : mask.isEmpty = false := by
    rw [isEmpty_eq, decide_eq_false_iff_not]; omega
  simp only [accepted, hne, Bool.false_or, beq_iff_eq, Array.getD_eq_getD_getElem?]
  cases h : mask[id]? <;> simp

theorem zeroAndQuestionNeverApply : Spec.zeroAndQuestionNeverApply := by
  intro mask id h
  have hpos : mask.size > 0 := by
    rcases h with h | h <;>
    · have := (Array.getElem?_eq_some_iff.mp h).1; omega
  have hne : mask.isEmpty = false := by
    rw [isEmpty_eq, decide_eq_false_iff_not]; omega
  simp only [accepted, hne, Bool.false_or, Array.getD_eq_getD_getElem?]
  rcases h with h | h <;> simp [h]

theorem shortMaskLeavesTail : Spec.shortMaskLeavesTail := by
  intro mask id hpos hid
  have hne : mask.isEmpty = false := by
    rw [isEmpty_eq, decide_eq_false_iff_not]; omega
  simp only [accepted, hne, Bool.false_or, Array.getD_eq_getD_getElem?]
  simp [Array.getElem?_eq_none_iff.mpr hid]

theorem checkMaskAccepts : Spec.checkMaskAccepts := by
  intro mask classes
  by_cases he : mask.size = 0
  · have : mask.isEmpty = true := by simp [isEmpty_eq, he]
    simp [checkMask, this, he]
  · have hne : mask.isEmpty = false := by simp [isEmpty_eq, he]
    simp only [checkMask, hne, Bool.false_eq_true, ↓reduceIte, he, false_or, countCode]
    cases hb : firstBad mask.toList 0 with
    | some p =>
      simp only [reduceCtorEq, false_iff, not_and]
      intro hall
      have := (firstBad_none mask.toList 0).mpr (by
        intro b hb'; exact (isVote_iff b).mpr (hall b (by simpa using hb')))
      simp [this] at hb
    | none =>
      have hall := (firstBad_none mask.toList 0).mp hb
      have hall' : ∀ b ∈ mask, b = 48 ∨ b = 49 ∨ b = 63 := fun b hb' =>
        (isVote_iff b).mp (hall b (by simpa using hb'))
      have hsize : ¬ mask.size = 0 := he
      by_cases h1 : mask.size > classes.size
      · simp only [h1, ↓reduceIte, reduceCtorEq, false_iff, not_and]; omega
      · by_cases h2 : mask.size < (classes.toList.filter isCode).length
        · simp only [h1, h2, ↓reduceIte, reduceCtorEq, false_iff, not_and]; omega
        · simp only [h1, h2, ↓reduceIte, true_iff]; exact ⟨hall', by omega, by omega⟩

theorem badCharIsFirst : Spec.badCharIsFirst := by
  intro mask classes pos h
  by_cases he : mask.size = 0
  · have : mask.isEmpty = true := by simp [isEmpty_eq, he]
    simp [checkMask, this] at h
  · have hne : mask.isEmpty = false := by simp [isEmpty_eq, he]
    simp only [checkMask, hne, Bool.false_eq_true, ↓reduceIte] at h
    cases hb : firstBad mask.toList 0 with
    | some p =>
      simp only [hb, Option.some.injEq, MaskError.badChar.injEq] at h
      subst h
      obtain ⟨j, rfl, hj, hbad, hpre⟩ := firstBad_some _ _ _ hb
      simp only [Array.length_toList, Nat.zero_add] at hj ⊢
      refine ⟨hj, by simpa using hbad, fun i hi => by simpa using hpre i hi⟩
    | none =>
      simp only [hb] at h
      split at h
      · cases h
      · split at h <;> cases h

theorem codeCandidatesVoted : Spec.codeCandidatesVoted := by
  intro mask classes k hk hok hpos i hi hcode
  have hacc := (checkMaskAccepts mask classes).mp hok
  rcases hacc with h0 | ⟨_, _, hcount⟩
  · omega
  -- the first i+1 candidates are all code, so at least i+1 are
  have hik : i < k := (hk i hi).mp hcode
  have htake : (classes.toList.take (i + 1)).filter isCode = classes.toList.take (i + 1) := by
    rw [List.filter_eq_self]
    intro c hc
    obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hc
    simp only [List.length_take, Array.length_toList] at hj
    simp only [List.getElem_take, Array.getElem_toList]
    exact (hk j (by omega)).mpr (by omega)
  have hlen : i + 1 ≤ (classes.toList.filter isCode).length := by
    have := congrArg (List.filter isCode) (List.take_append_drop (i + 1) classes.toList)
    rw [List.filter_append, htake] at this
    have h2 := congrArg List.length this
    simp only [List.length_append, List.length_take, Array.length_toList] at h2
    omega
  omega

end RnavCore.Mask
