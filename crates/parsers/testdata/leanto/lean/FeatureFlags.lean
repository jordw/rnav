import Leanto

/-!
# Feature flags: percentage rollouts

A user is in a flag's rollout when the flag's hash bucket for them (0..99)
is below the rollout percentage. The bucket is FNV-1a (32-bit) over the
UTF-8 bytes of `flag ++ ":" ++ userId`, taken modulo 100, so every service
that hashes the same bytes puts the same user in the same bucket, whatever
language it is written in. Raising the percentage only ever adds users.
-/

namespace Examples.FeatureFlags

/-- 32-bit FNV-1a over a byte sequence (offset basis 2166136261, prime 16777619). -/
@[leanto] def fnv1a (bytes : ByteArray) : UInt32 :=
  bytes.foldl (fun h b => (h ^^^ b.toUInt32) * 16777619) 2166136261

/-- The user's bucket for a flag, in `0..99`. -/
@[leanto] def bucket (flag userId : String) : Nat :=
  (fnv1a (flag ++ ":" ++ userId).toUTF8).toNat % 100

/-- Is the user in the flag's rollout at `percent`%? -/
@[leanto] def inRollout (flag userId : String) (percent : Nat) : Bool :=
  bucket flag userId < percent

end Examples.FeatureFlags
