import Specs.Fingerprint

/-!
# Proofs: the plan fingerprint

Decimal numbers read back (`val_decimal`) and contain no NUL; a NUL-free
field followed by a NUL splits off uniquely (`split_nul`). Peeling the four
fields of each hunk in turn gives injectivity.
-/

namespace RnavCore.Fingerprint
open Spec

theorem digit_toNat (d : Nat) (h : d < 10) : ((48 + d).toUInt8).toNat = 48 + d := by
  simp [Nat.toUInt8, UInt8.toNat_ofNat]; omega

/-- Read decimal digits back. -/
def val (l : List UInt8) : Nat := l.foldl (fun acc b => acc * 10 + (b.toNat - 48)) 0

theorem val_decimal (n : Nat) : val (decimal n) = n := by
  rw [decimal]
  split
  · rename_i h; simp [val]; omega
  · rename_i h
    have ih' := val_decimal (n / 10)
    simp only [val, List.foldl_append, List.foldl_cons, List.foldl_nil] at ih' ⊢
    rw [ih', digit_toNat _ (Nat.mod_lt _ (by omega))]
    omega
termination_by n
decreasing_by omega

theorem decimal_ge (n : Nat) : ∀ b ∈ decimal n, 48 ≤ b.toNat := by
  rw [decimal]
  split
  · rename_i h; simp; omega
  · rename_i h
    intro b hb
    rcases List.mem_append.mp hb with hb | hb
    · exact decimal_ge (n / 10) b hb
    · rw [List.mem_singleton] at hb; subst hb; rw [digit_toNat _ (Nat.mod_lt _ (by omega))]; omega
termination_by n
decreasing_by omega

theorem nul_not_mem_decimal (n : Nat) : (0 : UInt8) ∉ decimal n := by
  intro h; have := decimal_ge n 0 h; simp at this

theorem split_nul : ∀ (a b x y : List UInt8), (0 : UInt8) ∉ a → (0 : UInt8) ∉ b →
    a ++ 0 :: x = b ++ 0 :: y → a = b ∧ x = y
  | [], [], _, _, _, _, h => by simpa using h
  | [], c :: b, _, _, _, hb, h => by
    simp only [List.nil_append, List.cons_append, List.cons.injEq] at h
    exact absurd (h.1 ▸ List.mem_cons_self) hb
  | c :: a, [], _, _, ha, _, h => by
    simp only [List.nil_append, List.cons_append, List.cons.injEq] at h
    exact absurd (h.1 ▸ List.mem_cons_self) ha
  | c :: a, d :: b, x, y, ha, hb, h => by
    simp only [List.cons_append, List.cons.injEq] at h
    obtain ⟨rfl, h⟩ := h
    have := split_nul a b x y (fun m => ha (List.mem_cons_of_mem _ m))
      (fun m => hb (List.mem_cons_of_mem _ m)) h
    exact ⟨by rw [this.1], this.2⟩

theorem go_toList : ∀ (out : Array UInt8) (L : List FpHunk),
    (go out L).toList = out.toList ++ L.flatMap hunkBytes
  | out, [] => by simp [go]
  | out, h :: hs => by
    simp [go, go_toList _ hs, hunkBytes]

theorem concatenates : Spec.concatenates := by
  intro hunks; simp [preimage, go_toList]

theorem hunkBytes_append (h : FpHunk) (R : List UInt8) :
    hunkBytes h ++ R =
      h.file.toList ++ 0 :: (decimal h.offset ++ 0 :: (decimal h.len ++ 0 :: (h.repl.toList ++ 0 :: R))) := by
  simp [hunkBytes]

theorem flat_inj : ∀ (a b : List FpHunk), (∀ h ∈ a, NulFree h) → (∀ h ∈ b, NulFree h) →
    a.flatMap hunkBytes = b.flatMap hunkBytes → a = b
  | [], [], _, _, _ => rfl
  | [], g :: _, _, _, h => by simp [hunkBytes] at h
  | g :: _, [], _, _, h => by simp [hunkBytes] at h
  | h :: hs, g :: gs, ha, hb, heq => by
    simp only [List.flatMap_cons, hunkBytes_append] at heq
    obtain ⟨hf, hr⟩ := ha h (by simp)
    obtain ⟨gf, gr⟩ := hb g (by simp)
    have nf : ∀ (x : FpHunk), (0 : UInt8) ∉ x.file → (0 : UInt8) ∉ x.file.toList := by simp
    have nr : ∀ (x : FpHunk), (0 : UInt8) ∉ x.repl → (0 : UInt8) ∉ x.repl.toList := by simp
    obtain ⟨e1, heq⟩ := split_nul _ _ _ _ (nf h hf) (nf g gf) heq
    obtain ⟨e2, heq⟩ := split_nul _ _ _ _ (nul_not_mem_decimal _) (nul_not_mem_decimal _) heq
    obtain ⟨e3, heq⟩ := split_nul _ _ _ _ (nul_not_mem_decimal _) (nul_not_mem_decimal _) heq
    obtain ⟨e4, heq⟩ := split_nul _ _ _ _ (nr h hr) (nr g gr) heq
    have o := congrArg val e2; rw [val_decimal, val_decimal] at o
    have l := congrArg val e3; rw [val_decimal, val_decimal] at l
    have rest := flat_inj hs gs (fun x hx => ha x (by simp [hx])) (fun x hx => hb x (by simp [hx])) heq
    cases h; cases g
    simp only at e1 e4 o l
    simp [Array.toList_inj.mp e1, Array.toList_inj.mp e4, o, l, rest]

theorem injective : Spec.injective := by
  intro a b ha hb h
  have := congrArg Array.toList h
  rw [concatenates, concatenates] at this
  exact Array.toList_inj.mp
    (flat_inj _ _ (fun x hx => ha x (by simpa using hx)) (fun x hx => hb x (by simpa using hx)) this)

theorem nulCollides : Spec.nulCollides := by
  refine ⟨#[⟨#[97], 1, 2, #[120, 0, 98, 0, 49, 0, 50, 0, 121]⟩],
    #[⟨#[97], 1, 2, #[120]⟩, ⟨#[98], 1, 2, #[121]⟩], fun h => ?_, ?_⟩
  · have := congrArg Array.size h; simp at this
  · have d1 : decimal 1 = [49] := by rw [decimal]; rfl
    have d2 : decimal 2 = [50] := by rw [decimal]; rfl
    rw [← Array.toList_inj, concatenates, concatenates]
    simp [hunkBytes, d1, d2]

end RnavCore.Fingerprint
