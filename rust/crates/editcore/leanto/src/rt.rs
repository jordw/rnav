//! leanto runtime for Rust. Copied to `src/rt.rs` by `leanto gen --to rs`, or
//! a dependency, the crate `leanto-rt` (`leanto gen --to rs --runtime package`).
//!
//! The types generated code is written in, with Lean's semantics (docs/design.md
//! §3.4):
//! - [`Nat`] and [`Int`]: arbitrary precision, stored as a `u64`/`i64` until
//!   a result overflows, then as a shared big integer. `Nat` subtraction
//!   truncates at zero; division by zero is zero and modulo zero is the
//!   dividend; `Int` `/` and `%` are Euclidean.
//! - [`List`] (Lean's `List` and `Array`) and [`Map`] (`Std.HashMap`):
//!   immutable values behind an `Arc`. Clones are cheap; an update copies
//!   only when the value is shared, so a uniquely held list is updated in
//!   place, as Lean does.
//!
//! Generated code passes every value by value (it is moved where Lean would
//! consume it, cloned where Lean would increment a reference count), so
//! functions here take `self` and arguments by value too, except lookups.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

/// The leanto version this runtime belongs to.
pub const VERSION: &str = "0.2.0";

/// Exists only in this version of the runtime. A crate generated with
/// `--runtime package` depends on the `leanto-rt` crate and refers to the
/// constant of the leanto version that generated it, so a runtime of another
/// version fails to compile (the runtime's internals change between leanto
/// versions).
pub const VERSION_0_2_0: &str = VERSION;

// `Nat` and `Int` (and what takes or returns them) need the `bigint` feature,
// which `leanto gen` turns on exactly when the generated code uses them: a
// crate over fixed-width integers, strings and collections has no num-* crate.
#[cfg(feature = "bigint")]
use std::cmp::Ordering;
#[cfg(feature = "bigint")]
use std::ops::{Add, BitAnd, BitOr, BitXor, Div, Mul, Neg, Rem, Shl, Shr, Sub};
#[cfg(feature = "bigint")]
use std::str::FromStr;

#[cfg(feature = "bigint")]
use num_bigint::{BigInt, BigUint};
#[cfg(feature = "bigint")]
use num_integer::Integer;
#[cfg(feature = "bigint")]
use num_traits::{Signed, ToPrimitive};

// ---------------------------------------------------------------------------
// Nat

#[cfg(feature = "bigint")]
/// Lean's `Nat`: a natural number of any size.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Nat(N);

#[cfg(feature = "bigint")]
/// Invariant: `Big` only holds values above `u64::MAX`.
#[derive(Clone, PartialEq, Eq, Hash)]
enum N {
    Small(u64),
    Big(Arc<BigUint>),
}

#[cfg(feature = "bigint")]
impl Nat {
    pub const ZERO: Nat = Nat(N::Small(0));

    fn of_big(b: BigUint) -> Nat {
        match b.to_u64() {
            Some(n) => Nat(N::Small(n)),
            None => Nat(N::Big(Arc::new(b))),
        }
    }

    fn to_big(&self) -> BigUint {
        match &self.0 {
            N::Small(n) => BigUint::from(*n),
            N::Big(b) => (**b).clone(),
        }
    }

    /// A literal too large for `u64`.
    pub fn lit(digits: &str) -> Nat {
        digits.parse().expect("a decimal literal")
    }

    pub fn from_usize(n: usize) -> Nat {
        Nat(N::Small(n as u64))
    }

    pub fn to_u64(&self) -> Option<u64> {
        match &self.0 {
            N::Small(n) => Some(*n),
            N::Big(_) => None,
        }
    }

    /// The value as an index; `None` if it is beyond any possible length.
    pub fn to_usize(&self) -> Option<usize> {
        self.to_u64().and_then(|n| usize::try_from(n).ok())
    }

    /// The value modulo 2^64 (`UInt64.ofNat`).
    pub fn to_u64_wrapping(&self) -> u64 {
        match &self.0 {
            N::Small(n) => *n,
            N::Big(b) => b.iter_u64_digits().next().unwrap_or(0),
        }
    }

    /// The value modulo 2^32 (`UInt32.ofNat`).
    pub fn to_u32_wrapping(&self) -> u32 {
        self.to_u64_wrapping() as u32
    }

    /// The value modulo 2^16 (`UInt16.ofNat`).
    pub fn to_u16_wrapping(&self) -> u16 {
        self.to_u64_wrapping() as u16
    }

    /// The value modulo 2^8 (`UInt8.ofNat`).
    pub fn to_u8_wrapping(&self) -> u8 {
        self.to_u64_wrapping() as u8
    }
}

#[cfg(feature = "bigint")]
impl Default for Nat {
    fn default() -> Nat {
        Nat::ZERO
    }
}

#[cfg(feature = "bigint")]
impl From<u64> for Nat {
    fn from(n: u64) -> Nat {
        Nat(N::Small(n))
    }
}

#[cfg(feature = "bigint")]
impl From<BigUint> for Nat {
    fn from(b: BigUint) -> Nat {
        Nat::of_big(b)
    }
}

#[cfg(feature = "bigint")]
impl From<&Nat> for BigUint {
    fn from(n: &Nat) -> BigUint {
        n.to_big()
    }
}

#[cfg(feature = "bigint")]
impl FromStr for Nat {
    type Err = num_bigint::ParseBigIntError;
    fn from_str(s: &str) -> Result<Nat, Self::Err> {
        match s.parse::<u64>() {
            Ok(n) => Ok(Nat(N::Small(n))),
            Err(_) => s.parse::<BigUint>().map(Nat::of_big),
        }
    }
}

#[cfg(feature = "bigint")]
impl fmt::Display for Nat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            N::Small(n) => fmt::Display::fmt(n, f),
            N::Big(b) => fmt::Display::fmt(b, f),
        }
    }
}

#[cfg(feature = "bigint")]
impl fmt::Debug for Nat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[cfg(feature = "bigint")]
impl Ord for Nat {
    fn cmp(&self, other: &Nat) -> Ordering {
        match (&self.0, &other.0) {
            (N::Small(a), N::Small(b)) => a.cmp(b),
            (N::Small(_), N::Big(_)) => Ordering::Less,
            (N::Big(_), N::Small(_)) => Ordering::Greater,
            (N::Big(a), N::Big(b)) => a.cmp(b),
        }
    }
}

#[cfg(feature = "bigint")]
impl PartialOrd for Nat {
    fn partial_cmp(&self, other: &Nat) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(feature = "bigint")]
impl PartialEq<u64> for Nat {
    fn eq(&self, other: &u64) -> bool {
        self.0 == N::Small(*other)
    }
}

#[cfg(feature = "bigint")]
impl PartialEq<Nat> for u64 {
    fn eq(&self, other: &Nat) -> bool {
        other == self
    }
}

#[cfg(feature = "bigint")]
impl PartialOrd<u64> for Nat {
    fn partial_cmp(&self, other: &u64) -> Option<Ordering> {
        Some(self.cmp(&Nat::from(*other)))
    }
}

#[cfg(feature = "bigint")]
impl PartialOrd<Nat> for u64 {
    fn partial_cmp(&self, other: &Nat) -> Option<Ordering> {
        Some(Nat::from(*self).cmp(other))
    }
}

#[cfg(feature = "bigint")]
fn nat_add(a: &Nat, b: &Nat) -> Nat {
    if let (N::Small(x), N::Small(y)) = (&a.0, &b.0)
        && let Some(z) = x.checked_add(*y)
    {
        return Nat(N::Small(z));
    }
    Nat::of_big(a.to_big() + b.to_big())
}

#[cfg(feature = "bigint")]
/// Truncates at zero: `3 - 5 = 0`.
fn nat_sub(a: &Nat, b: &Nat) -> Nat {
    if a <= b {
        return Nat::ZERO;
    }
    if let (N::Small(x), N::Small(y)) = (&a.0, &b.0) {
        return Nat(N::Small(x - y));
    }
    Nat::of_big(a.to_big() - b.to_big())
}

#[cfg(feature = "bigint")]
fn nat_mul(a: &Nat, b: &Nat) -> Nat {
    if let (N::Small(x), N::Small(y)) = (&a.0, &b.0)
        && let Some(z) = x.checked_mul(*y)
    {
        return Nat(N::Small(z));
    }
    Nat::of_big(a.to_big() * b.to_big())
}

#[cfg(feature = "bigint")]
/// Division by zero is zero.
fn nat_div(a: &Nat, b: &Nat) -> Nat {
    if *b == 0 {
        return Nat::ZERO;
    }
    if let (N::Small(x), N::Small(y)) = (&a.0, &b.0) {
        return Nat(N::Small(x / y));
    }
    Nat::of_big(a.to_big() / b.to_big())
}

#[cfg(feature = "bigint")]
/// Modulo zero is the dividend.
fn nat_rem(a: &Nat, b: &Nat) -> Nat {
    if *b == 0 {
        return a.clone();
    }
    if let (N::Small(x), N::Small(y)) = (&a.0, &b.0) {
        return Nat(N::Small(x % y));
    }
    Nat::of_big(a.to_big() % b.to_big())
}

#[cfg(feature = "bigint")]
fn nat_shl(a: &Nat, b: &Nat) -> Nat {
    if *a == 0 {
        return Nat::ZERO;
    }
    let s = b.to_usize().expect("leanto: shift amount out of range");
    if let N::Small(x) = &a.0
        && s < 64
        && x.leading_zeros() as usize >= s
    {
        return Nat(N::Small(x << s));
    }
    Nat::of_big(a.to_big() << s)
}

#[cfg(feature = "bigint")]
fn nat_shr(a: &Nat, b: &Nat) -> Nat {
    let Some(s) = b.to_u64() else {
        return Nat::ZERO;
    };
    match &a.0 {
        N::Small(x) => Nat(N::Small(if s >= 64 { 0 } else { x >> s })),
        N::Big(x) => match usize::try_from(s) {
            Ok(s) => Nat::of_big(&**x >> s),
            Err(_) => Nat::ZERO,
        },
    }
}

#[cfg(feature = "bigint")]
fn nat_and(a: &Nat, b: &Nat) -> Nat {
    if let (N::Small(x), N::Small(y)) = (&a.0, &b.0) {
        return Nat(N::Small(x & y));
    }
    Nat::of_big(a.to_big() & b.to_big())
}

#[cfg(feature = "bigint")]
fn nat_or(a: &Nat, b: &Nat) -> Nat {
    if let (N::Small(x), N::Small(y)) = (&a.0, &b.0) {
        return Nat(N::Small(x | y));
    }
    Nat::of_big(a.to_big() | b.to_big())
}

#[cfg(feature = "bigint")]
fn nat_xor(a: &Nat, b: &Nat) -> Nat {
    if let (N::Small(x), N::Small(y)) = (&a.0, &b.0) {
        return Nat(N::Small(x ^ y));
    }
    Nat::of_big(a.to_big() ^ b.to_big())
}

#[cfg(feature = "bigint")]
impl Nat {
    /// `Nat.pow`: `0 ^ 0 = 1`.
    pub fn pow(&self, e: &Nat) -> Nat {
        if let N::Small(x) = &self.0
            && *x <= 1
        {
            return if *e == 0 { Nat::from(1) } else { self.clone() };
        }
        let e = u32::try_from(e.to_u64().expect("leanto: exponent out of range"))
            .expect("leanto: exponent out of range");
        if let N::Small(x) = &self.0
            && let Some(z) = x.checked_pow(e)
        {
            return Nat(N::Small(z));
        }
        Nat::of_big(self.to_big().pow(e))
    }
}

#[cfg(feature = "bigint")]
/// `impl Op<R> for L` for owned and borrowed operands, through `f(&L, &R)`.
macro_rules! binop {
    ($ty:ty, $tr:ident, $m:ident, $f:ident, $lit:ty) => {
        impl $tr<$ty> for $ty {
            type Output = $ty;
            fn $m(self, b: $ty) -> $ty {
                $f(&self, &b)
            }
        }
        impl $tr<&$ty> for $ty {
            type Output = $ty;
            fn $m(self, b: &$ty) -> $ty {
                $f(&self, b)
            }
        }
        impl $tr<$ty> for &$ty {
            type Output = $ty;
            fn $m(self, b: $ty) -> $ty {
                $f(self, &b)
            }
        }
        impl $tr<&$ty> for &$ty {
            type Output = $ty;
            fn $m(self, b: &$ty) -> $ty {
                $f(self, b)
            }
        }
        impl $tr<$lit> for $ty {
            type Output = $ty;
            fn $m(self, b: $lit) -> $ty {
                $f(&self, &<$ty>::from(b))
            }
        }
        impl $tr<$lit> for &$ty {
            type Output = $ty;
            fn $m(self, b: $lit) -> $ty {
                $f(self, &<$ty>::from(b))
            }
        }
        impl $tr<$ty> for $lit {
            type Output = $ty;
            fn $m(self, b: $ty) -> $ty {
                $f(&<$ty>::from(self), &b)
            }
        }
        impl $tr<&$ty> for $lit {
            type Output = $ty;
            fn $m(self, b: &$ty) -> $ty {
                $f(&<$ty>::from(self), b)
            }
        }
    };
}

#[cfg(feature = "bigint")]
binop!(Nat, Add, add, nat_add, u64);
#[cfg(feature = "bigint")]
binop!(Nat, Sub, sub, nat_sub, u64);
#[cfg(feature = "bigint")]
binop!(Nat, Mul, mul, nat_mul, u64);
#[cfg(feature = "bigint")]
binop!(Nat, Div, div, nat_div, u64);
#[cfg(feature = "bigint")]
binop!(Nat, Rem, rem, nat_rem, u64);
#[cfg(feature = "bigint")]
binop!(Nat, Shl, shl, nat_shl, u64);
#[cfg(feature = "bigint")]
binop!(Nat, Shr, shr, nat_shr, u64);
#[cfg(feature = "bigint")]
binop!(Nat, BitAnd, bitand, nat_and, u64);
#[cfg(feature = "bigint")]
binop!(Nat, BitOr, bitor, nat_or, u64);
#[cfg(feature = "bigint")]
binop!(Nat, BitXor, bitxor, nat_xor, u64);

// ---------------------------------------------------------------------------
// Int

#[cfg(feature = "bigint")]
/// Lean's `Int`: an integer of any size.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Int(I);

#[cfg(feature = "bigint")]
/// Invariant: `Big` only holds values outside the `i64` range.
#[derive(Clone, PartialEq, Eq, Hash)]
enum I {
    Small(i64),
    Big(Arc<BigInt>),
}

#[cfg(feature = "bigint")]
impl Int {
    pub const ZERO: Int = Int(I::Small(0));

    fn of_big(b: BigInt) -> Int {
        match b.to_i64() {
            Some(n) => Int(I::Small(n)),
            None => Int(I::Big(Arc::new(b))),
        }
    }

    fn to_big(&self) -> BigInt {
        match &self.0 {
            I::Small(n) => BigInt::from(*n),
            I::Big(b) => (**b).clone(),
        }
    }

    /// A literal too large for `i64`.
    pub fn lit(digits: &str) -> Int {
        digits.parse().expect("a decimal literal")
    }

    pub fn to_i64(&self) -> Option<i64> {
        match &self.0 {
            I::Small(n) => Some(*n),
            I::Big(_) => None,
        }
    }

    /// `Int.toNat`: negative values become 0.
    pub fn to_nat(&self) -> Nat {
        match &self.0 {
            I::Small(n) => Nat::from(u64::try_from(*n).unwrap_or(0)),
            I::Big(b) => b.to_biguint().map(Nat::of_big).unwrap_or(Nat::ZERO),
        }
    }

    /// `Int.natAbs`.
    pub fn nat_abs(&self) -> Nat {
        match &self.0 {
            I::Small(n) => Nat::from(n.unsigned_abs()),
            I::Big(b) => Nat::of_big(b.magnitude().clone()),
        }
    }
}

#[cfg(feature = "bigint")]
impl Default for Int {
    fn default() -> Int {
        Int::ZERO
    }
}

#[cfg(feature = "bigint")]
impl From<i64> for Int {
    fn from(n: i64) -> Int {
        Int(I::Small(n))
    }
}

#[cfg(feature = "bigint")]
impl From<Nat> for Int {
    fn from(n: Nat) -> Int {
        match n.0 {
            N::Small(x) => match i64::try_from(x) {
                Ok(y) => Int(I::Small(y)),
                Err(_) => Int(I::Big(Arc::new(BigInt::from(x)))),
            },
            N::Big(b) => Int(I::Big(Arc::new(BigInt::from((*b).clone())))),
        }
    }
}

#[cfg(feature = "bigint")]
impl From<BigInt> for Int {
    fn from(b: BigInt) -> Int {
        Int::of_big(b)
    }
}

#[cfg(feature = "bigint")]
impl FromStr for Int {
    type Err = num_bigint::ParseBigIntError;
    fn from_str(s: &str) -> Result<Int, Self::Err> {
        match s.parse::<i64>() {
            Ok(n) => Ok(Int(I::Small(n))),
            Err(_) => s.parse::<BigInt>().map(Int::of_big),
        }
    }
}

#[cfg(feature = "bigint")]
impl fmt::Display for Int {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            I::Small(n) => fmt::Display::fmt(n, f),
            I::Big(b) => fmt::Display::fmt(b, f),
        }
    }
}

#[cfg(feature = "bigint")]
impl fmt::Debug for Int {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[cfg(feature = "bigint")]
impl Ord for Int {
    fn cmp(&self, other: &Int) -> Ordering {
        match (&self.0, &other.0) {
            (I::Small(a), I::Small(b)) => a.cmp(b),
            _ => self.to_big().cmp(&other.to_big()),
        }
    }
}

#[cfg(feature = "bigint")]
impl PartialOrd for Int {
    fn partial_cmp(&self, other: &Int) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(feature = "bigint")]
impl PartialEq<i64> for Int {
    fn eq(&self, other: &i64) -> bool {
        self.0 == I::Small(*other)
    }
}

#[cfg(feature = "bigint")]
impl PartialEq<Int> for i64 {
    fn eq(&self, other: &Int) -> bool {
        other == self
    }
}

#[cfg(feature = "bigint")]
impl PartialOrd<i64> for Int {
    fn partial_cmp(&self, other: &i64) -> Option<Ordering> {
        Some(self.cmp(&Int::from(*other)))
    }
}

#[cfg(feature = "bigint")]
impl PartialOrd<Int> for i64 {
    fn partial_cmp(&self, other: &Int) -> Option<Ordering> {
        Some(Int::from(*self).cmp(other))
    }
}

#[cfg(feature = "bigint")]
fn int_add(a: &Int, b: &Int) -> Int {
    if let (I::Small(x), I::Small(y)) = (&a.0, &b.0)
        && let Some(z) = x.checked_add(*y)
    {
        return Int(I::Small(z));
    }
    Int::of_big(a.to_big() + b.to_big())
}

#[cfg(feature = "bigint")]
fn int_sub(a: &Int, b: &Int) -> Int {
    if let (I::Small(x), I::Small(y)) = (&a.0, &b.0)
        && let Some(z) = x.checked_sub(*y)
    {
        return Int(I::Small(z));
    }
    Int::of_big(a.to_big() - b.to_big())
}

#[cfg(feature = "bigint")]
fn int_mul(a: &Int, b: &Int) -> Int {
    if let (I::Small(x), I::Small(y)) = (&a.0, &b.0)
        && let Some(z) = x.checked_mul(*y)
    {
        return Int(I::Small(z));
    }
    Int::of_big(a.to_big() * b.to_big())
}

#[cfg(feature = "bigint")]
/// Euclidean division (`Int.ediv`): the remainder is never negative.
/// Division by zero is zero.
fn int_div(a: &Int, b: &Int) -> Int {
    if *b == 0 {
        return Int::ZERO;
    }
    if let (I::Small(x), I::Small(y)) = (&a.0, &b.0)
        && let Some(q) = x.checked_div_euclid(*y)
    {
        return Int(I::Small(q));
    }
    let (a, b) = (a.to_big(), b.to_big());
    let (q, r) = a.div_rem(&b);
    Int::of_big(if r.is_negative() {
        if b.is_positive() { q - 1 } else { q + 1 }
    } else {
        q
    })
}

#[cfg(feature = "bigint")]
/// Euclidean remainder (`Int.emod`): in `[0, |b|)`. Modulo zero is the
/// dividend.
fn int_rem(a: &Int, b: &Int) -> Int {
    if *b == 0 {
        return a.clone();
    }
    if let (I::Small(x), I::Small(y)) = (&a.0, &b.0)
        && let Some(r) = x.checked_rem_euclid(*y)
    {
        return Int(I::Small(r));
    }
    let (a, b) = (a.to_big(), b.to_big());
    let r = &a % &b;
    Int::of_big(if r.is_negative() { r + b.abs() } else { r })
}

#[cfg(feature = "bigint")]
fn int_neg(a: &Int) -> Int {
    if let I::Small(x) = &a.0
        && let Some(z) = x.checked_neg()
    {
        return Int(I::Small(z));
    }
    Int::of_big(-a.to_big())
}

#[cfg(feature = "bigint")]
binop!(Int, Add, add, int_add, i64);
#[cfg(feature = "bigint")]
binop!(Int, Sub, sub, int_sub, i64);
#[cfg(feature = "bigint")]
binop!(Int, Mul, mul, int_mul, i64);
#[cfg(feature = "bigint")]
binop!(Int, Div, div, int_div, i64);
#[cfg(feature = "bigint")]
binop!(Int, Rem, rem, int_rem, i64);

#[cfg(feature = "bigint")]
impl Neg for Int {
    type Output = Int;
    fn neg(self) -> Int {
        int_neg(&self)
    }
}

#[cfg(feature = "bigint")]
impl Neg for &Int {
    type Output = Int;
    fn neg(self) -> Int {
        int_neg(self)
    }
}

// ---------------------------------------------------------------------------
// String

#[cfg(feature = "bigint")]
/// `String.length` counts Unicode code points.
pub fn str_length(s: &str) -> Nat {
    Nat::from_usize(s.chars().count())
}

#[cfg(feature = "bigint")]
/// `Char.ofNat`: `'\0'` unless `n` is a Unicode scalar value (not a
/// surrogate, at most U+10FFFF). A `Char` is a `char`.
pub fn char_of_nat(n: &Nat) -> char {
    n.to_u64()
        .and_then(|v| u32::try_from(v).ok())
        .and_then(char::from_u32)
        .unwrap_or('\0')
}

/// `panic!`, `get!`, `xs[i]!` out of range: like Lean, print the message and
/// go on with the type's `default`.
pub fn panic<T>(msg: &str, d: T) -> T {
    eprintln!("{msg}");
    d
}

/// A `!` accessor (`xs[i]!`, `Array.set!`, …): when `ok` is false (out of
/// range), print Lean's panic message; the value is the accessor's own.
pub fn panic_unless<T>(ok: bool, msg: &str, v: T) -> T {
    if !ok {
        eprintln!("{msg}");
    }
    v
}

/// `String.toList`: the code points.
pub fn str_chars(s: &str) -> List<char> {
    s.chars().collect()
}

/// `String.toUTF8`: the string's UTF-8 bytes.
pub fn str_utf8(s: &str) -> List<u8> {
    s.bytes().collect()
}

/// `String.push`.
pub fn str_push(mut s: String, c: char) -> String {
    s.push(c);
    s
}

/// `String.contains` with a string pattern (the empty one occurs everywhere).
pub fn str_contains(s: &str, p: &str) -> bool {
    s.contains(p)
}

/// `String.replace` with a string pattern: the leftmost non-overlapping
/// occurrences, left to right; an empty pattern matches before every code
/// point and at the end, as `str::replace` does.
pub fn str_replace(s: &str, p: &str, r: &str) -> String {
    s.replace(p, r)
}

/// `String.intercalate`: the strings joined with `sep` between them.
pub fn str_intercalate(sep: &str, xs: &List<String>) -> String {
    let mut out = String::new();
    for (i, x) in xs.iter().enumerate() {
        if i > 0 {
            out.push_str(sep);
        }
        out.push_str(x);
    }
    out
}

// String positions (`String.Pos`): UTF-8 byte offsets, as in Lean, and a
// Rust string's own bytes. Lean's meaning on any offset: mid-character and
// past the end too (docs/design.md §3.4).

#[cfg(feature = "bigint")]
/// `p` as an index if it is below `n`.
fn below(p: &Nat, n: usize) -> Option<usize> {
    p.to_usize().filter(|&i| i < n)
}

#[cfg(feature = "bigint")]
/// `String.utf8ByteSize`.
pub fn str_utf8_size(s: &str) -> Nat {
    Nat::from_usize(s.len())
}

#[cfg(feature = "bigint")]
/// `String.Pos.Raw.isValid`: the end, or the start of a character.
pub fn str_is_valid(s: &str, p: &Nat) -> bool {
    match below(p, s.len()) {
        Some(i) => s.is_char_boundary(i),
        None => p.to_usize() == Some(s.len()),
    }
}

#[cfg(feature = "bigint")]
/// `String.Pos.Raw.get`: the character starting at byte `p`, else `'A'`.
pub fn str_get(s: &str, p: &Nat) -> char {
    match below(p, s.len()) {
        Some(i) if s.is_char_boundary(i) => s[i..].chars().next().unwrap_or('A'),
        _ => 'A',
    }
}

#[cfg(feature = "bigint")]
/// `String.Pos.Raw.prev`: the start of the character before `p` (of the one
/// `p` is inside), `p - 1` past the end, `0` at `0`.
pub fn str_prev(s: &str, p: &Nat) -> Nat {
    match p.to_usize() {
        Some(0) => Nat::from_usize(0),
        Some(i) if i <= s.len() => {
            let mut j = i - 1;
            while j > 0 && !s.is_char_boundary(j) {
                j -= 1;
            }
            Nat::from_usize(j)
        }
        _ => p.clone() - Nat::from_usize(1),
    }
}

#[cfg(feature = "bigint")]
/// `String.Pos.Raw.extract`: the bytes from `b` to `e`; nothing unless `b`
/// starts a character before `e`, and up to the end if `e` is not a position.
pub fn str_extract(s: &str, b: &Nat, e: &Nat) -> String {
    match below(b, s.len()) {
        Some(i) if b < e && s.is_char_boundary(i) => {
            let end = below(e, s.len()).filter(|&j| s.is_char_boundary(j)).unwrap_or(s.len());
            s[i..end].to_string()
        }
        _ => String::new(),
    }
}

#[cfg(feature = "bigint")]
/// `find?` and `Pos.find` with a `Char` or a predicate: the first position at
/// or after `q` (a valid one) whose character satisfies `p`.
pub fn str_find(s: &str, p: &dyn Fn(char) -> bool, q: &Nat) -> Option<Nat> {
    let i = q.to_usize().filter(|&i| i <= s.len())?;
    s[i..].char_indices().find(|&(_, c)| p(c)).map(|(j, _)| Nat::from_usize(i + j))
}

#[cfg(feature = "bigint")]
/// `revFind?` and `Pos.revFind?`: the last position before `q` (a valid one)
/// whose character satisfies `p`.
pub fn str_rev_find(s: &str, p: &dyn Fn(char) -> bool, q: &Nat) -> Option<Nat> {
    let i = q.to_usize().unwrap_or(s.len()).min(s.len());
    s[..i].char_indices().rev().find(|&(_, c)| p(c)).map(|(j, _)| Nat::from_usize(j))
}

#[cfg(feature = "bigint")]
/// `find?` and `Pos.find` with a string: where `pat` first occurs at or after
/// `q` (a valid position; the empty string occurs at `q`).
pub fn str_find_str(s: &str, pat: &str, q: &Nat) -> Option<Nat> {
    let i = q.to_usize().filter(|&i| i <= s.len())?;
    s[i..].find(pat).map(|j| Nat::from_usize(i + j))
}

/// `String.splitOn`: an empty separator gives `[s]`; otherwise the parts
/// between the leftmost non-overlapping occurrences.
pub fn str_split_on(s: &str, sep: &str) -> List<String> {
    if sep.is_empty() {
        return List::from(vec![s.to_string()]);
    }
    s.split(sep).map(String::from).collect()
}

// ---------------------------------------------------------------------------
// List

/// Lean's `List` and `Array`: an immutable sequence. Reading goes through
/// `Deref` to a `VecDeque` (`len`, `iter`, `contains`, `xs[i]`); every update
/// returns a new list, done in place when this one is not shared.
///
/// A `VecDeque` rather than a `Vec`: Lean's tail-recursive library code
/// builds lists with `x :: acc`, which is O(1) at the front of a deque.
pub struct List<T>(Arc<VecDeque<T>>);

impl<T> List<T> {
    pub fn new() -> List<T> {
        List(Arc::new(VecDeque::new()))
    }

    #[cfg(feature = "bigint")]
    /// `List.length` / `Array.size`.
    pub fn length(&self) -> Nat {
        Nat::from_usize(self.0.len())
    }
}

impl<T> Default for List<T> {
    fn default() -> List<T> {
        List::new()
    }
}

impl<T> Clone for List<T> {
    fn clone(&self) -> List<T> {
        List(Arc::clone(&self.0))
    }
}

impl<T> Deref for List<T> {
    type Target = VecDeque<T>;
    fn deref(&self) -> &VecDeque<T> {
        &self.0
    }
}

impl<T: PartialEq> PartialEq for List<T> {
    fn eq(&self, other: &List<T>) -> bool {
        self.0 == other.0
    }
}

impl<T: Eq> Eq for List<T> {}

/// Lexicographic, for `Map` keys (Lean's order is not involved).
impl<T: PartialOrd> PartialOrd for List<T> {
    fn partial_cmp(&self, other: &List<T>) -> Option<std::cmp::Ordering> {
        self.0.partial_cmp(&other.0)
    }
}

impl<T: Ord> Ord for List<T> {
    fn cmp(&self, other: &List<T>) -> std::cmp::Ordering {
        self.0.cmp(&other.0)
    }
}

impl<T: std::hash::Hash> std::hash::Hash for List<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.hash(state)
    }
}

impl<T: fmt::Debug> fmt::Debug for List<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.0.iter()).finish()
    }
}

impl<T> From<Vec<T>> for List<T> {
    fn from(v: Vec<T>) -> List<T> {
        List(Arc::new(VecDeque::from(v)))
    }
}

impl<T, const K: usize> From<[T; K]> for List<T> {
    fn from(v: [T; K]) -> List<T> {
        List(Arc::new(VecDeque::from(v)))
    }
}

impl<T> FromIterator<T> for List<T> {
    fn from_iter<It: IntoIterator<Item = T>>(it: It) -> List<T> {
        List(Arc::new(it.into_iter().collect()))
    }
}

impl<'a, T> IntoIterator for &'a List<T> {
    type Item = &'a T;
    type IntoIter = std::collections::vec_deque::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// Owned iteration: moves the elements out when the list is not shared,
/// clones them otherwise.
pub enum IntoIter<T> {
    Owned(std::collections::vec_deque::IntoIter<T>),
    Shared(Arc<VecDeque<T>>, usize),
}

impl<T: Clone> Iterator for IntoIter<T> {
    type Item = T;
    fn next(&mut self) -> Option<T> {
        match self {
            IntoIter::Owned(it) => it.next(),
            IntoIter::Shared(xs, i) => {
                let x = xs.get(*i).cloned();
                *i += 1;
                x
            }
        }
    }
}

impl<T: Clone> IntoIterator for List<T> {
    type Item = T;
    type IntoIter = IntoIter<T>;
    fn into_iter(self) -> IntoIter<T> {
        match Arc::try_unwrap(self.0) {
            Ok(v) => IntoIter::Owned(v.into_iter()),
            Err(xs) => IntoIter::Shared(xs, 0),
        }
    }
}

#[cfg(feature = "bigint")]
/// A `start`/`stop` range of an `Array` function: `stop` is clamped to the
/// size, and an empty range is empty.
fn range_of(len: usize, start: &Nat, stop: &Nat) -> std::ops::Range<usize> {
    let stop = stop.to_usize().unwrap_or(usize::MAX).min(len);
    let start = start.to_usize().unwrap_or(usize::MAX).min(stop);
    start..stop
}

impl<T: Clone> List<T> {
    fn make_mut(&mut self) -> &mut VecDeque<T> {
        Arc::make_mut(&mut self.0)
    }

    fn into_deque(self) -> VecDeque<T> {
        Arc::unwrap_or_clone(self.0)
    }

    /// `head :: tail`.
    pub fn cons(head: T, mut tail: List<T>) -> List<T> {
        tail.make_mut().push_front(head);
        tail
    }

    /// `Array.push`.
    pub fn push(mut self, x: T) -> List<T> {
        self.make_mut().push_back(x);
        self
    }

    /// Drop the last element (the stacks of a recursive function turned into
    /// a loop by leanto's Unrecurse pass; unshared, so in place).
    pub fn pop(mut self) -> List<T> {
        self.make_mut().pop_back();
        self
    }

    /// `xs ++ ys`.
    pub fn append(mut self, ys: List<T>) -> List<T> {
        if self.is_empty() {
            return ys;
        }
        self.make_mut().extend(ys);
        self
    }

    pub fn reverse(mut self) -> List<T> {
        let v = self.make_mut();
        v.make_contiguous().reverse();
        self
    }

    pub fn map<U>(self, f: impl FnMut(T) -> U) -> List<U> {
        self.into_iter().map(f).collect()
    }

    pub fn filter(self, mut p: impl FnMut(T) -> bool) -> List<T> {
        self.into_iter().filter(|x| p(x.clone())).collect()
    }

    pub fn filter_map<U>(self, f: impl FnMut(T) -> Option<U>) -> List<U> {
        self.into_iter().filter_map(f).collect()
    }

    /// `List.foldl f init xs`.
    pub fn fold<B>(self, init: B, f: impl FnMut(B, T) -> B) -> B {
        self.into_iter().fold(init, f)
    }

    pub fn any(&self, mut p: impl FnMut(T) -> bool) -> bool {
        self.iter().any(|x| p(x.clone()))
    }

    pub fn all(&self, mut p: impl FnMut(T) -> bool) -> bool {
        self.iter().all(|x| p(x.clone()))
    }

    /// `List.find?`.
    pub fn find(&self, mut p: impl FnMut(T) -> bool) -> Option<T> {
        self.iter().find(|x| p((*x).clone())).cloned()
    }

    /// (elements satisfying `p`, the rest), in order.
    pub fn partition(self, mut p: impl FnMut(T) -> bool) -> (List<T>, List<T>) {
        let (yes, no): (Vec<T>, Vec<T>) = self.into_iter().partition(|x| p(x.clone()));
        (List::from(yes), List::from(no))
    }

    /// `List.zip`: up to the shorter length.
    pub fn zip<U: Clone>(self, ys: List<U>) -> List<(T, U)> {
        self.into_iter().zip(ys).collect()
    }

    /// `List.foldr f init xs`: from the right, without recursion.
    pub fn foldr<B>(self, init: B, mut f: impl FnMut(T, B) -> B) -> B {
        let xs: Vec<T> = self.into_iter().collect();
        xs.into_iter().rev().fold(init, |acc, x| f(x, acc))
    }

    #[cfg(feature = "bigint")]
    /// `List.mapIdx`/`Array.mapIdx`: `f` gets each element's index.
    pub fn map_idx<U>(self, mut f: impl FnMut(Nat, T) -> U) -> List<U> {
        self.into_iter().enumerate().map(|(i, x)| f(Nat::from_usize(i), x)).collect()
    }

    #[cfg(feature = "bigint")]
    /// `List.zipIdx xs n`: each element with its index plus `n`.
    pub fn zip_idx(self, n: &Nat) -> List<(T, Nat)> {
        self.into_iter().enumerate().map(|(i, x)| (x, n.clone() + Nat::from_usize(i))).collect()
    }

    /// `List.zipWith f xs ys`: up to the shorter length.
    pub fn zip_with<U: Clone, V>(self, ys: List<U>, mut f: impl FnMut(T, U) -> V) -> List<V> {
        self.into_iter().zip(ys).map(|(x, y)| f(x, y)).collect()
    }

    /// `List.head?`.
    pub fn head(&self) -> Option<T> {
        self.front().cloned()
    }

    /// `List.getLast?` / `Array.back?`.
    pub fn last(&self) -> Option<T> {
        self.back().cloned()
    }

    /// `List.headD`.
    pub fn head_d(&self, d: T) -> T {
        self.head().unwrap_or(d)
    }

    #[cfg(feature = "bigint")]
    /// `xs[i]` with a proof that `i` is in range.
    pub fn at(&self, i: &Nat) -> T {
        self.get_nat(i).expect("leanto: index in range")
    }

    #[cfg(feature = "bigint")]
    /// `xs[i]?`.
    pub fn get_nat(&self, i: &Nat) -> Option<T> {
        i.to_usize().and_then(|i| self.get(i)).cloned()
    }

    #[cfg(feature = "bigint")]
    /// `xs.getD i d`, and `xs[i]!` (out of range, Lean panics: it prints a
    /// message, then continues with `default`; this returns `default`).
    pub fn get_d(&self, i: &Nat, d: T) -> T {
        self.get_nat(i).unwrap_or(d)
    }

    #[cfg(feature = "bigint")]
    /// `List.take`.
    pub fn take(self, n: &Nat) -> List<T> {
        let n = n.to_usize().unwrap_or(usize::MAX);
        if n >= self.len() {
            return self;
        }
        let mut v = self.into_deque();
        v.truncate(n);
        List(Arc::new(v))
    }

    #[cfg(feature = "bigint")]
    /// `List.drop`.
    pub fn drop(self, n: &Nat) -> List<T> {
        self.skip(n.to_usize().unwrap_or(usize::MAX))
    }

    /// The list from index `i` on (a list cursor's remaining elements).
    pub fn skip(self, i: usize) -> List<T> {
        if i == 0 {
            return self;
        }
        if i >= self.len() {
            return List::new();
        }
        let mut v = self.into_deque();
        v.drain(..i);
        List(Arc::new(v))
    }

    #[cfg(feature = "bigint")]
    /// `Array.extract xs start stop`.
    pub fn extract(self, start: &Nat, stop: &Nat) -> List<T> {
        let r = range_of(self.len(), start, stop);
        if r.start == 0 && r.end == self.len() {
            return self;
        }
        self.iter().skip(r.start).take(r.len()).cloned().collect()
    }

    #[cfg(feature = "bigint")]
    /// `List.eraseIdx`: out of range leaves the list unchanged.
    pub fn erase_idx(mut self, i: &Nat) -> List<T> {
        if let Some(i) = i.to_usize().filter(|i| *i < self.len()) {
            self.make_mut().remove(i);
        }
        self
    }

    #[cfg(feature = "bigint")]
    /// `Array.eraseIdx!`: out of range, Lean panics and returns `default`,
    /// the empty array; this returns the empty array.
    pub fn erase_idx_bang(self, i: &Nat) -> List<T> {
        match i.to_usize().filter(|i| *i < self.len()) {
            Some(_) => self.erase_idx(i),
            None => List::new(),
        }
    }

    #[cfg(feature = "bigint")]
    /// `Array.set!`: out of range leaves the array unchanged.
    pub fn set(mut self, i: &Nat, v: T) -> List<T> {
        if let Some(i) = i.to_usize().filter(|i| *i < self.len()) {
            self.make_mut()[i] = v;
        }
        self
    }

    #[cfg(feature = "bigint")]
    /// `Array.modify`: out of range leaves the array unchanged.
    pub fn modify(mut self, i: &Nat, f: impl FnOnce(T) -> T) -> List<T> {
        if let Some(i) = i.to_usize().filter(|i| *i < self.len()) {
            let x = self[i].clone();
            self.make_mut()[i] = f(x);
        }
        self
    }

    #[cfg(feature = "bigint")]
    /// `Array.foldl f init xs start stop`.
    pub fn fold_range<B>(self, init: B, f: impl FnMut(B, T) -> B, start: &Nat, stop: &Nat) -> B {
        let r = range_of(self.len(), start, stop);
        self.into_iter().skip(r.start).take(r.len()).fold(init, f)
    }

    #[cfg(feature = "bigint")]
    /// `Array.any xs p start stop`.
    pub fn any_range(&self, mut p: impl FnMut(T) -> bool, start: &Nat, stop: &Nat) -> bool {
        let r = range_of(self.len(), start, stop);
        self.range(r).any(|x| p(x.clone()))
    }

    #[cfg(feature = "bigint")]
    /// `Array.all xs p start stop`.
    pub fn all_range(&self, mut p: impl FnMut(T) -> bool, start: &Nat, stop: &Nat) -> bool {
        let r = range_of(self.len(), start, stop);
        self.range(r).all(|x| p(x.clone()))
    }

    #[cfg(feature = "bigint")]
    /// `Array.filter p xs start stop`.
    pub fn filter_range(self, mut p: impl FnMut(T) -> bool, start: &Nat, stop: &Nat) -> List<T> {
        let r = range_of(self.len(), start, stop);
        self.range(r).filter(|x| p((*x).clone())).cloned().collect()
    }

    #[cfg(feature = "bigint")]
    /// `List.replicate n a`.
    pub fn replicate(n: &Nat, a: T) -> List<T> {
        let n = n.to_usize().expect("leanto: length out of range");
        List(Arc::new(std::iter::repeat_n(a, n).collect()))
    }

    /// `List.mergeSort`, the same algorithm as Lean's (so the result is the
    /// same even when `le` is not a total preorder): split after
    /// `(n + 1) / 2`, merge taking from the left when `le x y`. Stable.
    pub fn merge_sort(self, mut le: impl FnMut(T, T) -> bool) -> List<T> {
        fn sort<T: Clone>(xs: Vec<T>, le: &mut impl FnMut(T, T) -> bool) -> Vec<T> {
            if xs.len() < 2 {
                return xs;
            }
            let mut l = xs;
            let r = l.split_off(l.len().div_ceil(2));
            let (l, r) = (sort(l, le), sort(r, le));
            let mut out = Vec::with_capacity(l.len() + r.len());
            let (mut i, mut j) = (0, 0);
            while i < l.len() && j < r.len() {
                if le(l[i].clone(), r[j].clone()) {
                    out.push(l[i].clone());
                    i += 1;
                } else {
                    out.push(r[j].clone());
                    j += 1;
                }
            }
            out.extend_from_slice(&l[i..]);
            out.extend_from_slice(&r[j..]);
            out
        }
        List::from(sort(Vec::from(self.into_deque()), &mut le))
    }
}

#[cfg(feature = "bigint")]
impl List<Nat> {
    /// `List.range n` = `[0, …, n-1]`.
    pub fn range(n: &Nat) -> List<Nat> {
        let n = n.to_u64().expect("leanto: length out of range");
        (0..n).map(Nat::from).collect()
    }

    pub fn sum(&self) -> Nat {
        self.iter().fold(Nat::ZERO, |a, b| a + b)
    }
}

#[cfg(feature = "bigint")]
impl List<Int> {
    pub fn sum(&self) -> Int {
        self.iter().fold(Int::ZERO, |a, b| a + b)
    }
}

// ---------------------------------------------------------------------------
// Map

/// `Std.HashMap` with keys of a builtin type. Lean's iteration order is
/// unspecified and leanto exports no map iteration, so this is an ordered
/// map, which gives `Map` value equality and `Hash`. Every update returns a
/// new map, done in place when this one is not shared.
pub struct Map<K, V>(Arc<BTreeMap<K, V>>);

impl<K, V> Map<K, V> {
    pub fn new() -> Map<K, V> {
        Map(Arc::new(BTreeMap::new()))
    }

    #[cfg(feature = "bigint")]
    pub fn size(&self) -> Nat {
        Nat::from_usize(self.0.len())
    }
}

impl<K, V> Default for Map<K, V> {
    fn default() -> Map<K, V> {
        Map::new()
    }
}

impl<K, V> Clone for Map<K, V> {
    fn clone(&self) -> Map<K, V> {
        Map(Arc::clone(&self.0))
    }
}

impl<K, V> Deref for Map<K, V> {
    type Target = BTreeMap<K, V>;
    fn deref(&self) -> &BTreeMap<K, V> {
        &self.0
    }
}

impl<K: PartialEq, V: PartialEq> PartialEq for Map<K, V> {
    fn eq(&self, other: &Map<K, V>) -> bool {
        self.0 == other.0
    }
}

impl<K: Eq, V: Eq> Eq for Map<K, V> {}

impl<K: PartialOrd, V: PartialOrd> PartialOrd for Map<K, V> {
    fn partial_cmp(&self, other: &Map<K, V>) -> Option<std::cmp::Ordering> {
        self.0.partial_cmp(&other.0)
    }
}

impl<K: Ord, V: Ord> Ord for Map<K, V> {
    fn cmp(&self, other: &Map<K, V>) -> std::cmp::Ordering {
        self.0.cmp(&other.0)
    }
}

impl<K: std::hash::Hash, V: std::hash::Hash> std::hash::Hash for Map<K, V> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.hash(state)
    }
}

impl<K: fmt::Debug, V: fmt::Debug> fmt::Debug for Map<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.0.iter()).finish()
    }
}

impl<K: Ord, V> FromIterator<(K, V)> for Map<K, V> {
    fn from_iter<It: IntoIterator<Item = (K, V)>>(it: It) -> Map<K, V> {
        Map(Arc::new(it.into_iter().collect()))
    }
}

impl<K: Ord + Clone, V: Clone> Map<K, V> {
    pub fn insert(mut self, k: K, v: V) -> Map<K, V> {
        Arc::make_mut(&mut self.0).insert(k, v);
        self
    }

    pub fn insert_if_new(self, k: K, v: V) -> Map<K, V> {
        if self.contains_key(&k) {
            self
        } else {
            self.insert(k, v)
        }
    }

    pub fn erase(mut self, k: &K) -> Map<K, V> {
        if self.contains_key(k) {
            Arc::make_mut(&mut self.0).remove(k);
        }
        self
    }

    /// `m[k]?`.
    pub fn get_opt(&self, k: &K) -> Option<V> {
        self.0.get(k).cloned()
    }

    /// `m.getD k d`.
    pub fn get_d(&self, k: &K, d: V) -> V {
        self.get_opt(k).unwrap_or(d)
    }

    /// `m[k]` with a proof that `k` is present.
    pub fn at(&self, k: &K) -> V {
        self.get_opt(k).expect("leanto: key present")
    }

    /// `m.alter k f`.
    pub fn alter(self, k: K, f: impl FnOnce(Option<V>) -> Option<V>) -> Map<K, V> {
        match f(self.get_opt(&k)) {
            Some(v) => self.insert(k, v),
            None => self.erase(&k),
        }
    }

    /// `m.modify k f`.
    pub fn modify(self, k: K, f: impl FnOnce(V) -> V) -> Map<K, V> {
        match self.get_opt(&k) {
            Some(v) => self.insert(k, f(v)),
            None => self,
        }
    }

    /// `m₁ ∪ m₂`: on a key in both, the value from `o`.
    pub fn union(mut self, o: &Map<K, V>) -> Map<K, V> {
        if !o.is_empty() {
            let m = Arc::make_mut(&mut self.0);
            for (k, v) in o.iter() {
                m.insert(k.clone(), v.clone());
            }
        }
        self
    }

    /// `m₁ ∩ m₂`: the entries of `self` whose key is in `o`.
    pub fn inter(self, o: &Map<K, V>) -> Map<K, V> {
        self.filter(|k, _| o.contains_key(&k))
    }

    /// `m₁ \ m₂`: the entries of `self` whose key is not in `o`.
    pub fn diff(self, o: &Map<K, V>) -> Map<K, V> {
        self.filter(|k, _| !o.contains_key(&k))
    }

    /// `m.filter f`.
    /// The predicate runs once per entry (a Lean closure may panic, which
    /// prints a message each time).
    pub fn filter(mut self, mut f: impl FnMut(K, V) -> bool) -> Map<K, V> {
        let drop: Vec<K> = self.iter().filter(|(k, v)| !f((*k).clone(), (*v).clone())).map(|(k, _)| k.clone()).collect();
        if drop.is_empty() {
            return self;
        }
        let m = Arc::make_mut(&mut self.0);
        for k in &drop {
            m.remove(k);
        }
        self
    }

    /// `m.all f`.
    pub fn all(&self, mut f: impl FnMut(K, V) -> bool) -> bool {
        self.iter().all(|(k, v)| f(k.clone(), v.clone()))
    }

    /// `m.any f`.
    pub fn any(&self, mut f: impl FnMut(K, V) -> bool) -> bool {
        self.iter().any(|(k, v)| f(k.clone(), v.clone()))
    }

    /// The keys (in key order): only used where Lean's order cannot matter.
    pub fn key_list(&self) -> List<K> {
        self.keys().cloned().collect()
    }

    /// The entries (see `key_list`).
    pub fn to_list(&self) -> List<(K, V)> {
        self.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    /// The values (see `key_list`).
    pub fn value_list(&self) -> List<V> {
        self.values().cloned().collect()
    }

    /// `m.insertMany kvs` (and `HashMap.ofList`): on a repeated key, the last value.
    pub fn insert_many(mut self, kvs: List<(K, V)>) -> Map<K, V> {
        if !kvs.is_empty() {
            let m = Arc::make_mut(&mut self.0);
            for (k, v) in kvs.into_iter() {
                m.insert(k, v);
            }
        }
        self
    }
}

/// `Std.HashSet α` is a `Map<α, ()>`.
impl<K: Ord + Clone> Map<K, ()> {
    /// `s.filter p`.
    pub fn set_filter(self, mut p: impl FnMut(K) -> bool) -> Map<K, ()> {
        self.filter(|k, _| p(k))
    }

    /// `s.all p`.
    pub fn set_all(&self, mut p: impl FnMut(K) -> bool) -> bool {
        self.keys().all(|k| p(k.clone()))
    }

    /// `s.any p`.
    pub fn set_any(&self, mut p: impl FnMut(K) -> bool) -> bool {
        self.keys().any(|k| p(k.clone()))
    }

    /// `s.insertMany xs` (and `HashSet.ofList`).
    pub fn set_insert_many(mut self, xs: List<K>) -> Map<K, ()> {
        if !xs.is_empty() {
            let m = Arc::make_mut(&mut self.0);
            for x in xs.into_iter() {
                m.insert(x, ());
            }
        }
        self
    }
}

// `Leanto.Nat53` and `Leanto.Int53` (Leanto/Bounded.lean): integers of
// magnitude at most 2^53 - 1, as u64/i64, saturating at the bound as in Lean.

/// The bound of `Nat53` and `Int53`: 2^53 - 1.
pub const MAX53: u64 = 9007199254740991;
const MAX53_I: i64 = MAX53 as i64;

fn sat53(x: i64) -> i64 {
    x.clamp(-MAX53_I, MAX53_I)
}

/// `Nat53.ofNat`: `n`, or the bound.
#[cfg(feature = "bigint")]
pub fn n53_of_nat(n: &Nat) -> u64 {
    n.to_u64().map_or(MAX53, |v| v.min(MAX53))
}

/// `Int53.ofInt`: `n`, clamped to ±the bound.
#[cfg(feature = "bigint")]
pub fn i53_of_int(n: &Int) -> i64 {
    match n.to_i64() {
        Some(v) => sat53(v),
        None if *n > 0i64 => MAX53_I,
        None => -MAX53_I,
    }
}

pub fn add_n53(a: u64, b: u64) -> u64 {
    (a + b).min(MAX53)
}

/// Truncated at zero, as on `Nat`.
pub fn sub_n53(a: u64, b: u64) -> u64 {
    a.saturating_sub(b)
}

pub fn mul_n53(a: u64, b: u64) -> u64 {
    a.checked_mul(b).map_or(MAX53, |p| p.min(MAX53))
}

/// By zero gives zero.
pub fn div_n53(a: u64, b: u64) -> u64 {
    a.checked_div(b).unwrap_or(0)
}

/// By zero gives `a`.
pub fn mod_n53(a: u64, b: u64) -> u64 {
    a.checked_rem(b).unwrap_or(a)
}

pub fn add_i53(a: i64, b: i64) -> i64 {
    sat53(a + b)
}

pub fn sub_i53(a: i64, b: i64) -> i64 {
    sat53(a - b)
}

pub fn mul_i53(a: i64, b: i64) -> i64 {
    match a.checked_mul(b) {
        Some(p) => sat53(p),
        None if (a < 0) == (b < 0) => MAX53_I,
        None => -MAX53_I,
    }
}

/// Euclidean, as `Int`'s `/`; by zero gives zero.
pub fn div_i53(a: i64, b: i64) -> i64 {
    if b == 0 { 0 } else { sat53(a.div_euclid(b)) }
}

/// Euclidean (never negative), as `Int`'s `%`; by zero gives `a`.
pub fn mod_i53(a: i64, b: i64) -> i64 {
    if b == 0 { a } else { a.rem_euclid(b) }
}

// ---------------------------------------------------------------------------
// JSON codecs (docs/design.md §3.5): the encoding of the TypeScript codecs and
// of Lean's `Leanto.EncodeJson`, character for character. Generated code has a
// `<type>_codec()` per type (taking its parameters' codecs if generic); hosts
// call `encode`/`decode` on it, or `to_json`/`from_json` on a value. No
// dependency: the parser below is enough for this encoding.

/// A parsed JSON value. Strings keep their UTF-16 units, so that a lone
/// surrogate (`"\ud800"`) can be reported as such rather than lost.
#[derive(Clone, Debug, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    /// The number as written.
    Number(String),
    Str(Vec<u16>),
    Array(Vec<JsonValue>),
    /// Members in order; a repeated key's last value wins, as in `JSON.parse`.
    Object(Vec<(String, JsonValue)>),
}

/// Malformed JSON given to a decoder: the JSON path of the first malformed
/// value (`$.items[2].qty`) and what was wrong with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeError {
    pub path: String,
    pub message: String,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

impl std::error::Error for DecodeError {}

fn decode_error<T>(path: &str, message: String) -> Result<T, DecodeError> {
    Err(DecodeError { path: path.to_string(), message })
}

/// Parse JSON text.
pub fn parse_json(text: &str) -> Result<JsonValue, DecodeError> {
    let mut p = JsonParser { s: text.as_bytes(), i: 0 };
    p.ws();
    let v = p.value()?;
    p.ws();
    if p.i != p.s.len() {
        return p.fail("trailing input");
    }
    Ok(v)
}

struct JsonParser<'a> {
    s: &'a [u8],
    i: usize,
}

impl JsonParser<'_> {
    fn fail<T>(&self, what: &str) -> Result<T, DecodeError> {
        decode_error("$", format!("not JSON: {what} at byte {}", self.i))
    }

    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn lit(&mut self, word: &str, v: JsonValue) -> Result<JsonValue, DecodeError> {
        if self.s[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            Ok(v)
        } else {
            self.fail("unexpected character")
        }
    }

    fn value(&mut self) -> Result<JsonValue, DecodeError> {
        match self.s.get(self.i) {
            None => self.fail("unexpected end"),
            Some(b'n') => self.lit("null", JsonValue::Null),
            Some(b't') => self.lit("true", JsonValue::Bool(true)),
            Some(b'f') => self.lit("false", JsonValue::Bool(false)),
            Some(b'"') => Ok(JsonValue::Str(self.string()?)),
            Some(b'[') => {
                self.i += 1;
                let mut xs = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(JsonValue::Array(xs));
                }
                loop {
                    self.ws();
                    xs.push(self.value()?);
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(JsonValue::Array(xs));
                        }
                        _ => return self.fail("expected , or ]"),
                    }
                }
            }
            Some(b'{') => {
                self.i += 1;
                let mut kvs = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(JsonValue::Object(kvs));
                }
                loop {
                    self.ws();
                    if self.s.get(self.i) != Some(&b'"') {
                        return self.fail("expected a key");
                    }
                    let k = String::from_utf16_lossy(&self.string()?);
                    self.ws();
                    if self.s.get(self.i) != Some(&b':') {
                        return self.fail("expected :");
                    }
                    self.i += 1;
                    self.ws();
                    kvs.push((k, self.value()?));
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(JsonValue::Object(kvs));
                        }
                        _ => return self.fail("expected , or }"),
                    }
                }
            }
            Some(_) => self.number(),
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.i;
        while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
            self.i += 1;
        }
        self.i - start
    }

    fn number(&mut self) -> Result<JsonValue, DecodeError> {
        let start = self.i;
        if self.s.get(self.i) == Some(&b'-') {
            self.i += 1;
        }
        match self.s.get(self.i) {
            Some(b'0') => self.i += 1,
            Some(b'1'..=b'9') => {
                self.digits();
            }
            _ => return self.fail("unexpected character"),
        }
        if self.s.get(self.i) == Some(&b'.') {
            self.i += 1;
            if self.digits() == 0 {
                return self.fail("expected a digit");
            }
        }
        if matches!(self.s.get(self.i), Some(b'e' | b'E')) {
            self.i += 1;
            if matches!(self.s.get(self.i), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if self.digits() == 0 {
                return self.fail("expected a digit");
            }
        }
        let raw = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("0");
        Ok(JsonValue::Number(raw.to_string()))
    }

    fn hex4(&mut self) -> Result<u16, DecodeError> {
        let h = self.s.get(self.i..self.i + 4).and_then(|b| std::str::from_utf8(b).ok());
        match h.and_then(|h| u16::from_str_radix(h, 16).ok()) {
            Some(u) => {
                self.i += 4;
                Ok(u)
            }
            None => self.fail("bad \\u escape"),
        }
    }

    fn string(&mut self) -> Result<Vec<u16>, DecodeError> {
        self.i += 1;
        let mut units = Vec::new();
        loop {
            match self.s.get(self.i) {
                None => return self.fail("unterminated string"),
                Some(b'"') => {
                    self.i += 1;
                    return Ok(units);
                }
                Some(b'\\') => {
                    self.i += 1;
                    let c = match self.s.get(self.i) {
                        Some(b'"') => b'"' as u16,
                        Some(b'\\') => b'\\' as u16,
                        Some(b'/') => b'/' as u16,
                        Some(b'b') => 8,
                        Some(b'f') => 12,
                        Some(b'n') => b'\n' as u16,
                        Some(b'r') => b'\r' as u16,
                        Some(b't') => b'\t' as u16,
                        Some(b'u') => {
                            self.i += 1;
                            units.push(self.hex4()?);
                            continue;
                        }
                        _ => return self.fail("bad escape"),
                    };
                    self.i += 1;
                    units.push(c);
                }
                Some(&b) if b < 0x20 => return self.fail("control character in a string"),
                Some(_) => {
                    // one UTF-8 character (the input is a `&str`), as UTF-16 units
                    let rest = std::str::from_utf8(&self.s[self.i..]).unwrap_or("");
                    let Some(ch) = rest.chars().next() else { return self.fail("invalid UTF-8") };
                    let mut buf = [0u16; 2];
                    units.extend_from_slice(ch.encode_utf16(&mut buf));
                    self.i += ch.len_utf8();
                }
            }
        }
    }
}

fn json_char(out: &mut String, c: char) {
    match c {
        '"' => out.push_str("\\\""),
        '\\' => out.push_str("\\\\"),
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        '\u{8}' => out.push_str("\\b"),
        '\u{c}' => out.push_str("\\f"),
        c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
        c => out.push(c),
    }
}

/// A JSON string literal of UTF-16 units, escaped as `JSON.stringify` and
/// Lean's `EncodeJson.str` escape it (a lone surrogate as `\udxxx`).
fn json_units(out: &mut String, units: &[u16]) {
    out.push('"');
    for r in char::decode_utf16(units.iter().copied()) {
        match r {
            Ok(c) => json_char(out, c),
            Err(e) => out.push_str(&format!("\\u{:04x}", e.unpaired_surrogate())),
        }
    }
    out.push('"');
}

/// A JSON string literal, escaped as `JSON.stringify` escapes it.
pub fn json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        json_char(out, c);
    }
    out.push('"');
}

/// `"key":`, starting an object member.
pub fn json_key(out: &mut String, k: &str) {
    json_str(out, k);
    out.push(':');
}

/// How a decoder's error names a JSON value (as the TypeScript codecs do).
fn describe(j: Option<&JsonValue>) -> String {
    match j {
        None => "nothing".to_string(),
        Some(JsonValue::Null) => "null".to_string(),
        Some(JsonValue::Bool(b)) => format!("the boolean {b}"),
        Some(JsonValue::Number(n)) => {
            // as JavaScript's `String(number)` writes it
            let x: f64 = n.parse().unwrap_or(f64::NAN);
            let a = x.abs();
            if x.is_infinite() {
                format!("the number {}Infinity", if x < 0.0 { "-" } else { "" })
            } else if a >= 1e21 || (a < 1e-6 && a != 0.0) {
                let e = format!("{x:e}");
                format!("the number {}", if e.contains("e-") { e } else { e.replace('e', "e+") })
            } else if x.fract() == 0.0 {
                format!("the number {}", x as i64)
            } else {
                format!("the number {x}")
            }
        }
        Some(JsonValue::Str(u)) => {
            let mut s = String::from("the string ");
            if u.len() > 40 {
                let mut cut = u[..40].to_vec();
                cut.extend("…".encode_utf16());
                json_units(&mut s, &cut);
            } else {
                json_units(&mut s, u);
            }
            s
        }
        Some(JsonValue::Array(_)) => "an array".to_string(),
        Some(JsonValue::Object(_)) => "an object".to_string(),
    }
}

fn expected<T>(path: &str, what: &str, j: Option<&JsonValue>) -> Result<T, DecodeError> {
    decode_error(path, format!("expected {what}, got {}", describe(j)))
}

/// `path` extended by an object key.
pub fn key_path(path: &str, key: &str) -> String {
    let mut cs = key.chars();
    let ident = cs.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && cs.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    if ident {
        format!("{path}.{key}")
    } else {
        let mut s = format!("{path}[");
        json_str(&mut s, key);
        s.push(']');
        s
    }
}

type Encoder<T> = Arc<dyn Fn(&T, &mut String)>;
type Decoder<T> = Arc<dyn Fn(&JsonValue, &str) -> Result<T, DecodeError>>;

/// Encodes values of `T` as JSON text and decodes them back, validating.
pub struct Codec<T> {
    enc: Encoder<T>,
    dec: Decoder<T>,
    /// Whether the encoding can be `null` (`Unit`, `Option`): an `Option` of
    /// such a type boxes `some` as `{"some": ...}`.
    nullable: bool,
}

impl<T> Clone for Codec<T> {
    fn clone(&self) -> Codec<T> {
        Codec { enc: self.enc.clone(), dec: self.dec.clone(), nullable: self.nullable }
    }
}

impl<T: 'static> Codec<T> {
    pub fn new(
        enc: impl Fn(&T, &mut String) + 'static,
        dec: impl Fn(&JsonValue, &str) -> Result<T, DecodeError> + 'static,
    ) -> Codec<T> {
        Codec { enc: Arc::new(enc), dec: Arc::new(dec), nullable: false }
    }

    fn with_nullable(mut self) -> Codec<T> {
        self.nullable = true;
        self
    }

    /// `v` as JSON text.
    pub fn encode(&self, v: &T) -> String {
        let mut out = String::new();
        (self.enc)(v, &mut out);
        out
    }

    /// `v` as JSON, appended to `out`.
    pub fn encode_into(&self, v: &T, out: &mut String) {
        (self.enc)(v, out)
    }

    /// A value from JSON text; the error names the JSON path of the first
    /// malformed value.
    pub fn decode(&self, text: &str) -> Result<T, DecodeError> {
        (self.dec)(&parse_json(text)?, "$")
    }

    /// A value from parsed JSON at `path` (`$` for a whole document).
    pub fn decode_value(&self, j: &JsonValue, path: &str) -> Result<T, DecodeError> {
        (self.dec)(j, path)
    }
}

/// A string of decimal digits without leading zeros (and an optional `-`
/// when `signed`, never `-0`), as text.
fn decode_digits(j: &JsonValue, path: &str, what: &str, signed: bool) -> Result<String, DecodeError> {
    if let JsonValue::Str(u) = j {
        if let Ok(s) = String::from_utf16(u) {
            let d = if signed { s.strip_prefix('-').unwrap_or(&s) } else { &s };
            let canonical = d == "0" || (!d.is_empty() && !d.starts_with('0') && d.bytes().all(|b| b.is_ascii_digit()));
            if canonical && s != "-0" {
                return Ok(s);
            }
        }
    }
    expected(path, &format!("{what} as a string of decimal digits"), Some(j))
}

/// `Nat`: a string of decimal digits, `"0"` or without leading zeros.
#[cfg(feature = "bigint")]
pub fn nat_codec() -> Codec<Nat> {
    Codec::new(
        |v: &Nat, out: &mut String| json_str(out, &v.to_string()),
        |j: &JsonValue, path: &str| {
            let s = decode_digits(j, path, "a Nat", false)?;
            Ok(s.parse().unwrap_or_default())
        },
    )
}

/// `Int`: a string of decimal digits with an optional `-` (never `"-0"`).
#[cfg(feature = "bigint")]
pub fn int_codec() -> Codec<Int> {
    Codec::new(
        |v: &Int, out: &mut String| json_str(out, &v.to_string()),
        |j: &JsonValue, path: &str| {
            let s = decode_digits(j, path, "an Int", true)?;
            Ok(s.parse().unwrap_or_default())
        },
    )
}

fn uint_codec<T: TryFrom<u64> + Into<u64> + Copy + 'static>(bits: u32) -> Codec<T> {
    Codec::new(
        |v: &T, out: &mut String| json_str(out, &(*v).into().to_string()),
        move |j: &JsonValue, path: &str| {
            let s = decode_digits(j, path, &format!("a UInt{bits}"), false)?;
            match s.parse::<u64>().ok().and_then(|n| T::try_from(n).ok()) {
                Some(n) => Ok(n),
                None => decode_error(path, format!("{s} is out of range for UInt{bits}")),
            }
        },
    )
}

/// `UInt8`: like `Nat`, below 2^8.
pub fn uint8_codec() -> Codec<u8> {
    uint_codec(8)
}

/// `UInt16`: like `Nat`, below 2^16.
pub fn uint16_codec() -> Codec<u16> {
    uint_codec(16)
}

/// `UInt32`: like `Nat`, below 2^32.
pub fn uint32_codec() -> Codec<u32> {
    uint_codec(32)
}

/// `UInt64`: like `Nat`, below 2^64.
pub fn uint64_codec() -> Codec<u64> {
    uint_codec(64)
}

/// A JSON number that is a whole number of magnitude at most 2^53 - 1.
fn safe_integer(j: &JsonValue) -> Option<i64> {
    let JsonValue::Number(n) = j else { return None };
    let x: f64 = n.parse().ok()?;
    if x.fract() == 0.0 && x.abs() <= MAX53 as f64 { Some(x as i64) } else { None }
}

/// `Nat53`: a JSON number.
pub fn n53_codec() -> Codec<u64> {
    Codec::new(
        |v: &u64, out: &mut String| out.push_str(&v.to_string()),
        |j: &JsonValue, path: &str| match safe_integer(j) {
            Some(n) if n >= 0 => Ok(n as u64),
            _ => expected(path, "a Nat53 (a whole number from 0 to 2^53 - 1)", Some(j)),
        },
    )
}

/// `Int53`: a JSON number.
pub fn i53_codec() -> Codec<i64> {
    Codec::new(
        |v: &i64, out: &mut String| out.push_str(&v.to_string()),
        |j: &JsonValue, path: &str| match safe_integer(j) {
            Some(n) => Ok(n),
            None => expected(path, "an Int53 (a whole number of magnitude below 2^53)", Some(j)),
        },
    )
}

pub fn bool_codec() -> Codec<bool> {
    Codec::new(
        |v: &bool, out: &mut String| out.push_str(if *v { "true" } else { "false" }),
        |j: &JsonValue, path: &str| match j {
            JsonValue::Bool(b) => Ok(*b),
            _ => expected(path, "a boolean", Some(j)),
        },
    )
}

/// Lean strings are Unicode scalar values: a lone surrogate is rejected.
pub fn string_codec() -> Codec<String> {
    Codec::new(
        |v: &String, out: &mut String| json_str(out, v),
        |j: &JsonValue, path: &str| match j {
            JsonValue::Str(u) => match String::from_utf16(u) {
                Ok(s) => Ok(s),
                Err(_) => decode_error(path, "a string with a lone surrogate is not a Lean String".to_string()),
            },
            _ => expected(path, "a string", Some(j)),
        },
    )
}

/// `Char`: a string of exactly one code point (not a surrogate).
pub fn char_codec() -> Codec<char> {
    Codec::new(
        |v: &char, out: &mut String| {
            out.push('"');
            json_char(out, *v);
            out.push('"');
        },
        |j: &JsonValue, path: &str| {
            if let JsonValue::Str(u) = j {
                let mut cs = char::decode_utf16(u.iter().copied());
                if let (Some(Ok(c)), None) = (cs.next(), cs.next()) {
                    return Ok(c);
                }
            }
            expected(path, "a Char (a string of one code point)", Some(j))
        },
    )
}

/// `Unit`: `null`.
pub fn unit_codec() -> Codec<()> {
    Codec::new(
        |_: &(), out: &mut String| out.push_str("null"),
        |j: &JsonValue, path: &str| match j {
            JsonValue::Null => Ok(()),
            _ => expected(path, "null (Unit)", Some(j)),
        },
    )
    .with_nullable()
}

/// `List α` / `Array α`: a JSON array.
pub fn list_codec<A: 'static>(a: Codec<A>) -> Codec<List<A>> {
    let d = a.clone();
    Codec::new(
        move |v: &List<A>, out: &mut String| {
            out.push('[');
            for (i, x) in v.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                a.encode_into(x, out);
            }
            out.push(']');
        },
        move |j: &JsonValue, path: &str| match j {
            JsonValue::Array(xs) => xs
                .iter()
                .enumerate()
                .map(|(i, x)| d.decode_value(x, &format!("{path}[{i}]")))
                .collect(),
            _ => expected(path, "an array", Some(j)),
        },
    )
}

/// The value of member `key` of object members `o`, if any (the last one).
fn member_of<'a>(o: &'a [(String, JsonValue)], key: &str) -> Option<&'a JsonValue> {
    o.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// `Option α`: `null` for `none`; `some v` is `v`, or `{"some": v}` when `v`'s
/// own encoding can be `null` (`Option (Option α)`, `Option Unit`).
pub fn option_codec<A: 'static>(a: Codec<A>) -> Codec<Option<A>> {
    let boxed = a.nullable;
    let d = a.clone();
    Codec::new(
        move |v: &Option<A>, out: &mut String| match v {
            None => out.push_str("null"),
            Some(x) if boxed => {
                out.push('{');
                json_key(out, "some");
                a.encode_into(x, out);
                out.push('}');
            }
            Some(x) => a.encode_into(x, out),
        },
        move |j: &JsonValue, path: &str| match j {
            JsonValue::Null => Ok(None),
            _ if boxed => {
                let o = decode_object(j, path, "null or {\"some\": ...}")?;
                decode_field(o, path, "some", &d).map(Some)
            }
            _ => d.decode_value(j, path).map(Some),
        },
    )
    .with_nullable()
}

/// `Except ε α`: `{"ok": v}` or `{"error": e}`.
pub fn except_codec<E: 'static, A: 'static>(e: Codec<E>, a: Codec<A>) -> Codec<Result<A, E>> {
    let (de, da) = (e.clone(), a.clone());
    Codec::new(
        move |v: &Result<A, E>, out: &mut String| {
            out.push('{');
            match v {
                Ok(x) => {
                    json_key(out, "ok");
                    a.encode_into(x, out);
                }
                Err(x) => {
                    json_key(out, "error");
                    e.encode_into(x, out);
                }
            }
            out.push('}');
        },
        move |j: &JsonValue, path: &str| {
            let what = "{\"ok\": ...} or {\"error\": ...}";
            let o = decode_object(j, path, what)?;
            if let Some(x) = member_of(o, "ok") {
                return da.decode_value(x, &key_path(path, "ok")).map(Ok);
            }
            if let Some(x) = member_of(o, "error") {
                return de.decode_value(x, &key_path(path, "error")).map(Err);
            }
            expected(path, what, Some(j))
        },
    )
}

/// `α × β`: a 2-element array.
pub fn prod_codec<A: 'static, B: 'static>(a: Codec<A>, b: Codec<B>) -> Codec<(A, B)> {
    let (da, db) = (a.clone(), b.clone());
    Codec::new(
        move |v: &(A, B), out: &mut String| {
            out.push('[');
            a.encode_into(&v.0, out);
            out.push(',');
            b.encode_into(&v.1, out);
            out.push(']');
        },
        move |j: &JsonValue, path: &str| match j {
            JsonValue::Array(xs) if xs.len() == 2 => Ok((
                da.decode_value(&xs[0], &format!("{path}[0]"))?,
                db.decode_value(&xs[1], &format!("{path}[1]"))?,
            )),
            _ => expected(path, "a pair (an array of 2 elements)", Some(j)),
        },
    )
}

/// `Std.HashMap κ ν`: an array of `[key, value]` pairs, sorted by the JSON text
/// of the key (code point order), so equal maps give equal text. Duplicate
/// keys are rejected.
pub fn map_codec<K: Ord + 'static, V: 'static>(k: Codec<K>, v: Codec<V>) -> Codec<Map<K, V>> {
    let (dk, dv) = (k.clone(), v.clone());
    Codec::new(
        move |m: &Map<K, V>, out: &mut String| {
            let mut es: Vec<(String, String)> = m.iter().map(|(x, y)| (k.encode(x), v.encode(y))).collect();
            es.sort();
            out.push('[');
            for (i, (x, y)) in es.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('[');
                out.push_str(x);
                out.push(',');
                out.push_str(y);
                out.push(']');
            }
            out.push(']');
        },
        move |j: &JsonValue, path: &str| {
            let JsonValue::Array(es) = j else {
                return expected(path, "an array of [key, value] pairs", Some(j));
            };
            let mut kvs = Vec::with_capacity(es.len());
            for (i, e) in es.iter().enumerate() {
                let p = format!("{path}[{i}]");
                match e {
                    JsonValue::Array(kv) if kv.len() == 2 => kvs.push((
                        dk.decode_value(&kv[0], &format!("{p}[0]"))?,
                        dv.decode_value(&kv[1], &format!("{p}[1]"))?,
                    )),
                    _ => return expected(&p, "a [key, value] pair", Some(e)),
                }
            }
            let n = kvs.len();
            let m: Map<K, V> = kvs.into_iter().collect();
            if m.len() != n {
                return decode_error(path, "duplicate key in a map".to_string());
            }
            Ok(m)
        },
    )
}

/// `Std.HashSet α` (a map to `()`): an array of the elements, sorted by their
/// JSON text. Duplicates are rejected.
pub fn set_codec<K: Ord + 'static>(k: Codec<K>) -> Codec<Map<K, ()>> {
    let dk = k.clone();
    Codec::new(
        move |m: &Map<K, ()>, out: &mut String| {
            let mut es: Vec<String> = m.keys().map(|x| k.encode(x)).collect();
            es.sort();
            out.push('[');
            out.push_str(&es.join(","));
            out.push(']');
        },
        move |j: &JsonValue, path: &str| {
            let JsonValue::Array(es) = j else {
                return expected(path, "an array (a set)", Some(j));
            };
            let mut xs = Vec::with_capacity(es.len());
            for (i, e) in es.iter().enumerate() {
                xs.push((dk.decode_value(e, &format!("{path}[{i}]"))?, ()));
            }
            let n = xs.len();
            let m: Map<K, ()> = xs.into_iter().collect();
            if m.len() != n {
                return decode_error(path, "duplicate element in a set".to_string());
            }
            Ok(m)
        },
    )
}

/// A `Box`ed field (a type that holds itself): the codec of the boxed type.
#[allow(clippy::borrowed_box)]
pub fn box_codec<A: 'static>(a: Codec<A>) -> Codec<Box<A>> {
    let d = a.clone();
    let nullable = a.nullable;
    let c = Codec::new(
        move |v: &Box<A>, out: &mut String| a.encode_into(v, out),
        move |j: &JsonValue, path: &str| d.decode_value(j, path).map(Box::new),
    );
    if nullable { c.with_nullable() } else { c }
}

// Helpers for the generated codecs of structures and unions.

/// `j` as a JSON object: its members.
pub fn decode_object<'a>(j: &'a JsonValue, path: &str, what: &str) -> Result<&'a [(String, JsonValue)], DecodeError> {
    match j {
        JsonValue::Object(o) => Ok(o),
        _ => expected(path, what, Some(j)),
    }
}

/// Member `key` of object `o` (at `path`), decoded; a missing member is an
/// error. Members the type does not have are ignored.
pub fn decode_field<T: 'static>(o: &[(String, JsonValue)], path: &str, key: &str, c: &Codec<T>) -> Result<T, DecodeError> {
    match member_of(o, key) {
        Some(v) => c.decode_value(v, &key_path(path, key)),
        None => decode_error(path, format!("missing field \"{key}\"")),
    }
}

fn constructors(ty: &str, tags: &[&str]) -> String {
    let names: Vec<String> = tags
        .iter()
        .map(|t| {
            let mut s = String::new();
            json_str(&mut s, t);
            s
        })
        .collect();
    format!("a constructor of {ty} ({})", names.join(", "))
}

/// The `"tag"` of a union value: the index of one of `tags`.
pub fn decode_tag(o: &[(String, JsonValue)], path: &str, ty: &str, tags: &[&str]) -> Result<usize, DecodeError> {
    let t = member_of(o, "tag");
    if let Some(JsonValue::Str(u)) = t {
        if let Some(i) = tags.iter().position(|x| x.encode_utf16().eq(u.iter().copied())) {
            return Ok(i);
        }
    }
    expected(&key_path(path, "tag"), &constructors(ty, tags), t)
}

/// A value of an enum-like inductive: the index of one of the constructor
/// names `tags`.
pub fn decode_enum(j: &JsonValue, path: &str, ty: &str, tags: &[&str]) -> Result<usize, DecodeError> {
    if let JsonValue::Str(u) = j {
        if let Some(i) = tags.iter().position(|x| x.encode_utf16().eq(u.iter().copied())) {
            return Ok(i);
        }
    }
    expected(path, &constructors(ty, tags), Some(j))
}
