// SPDX-License-Identifier: GPL-3.0-or-later
//! Minimal 80-bit `long double` emulation for the numfmt port.
//!
//! GNU numfmt does all numeric work in C `long double` (x87 80-bit:
//! 64-bit significand, 15-bit exponent).  We model a value as
//! `(-1)^neg * mant * 2^exp2` where `mant` is a BigUint kept to at most
//! 64 significant bits, rounded to nearest-even on every operation —
//! matching the precision (not the exact bit patterns) of 80-bit ops.
//!
//! Documented limitation: inputs in the 80-bit *denormal* range
//! (~1e-4940..1e-4951) keep full 64-bit precision here where hardware
//! would lose bits; results there may differ in the last digit.

use num_bigint::BigUint;
use num_integer::Integer;
use num_traits::{One, Zero};
use std::cmp::Ordering;

const MANT_BITS: usize = 64;

#[derive(Clone, Debug)]
pub struct Ld {
    neg: bool,
    /// significand; value = (-1)^neg * mant * 2^exp2
    mant: BigUint,
    exp2: i64,
}

fn bitlen(u: &BigUint) -> i64 {
    // floor(log2(u)) + 1
    let bits = u.bits();
    bits as i64
}

impl Ld {
    pub fn zero() -> Ld {
        Ld {
            neg: false,
            mant: BigUint::zero(),
            exp2: 0,
        }
    }

    pub fn is_zero(&self) -> bool {
        self.mant.is_zero()
    }

    pub fn neg_flag(&self) -> bool {
        self.neg
    }

    pub fn abs(&self) -> Ld {
        let mut r = self.clone();
        r.neg = false;
        r
    }

    pub fn neg(&self) -> Ld {
        let mut r = self.clone();
        r.neg = !self.neg;
        r
    }

    fn from_parts(neg: bool, mant: BigUint, exp2: i64) -> Ld {
        if mant.is_zero() {
            return Ld { neg, mant, exp2: 0 };
        }
        Ld { neg, mant, exp2 }
    }

    pub fn from_u64(v: u64) -> Ld {
        if v == 0 {
            return Ld::zero();
        }
        Self::normalize(BigUint::from(v), BigUint::one(), 0, false)
    }

    pub fn from_i64(v: i64) -> Ld {
        if v == 0 {
            return Ld::zero();
        }
        Self::normalize(BigUint::from(v.unsigned_abs()), BigUint::one(), 0, v < 0)
    }

    /// Core reduction: value = (-1)^neg * num/den * 2^exp2, rounded to
    /// <= MANT_BITS significant bits, ties-to-even.
    fn normalize(num: BigUint, den: BigUint, exp2: i64, neg: bool) -> Ld {
        if num.is_zero() {
            return Ld::from_parts(neg, BigUint::zero(), 0);
        }
        let bl_num = bitlen(&num);
        let bl_den = bitlen(&den);
        // choose sh so the quotient q has ~66 bits
        let sh = (MANT_BITS + 2) as i64 + bl_den - bl_num;
        let (q, r) = if sh >= 0 {
            (num << sh as usize).div_rem(&den)
        } else {
            num.div_rem(&(den << (-sh) as usize))
        };
        // num/den = (q + frac) * 2^-sh ; value = (q+frac) * 2^(exp2 - sh)
        let mut q = q;
        let mut exp2 = exp2 - sh;
        let bl_q = bitlen(&q);
        if bl_q > MANT_BITS as i64 {
            let drop = bl_q - MANT_BITS as i64;
            let half = BigUint::one() << (drop as usize - 1);
            let low_mask = (&BigUint::one() << drop as usize) - BigUint::one();
            let low = &q & &low_mask;
            q >>= drop as usize;
            exp2 += drop;
            let half_bit = (&low & &half) != BigUint::zero();
            let below = &low & (&half - BigUint::one());
            let round_up = if half_bit {
                if below != BigUint::zero() || !r.is_zero() {
                    true
                } else {
                    // exact tie -> round to even
                    (&q & BigUint::one()) != BigUint::zero()
                }
            } else {
                false
            };
            if round_up {
                q += BigUint::one();
                if bitlen(&q) > MANT_BITS as i64 {
                    q >>= 1usize;
                    exp2 += 1;
                }
            }
        }
        Ld::from_parts(neg, q, exp2)
    }

    /// value = self * other
    pub fn mul(&self, o: &Ld) -> Ld {
        if self.is_zero() || o.is_zero() {
            return Ld::from_parts(self.neg != o.neg, BigUint::zero(), 0);
        }
        Self::normalize(
            &self.mant * &o.mant,
            BigUint::one(),
            self.exp2 + o.exp2,
            self.neg != o.neg,
        )
    }

    /// value = self / other
    pub fn div(&self, o: &Ld) -> Ld {
        if self.is_zero() {
            return Ld::from_parts(self.neg != o.neg, BigUint::zero(), 0);
        }
        if o.is_zero() {
            // C long double division by zero -> inf; unreachable in numfmt
            return Ld::zero();
        }
        Self::normalize(
            self.mant.clone(),
            o.mant.clone(),
            self.exp2 - o.exp2,
            self.neg != o.neg,
        )
    }

    pub fn mul_u64(&self, m: u64) -> Ld {
        if m == 0 || self.is_zero() {
            return Ld::zero();
        }
        Self::normalize(
            &self.mant * BigUint::from(m),
            BigUint::one(),
            self.exp2,
            self.neg,
        )
    }

    pub fn div_u64(&self, d: u64) -> Ld {
        if d == 0 || self.is_zero() {
            return Ld::zero();
        }
        Self::normalize(self.mant.clone(), BigUint::from(d), self.exp2, self.neg)
    }

    /// self * 2^e
    pub fn mul_pow2(&self, e: i64) -> Ld {
        Ld::from_parts(self.neg, self.mant.clone(), self.exp2 + e)
    }

    /// self * 10^k  (k >= 0), replicating repeated *= 10 rounding only
    /// approximately — used via mul_u64 loop where exactness matters.
    pub fn mul_pow10(&self, k: u32) -> Ld {
        let mut r = self.clone();
        for _ in 0..k {
            r = r.mul_u64(10);
        }
        r
    }

    /// self / 10^k via powerld-style product then general division.
    pub fn div_pow10(&self, k: u32) -> Ld {
        if k == 0 {
            return self.clone();
        }
        // powerld(10,k): 10 * 10 * ... (k-1 extra muls)
        let mut p = Ld::from_u64(10);
        for _ in 1..k {
            p = p.mul_u64(10);
        }
        self.div(&p)
    }

    /// self + other (exact-ish, 64-bit result)
    pub fn add(&self, o: &Ld) -> Ld {
        if self.is_zero() {
            return o.clone();
        }
        if o.is_zero() {
            return self.clone();
        }
        if self.neg == o.neg {
            let e_min = self.exp2.min(o.exp2);
            let d1 = (self.exp2 - e_min) as usize;
            let d2 = (o.exp2 - e_min) as usize;
            if d1.max(d2) > 100000 {
                // exponent gap too large to matter at 64-bit precision;
                // keep the larger (cmp_abs decides)
                return if self.cmp_abs(o) != Ordering::Less {
                    self.clone()
                } else {
                    o.clone()
                };
            }
            let sum = (&self.mant << d1) + (&o.mant << d2);
            return Ld::normalize(sum, BigUint::one(), e_min, self.neg);
        }
        // different signs: subtract smaller magnitude from larger
        match self.cmp_abs(o) {
            Ordering::Equal => Ld::zero(),
            Ordering::Greater => {
                let e_min = self.exp2.min(o.exp2);
                let d1 = (self.exp2 - e_min) as usize;
                let d2 = (o.exp2 - e_min) as usize;
                let diff = (&self.mant << d1) - (&o.mant << d2);
                Ld::normalize(diff, BigUint::one(), e_min, self.neg)
            }
            Ordering::Less => {
                let e_min = self.exp2.min(o.exp2);
                let d1 = (self.exp2 - e_min) as usize;
                let d2 = (o.exp2 - e_min) as usize;
                let diff = (&o.mant << d2) - (&self.mant << d1);
                Ld::normalize(diff, BigUint::one(), e_min, o.neg)
            }
        }
    }

    /// self - other
    pub fn sub(&self, o: &Ld) -> Ld {
        self.add(&o.neg())
    }

    /// trunc toward zero -> i64 (assumes |v| < 2^63)
    pub fn trunc_to_i64(&self) -> i64 {
        if self.is_zero() {
            return 0;
        }
        // integer part = mant >> -exp2 (if exp2 < 0) else mant << exp2
        let int = if self.exp2 >= 0 {
            &self.mant << self.exp2 as usize
        } else {
            &self.mant >> (-self.exp2) as usize
        };
        // fits i64 by contract
        let v: i128 = int.iter_u64_digits().next().map(|d| d as i128).unwrap_or(0)
            + (int
                .iter_u64_digits()
                .nth(1)
                .map(|d| (d as i128) << 64)
                .unwrap_or(0));
        let v = if self.neg { -v } else { v };
        v.clamp(i64::MIN as i128, i64::MAX as i128) as i64
    }

    /// floor() as i64 (assumes result fits)
    pub fn floor_to_i64(&self) -> i64 {
        if self.exp2 >= 0 || self.is_zero() {
            return self.trunc_to_i64();
        }
        // value = mant / 2^-exp2 ; floor for positive = mant >> s
        let s = (-self.exp2) as usize;
        let q = &self.mant >> s;
        // fractional part nonzero?
        let rem = &self.mant & ((BigUint::one() << s) - BigUint::one());
        let mut v = big_uint_to_i128(&q);
        if self.neg {
            // floor(-x) = -ceil(x) = -(trunc + (rem!=0))
            if !rem.is_zero() {
                v += 1;
            }
            -(v as i64)
        } else {
            v as i64
        }
    }

    /// ceil() as i64
    pub fn ceil_to_i64(&self) -> i64 {
        if self.exp2 >= 0 || self.is_zero() {
            return self.trunc_to_i64();
        }
        let s = (-self.exp2) as usize;
        let q = &self.mant >> s;
        let rem = &self.mant & ((BigUint::one() << s) - BigUint::one());
        let mut v = big_uint_to_i128(&q);
        if self.neg {
            -(v as i64)
        } else {
            if !rem.is_zero() {
                v += 1;
            }
            v as i64
        }
    }

    /// |self| < |other| ?
    pub fn abs_lt(&self, o: &Ld) -> bool {
        self.cmp_abs(o) == Ordering::Less
    }

    pub fn cmp_abs(&self, o: &Ld) -> Ordering {
        if self.is_zero() && o.is_zero() {
            return Ordering::Equal;
        }
        if self.is_zero() {
            return Ordering::Less;
        }
        if o.is_zero() {
            return Ordering::Greater;
        }
        // compare mant1*2^e1 vs mant2*2^e2 via bit-length estimate then exact
        let e1 = self.exp2 + bitlen(&self.mant);
        let e2 = o.exp2 + bitlen(&o.mant);
        if e1 != e2 {
            return e1.cmp(&e2);
        }
        // align: compare mant1 << (e1-mantbits...) — use exp2 diff
        let d = self.exp2 - o.exp2;
        if d >= 0 {
            (&self.mant << d as usize).cmp(&o.mant)
        } else {
            self.mant.cmp(&(&o.mant << (-d) as usize))
        }
    }

    /// self <=> u64 (signed comparison; self may be negative)
    pub fn cmp_i64(&self, v: i64) -> Ordering {
        if self.neg {
            if v >= 0 {
                return Ordering::Less;
            }
            return self
                .abs()
                .cmp_abs(&Ld::from_i64(v.wrapping_abs()))
                .reverse();
        }
        if v < 0 {
            return Ordering::Greater;
        }
        self.cmp_abs(&Ld::from_i64(v))
    }

    /// decimal exponent: largest k with |v| >= 10^k  (expld-style loop
    /// is used where C loops; this is for diagnostics only)
    pub fn dec_exponent(&self) -> i64 {
        if self.is_zero() {
            return 0;
        }
        // estimate via log2 then fix with exact compares
        let mut k = ((self.exp2 + bitlen(&self.mant)) as f64 * std::f64::consts::LOG10_2) as i64;
        // adjust so that 10^k <= |v| < 10^(k+1)
        loop {
            match self.cmp_abs_pow10(k) {
                Ordering::Less => k -= 1,
                Ordering::Equal => return k,
                Ordering::Greater => {
                    if self.cmp_abs_pow10(k + 1) == Ordering::Less {
                        return k;
                    }
                    k += 1;
                }
            }
            if !(-6000..6000).contains(&k) {
                return k;
            }
        }
    }

    /// |self| <=> 10^k
    pub fn cmp_abs_pow10(&self, k: i64) -> Ordering {
        if k >= 0 {
            // compare mant*2^e vs 5^k * 2^k -> mant*2^(e-k) vs 5^k
            let five_k = pow5(k as u32);
            let e = self.exp2 - k;
            if e >= 0 {
                // mant << e  vs  five_k
                if e > 4096 {
                    return Ordering::Greater;
                }
                (&self.mant << e as usize).cmp(&five_k)
            } else {
                // mant vs five_k << -e
                let sh = (-e) as usize;
                if sh > 100000 {
                    return Ordering::Less;
                }
                self.mant.cmp(&(&five_k << sh))
            }
        } else {
            // |v| vs 10^-m = 1/(10^m): compare mant*2^e*10^m vs 1
            let m = (-k) as u32;
            let five_m = pow5(m);
            // v >= 10^k  <=>  mant * 2^e * 10^m >= 1
            // mant * 5^m * 2^(e+m) vs 1
            let num = &self.mant * &five_m;
            let e = self.exp2 + m as i64;
            if e >= 0 {
                // num << e vs 1 -> always greater unless num==0
                if num.is_zero() {
                    Ordering::Less
                } else {
                    Ordering::Greater
                }
            } else {
                // num vs 1 << -e
                let sh = (-e) as usize;
                if sh > 200000 {
                    return Ordering::Less;
                }
                num.cmp(&(&BigUint::one() << sh))
            }
        }
    }

    /// Format as %.*f (fixed, `prec` digits after decimal point),
    /// correctly rounded half-to-even from the exact binary value.
    /// Returns digits WITHOUT sign; caller prepends '-' if neg.
    pub fn to_fixed_digits(&self, prec: usize) -> (String, bool) {
        // returns (digits_string_including_point, negative)
        if self.is_zero() {
            let mut s = String::from("0");
            if prec > 0 {
                s.push('.');
                s.extend(std::iter::repeat('0').take(prec));
            }
            return (s, self.neg);
        }
        let neg = self.neg;
        let m = &self.mant;
        let e = self.exp2;
        // integer part
        let int_part: BigUint = if e >= 0 {
            m << e as usize
        } else {
            m >> (-e) as usize
        };
        // remainder fraction = rem / 2^s where s = max(-e,0)
        let s = if e < 0 { (-e) as usize } else { 0 };
        let rem = if s > 0 {
            m & ((BigUint::one() << s) - BigUint::one())
        } else {
            BigUint::zero()
        };

        // generate prec+2 fraction digits for rounding
        let mut digits: Vec<u8> = Vec::with_capacity(prec + 2);
        let mut r = rem;
        for _ in 0..=prec + 1 {
            r *= 10u32;
            let d = if s == 0 {
                0u8
            } else {
                let q = &r >> s;
                r &= (BigUint::one() << s) - BigUint::one();
                // q should be a single digit
                q.iter_u64_digits().next().unwrap_or(0) as u8
            };
            digits.push(d);
        }
        // digits[0..prec] kept; digits[prec] is round digit; digits[prec+1] sticky-ish
        // also any remaining r != 0 contributes sticky
        let mut kept: Vec<u8> = digits[..prec].to_vec();
        let round_digit = digits[prec];
        let sticky = digits[prec + 1] != 0 || !r.is_zero();
        let mut int_digits: Vec<u8> = int_part.to_string().bytes().map(|b| b - b'0').collect();
        // last retained digit: last frac digit, or units digit when prec==0
        let last_kept = if prec > 0 {
            kept[prec - 1]
        } else {
            *int_digits.last().unwrap_or(&0)
        };
        let round_up = round_digit > 5 || (round_digit == 5 && (sticky || last_kept % 2 == 1));
        if round_up {
            // increment fraction (as integer over 10^prec) with carry
            let mut i = prec;
            loop {
                if i == 0 {
                    // carry into integer part
                    let mut j = int_digits.len();
                    loop {
                        if j == 0 {
                            int_digits.insert(0, 1);
                            break;
                        }
                        j -= 1;
                        if int_digits[j] == 9 {
                            int_digits[j] = 0;
                        } else {
                            int_digits[j] += 1;
                            break;
                        }
                    }
                    break;
                }
                i -= 1;
                if kept[i] == 9 {
                    kept[i] = 0;
                } else {
                    kept[i] += 1;
                    break;
                }
            }
        }
        let mut out = String::new();
        for d in int_digits {
            out.push((b'0' + d) as char);
        }
        if prec > 0 {
            out.push('.');
            for d in kept {
                out.push((b'0' + d) as char);
            }
        }
        (out, neg)
    }
}

// helpers ------------------------------------------------------------

fn pow5(k: u32) -> BigUint {
    let mut r = BigUint::one();
    let five = BigUint::from(5u32);
    for _ in 0..k {
        r *= &five;
    }
    r
}

fn big_uint_to_i128(u: &BigUint) -> i128 {
    let mut v: i128 = 0;
    for d in u.iter_u64_digits().rev() {
        v = (v << 64) | d as i128;
    }
    v
}
