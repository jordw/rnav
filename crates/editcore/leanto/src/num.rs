//! `Nat` and `Int`.
//! `Leanto/Backend/Rust/RustReal.lean` proves what these functions return, as they are read from this file.
use num_bigint::{BigInt, BigUint};
use num_integer::Integer;
use num_traits::{Signed, ToPrimitive};
use std::cmp::Ordering;
use std::fmt;
use std::ops::{Add, Div, Mul, Rem, Sub};
use std::str::FromStr;
use std::sync::Arc;

/// Lean's `Nat`: a natural number of any size.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Nat(N);

/// Invariant: `Big` only holds values above `u64::MAX`.
#[derive(Clone, PartialEq, Eq, Hash)]
enum N {
    Small(u64),
    Big(Arc<BigUint>),
}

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

    /// The value modulo 2^64, interpreted signed (`Int64.ofNat`).
    pub fn to_i64_wrapping(&self) -> i64 {
        self.to_u64_wrapping() as i64
    }

    /// The value modulo 2^32, interpreted signed (`Int32.ofNat`).
    pub fn to_i32_wrapping(&self) -> i32 {
        self.to_u64_wrapping() as i32
    }

    /// The value modulo 2^16, interpreted signed (`Int16.ofNat`).
    pub fn to_i16_wrapping(&self) -> i16 {
        self.to_u64_wrapping() as i16
    }

    /// The value modulo 2^8, interpreted signed (`Int8.ofNat`).
    pub fn to_i8_wrapping(&self) -> i8 {
        self.to_u64_wrapping() as i8
    }
}

impl Default for Nat {
    fn default() -> Nat {
        Nat::ZERO
    }
}

impl From<u64> for Nat {
    fn from(n: u64) -> Nat {
        Nat(N::Small(n))
    }
}

impl From<BigUint> for Nat {
    fn from(b: BigUint) -> Nat {
        Nat::of_big(b)
    }
}

impl From<&Nat> for BigUint {
    fn from(n: &Nat) -> BigUint {
        n.to_big()
    }
}

impl FromStr for Nat {
    type Err = num_bigint::ParseBigIntError;
    fn from_str(s: &str) -> Result<Nat, Self::Err> {
        match s.parse::<u64>() {
            Ok(n) => Ok(Nat(N::Small(n))),
            Err(_) if s.len() > DIGITS_DIRECT && s.bytes().all(|b| b.is_ascii_digit()) => {
                Ok(Nat::of_big(parse_decimal(s.as_bytes())))
            }
            Err(_) => s.parse::<BigUint>().map(Nat::of_big),
        }
    }
}

/// Digit strings up to this long are parsed by num-bigint directly.
const DIGITS_DIRECT: usize = 1000;

/// The value of a string of ASCII decimal digits. num-bigint's own parse is
/// quadratic in the length (a 400,000-digit JSON string took 4 s); this one
/// splits the digits in two (the low half `DIGITS_DIRECT · 2^k` digits
/// long), parses each half, and combines them as `high · 10^(that) + low`
/// with the powers computed once by squaring: M(n) log n, as fast as
/// num-bigint's multiplication allows (docs/costs.md).
fn parse_decimal(d: &[u8]) -> BigUint {
    // pows[k] = 10^(DIGITS_DIRECT · 2^k), up to the first at least as long as `d`
    let mut pows = vec![BigUint::from(10u32).pow(DIGITS_DIRECT as u32)];
    while DIGITS_DIRECT << pows.len() < d.len() {
        let last = &pows[pows.len() - 1];
        let next = last * last;
        pows.push(next);
    }
    fn go(d: &[u8], pows: &[BigUint]) -> BigUint {
        if d.len() <= DIGITS_DIRECT {
            return BigUint::parse_bytes(d, 10).unwrap_or_default();
        }
        // the largest k with DIGITS_DIRECT · 2^k < len: the high part is at
        // most as long as the low one
        let mut k = 0;
        while DIGITS_DIRECT << (k + 1) < d.len() {
            k += 1;
        }
        let (hi, lo) = d.split_at(d.len() - (DIGITS_DIRECT << k));
        go(hi, pows) * &pows[k] + go(lo, pows)
    }
    go(d, &pows)
}

impl fmt::Display for Nat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            N::Small(n) => fmt::Display::fmt(n, f),
            N::Big(b) => fmt::Display::fmt(b, f),
        }
    }
}

impl fmt::Debug for Nat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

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

impl PartialOrd for Nat {
    fn partial_cmp(&self, other: &Nat) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq<u64> for Nat {
    fn eq(&self, other: &u64) -> bool {
        self.0 == N::Small(*other)
    }
}

impl PartialEq<Nat> for u64 {
    fn eq(&self, other: &Nat) -> bool {
        other == self
    }
}

impl PartialOrd<u64> for Nat {
    fn partial_cmp(&self, other: &u64) -> Option<Ordering> {
        Some(self.cmp(&Nat::from(*other)))
    }
}

impl PartialOrd<Nat> for u64 {
    fn partial_cmp(&self, other: &Nat) -> Option<Ordering> {
        Some(Nat::from(*self).cmp(other))
    }
}

fn nat_add(a: &Nat, b: &Nat) -> Nat {
    if let (N::Small(x), N::Small(y)) = (&a.0, &b.0)
        && let Some(z) = x.checked_add(*y)
    {
        return Nat(N::Small(z));
    }
    Nat::of_big(a.to_big() + b.to_big())
}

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

fn nat_mul(a: &Nat, b: &Nat) -> Nat {
    if let (N::Small(x), N::Small(y)) = (&a.0, &b.0)
        && let Some(z) = x.checked_mul(*y)
    {
        return Nat(N::Small(z));
    }
    Nat::of_big(a.to_big() * b.to_big())
}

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

binop!(Nat, Add, add, nat_add, u64);
binop!(Nat, Sub, sub, nat_sub, u64);
binop!(Nat, Mul, mul, nat_mul, u64);
binop!(Nat, Div, div, nat_div, u64);
binop!(Nat, Rem, rem, nat_rem, u64);

// ---------------------------------------------------------------------------
// Int

/// Lean's `Int`: an integer of any size.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Int(I);

/// Invariant: `Big` only holds values outside the `i64` range.
#[derive(Clone, PartialEq, Eq, Hash)]
enum I {
    Small(i64),
    Big(Arc<BigInt>),
}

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

impl Default for Int {
    fn default() -> Int {
        Int::ZERO
    }
}

impl From<i64> for Int {
    fn from(n: i64) -> Int {
        Int(I::Small(n))
    }
}

impl From<BigInt> for Int {
    fn from(b: BigInt) -> Int {
        Int::of_big(b)
    }
}

impl FromStr for Int {
    type Err = num_bigint::ParseBigIntError;
    fn from_str(s: &str) -> Result<Int, Self::Err> {
        match s.parse::<i64>() {
            Ok(n) => Ok(Int(I::Small(n))),
            Err(_) => {
                let (neg, d) = match s.strip_prefix('-') {
                    Some(d) => (true, d),
                    None => (false, s),
                };
                if d.len() > DIGITS_DIRECT && d.bytes().all(|b| b.is_ascii_digit()) {
                    let m = BigInt::from(parse_decimal(d.as_bytes()));
                    Ok(Int::of_big(if neg { -m } else { m }))
                } else {
                    s.parse::<BigInt>().map(Int::of_big)
                }
            }
        }
    }
}

impl fmt::Display for Int {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            I::Small(n) => fmt::Display::fmt(n, f),
            I::Big(b) => fmt::Display::fmt(b, f),
        }
    }
}

impl fmt::Debug for Int {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Ord for Int {
    fn cmp(&self, other: &Int) -> Ordering {
        match (&self.0, &other.0) {
            (I::Small(a), I::Small(b)) => a.cmp(b),
            _ => self.to_big().cmp(&other.to_big()),
        }
    }
}

impl PartialOrd for Int {
    fn partial_cmp(&self, other: &Int) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq<i64> for Int {
    fn eq(&self, other: &i64) -> bool {
        self.0 == I::Small(*other)
    }
}

impl PartialEq<Int> for i64 {
    fn eq(&self, other: &Int) -> bool {
        other == self
    }
}

impl PartialOrd<i64> for Int {
    fn partial_cmp(&self, other: &i64) -> Option<Ordering> {
        Some(self.cmp(&Int::from(*other)))
    }
}

impl PartialOrd<Int> for i64 {
    fn partial_cmp(&self, other: &Int) -> Option<Ordering> {
        Some(Int::from(*self).cmp(other))
    }
}

fn int_add(a: &Int, b: &Int) -> Int {
    if let (I::Small(x), I::Small(y)) = (&a.0, &b.0)
        && let Some(z) = x.checked_add(*y)
    {
        return Int(I::Small(z));
    }
    Int::of_big(a.to_big() + b.to_big())
}

fn int_sub(a: &Int, b: &Int) -> Int {
    if let (I::Small(x), I::Small(y)) = (&a.0, &b.0)
        && let Some(z) = x.checked_sub(*y)
    {
        return Int(I::Small(z));
    }
    Int::of_big(a.to_big() - b.to_big())
}

fn int_mul(a: &Int, b: &Int) -> Int {
    if let (I::Small(x), I::Small(y)) = (&a.0, &b.0)
        && let Some(z) = x.checked_mul(*y)
    {
        return Int(I::Small(z));
    }
    Int::of_big(a.to_big() * b.to_big())
}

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

binop!(Int, Add, add, int_add, i64);
binop!(Int, Sub, sub, int_sub, i64);
binop!(Int, Mul, mul, int_mul, i64);
binop!(Int, Div, div, int_div, i64);
binop!(Int, Rem, rem, int_rem, i64);

/// `Char.ofNat`: `'\0'` unless `n` is a Unicode scalar value (not a
/// surrogate, at most U+10FFFF). A `Char` is a `char`.
pub fn char_of_nat(n: &Nat) -> char {
    n.to_u64()
        .and_then(|v| u32::try_from(v).ok())
        .and_then(char::from_u32)
        .unwrap_or('\0')
}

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
