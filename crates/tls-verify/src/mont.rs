//! Numbers as slices of 32-bit words, least significant first, and the Montgomery
//! multiplication that RSA and P-384 share. All slices of one call have the same length.

/// out = a * b / 2^(32 * n.len()) mod n, for an odd `n`, `a` and `b` below `n`, and
/// `n0` = [`neg_inverse`] of its lowest word.
///
/// Kept out of line: one copy for every size is what keeps P-384 small.
#[inline(never)]
pub(crate) fn mul(out: &mut [u32], a: &[u32], b: &[u32], n: &[u32], n0: u32) {
    let k = n.len();
    // Equal lengths seen by the compiler: no bounds check inside the loop.
    let (out, a, b) = (&mut out[..k], &a[..k], &b[..k]);
    out.fill(0);
    let mut top = 0u64;
    for &ai in a {
        let ai = u64::from(ai);
        let first = u64::from(out[0]) + ai * u64::from(b[0]);
        // The multiple of n that clears the lowest word, which is then shifted out.
        let m = u64::from((first as u32).wrapping_mul(n0));
        let mut carry_ab = first >> 32;
        let mut carry_mn = (u64::from(first as u32) + m * u64::from(n[0])) >> 32;
        for j in 1..k {
            let v = u64::from(out[j]) + ai * u64::from(b[j]) + carry_ab;
            carry_ab = v >> 32;
            let w = u64::from(v as u32) + m * u64::from(n[j]) + carry_mn;
            carry_mn = w >> 32;
            out[j - 1] = w as u32;
        }
        let v = top + carry_ab + carry_mn;
        out[k - 1] = v as u32;
        top = v >> 32;
    }
    reduce_once(out, top != 0, n);
}

/// -n^-1 mod 2^32 for an odd `n` (Newton: each step doubles the number of good bits).
pub(crate) fn neg_inverse(n: u32) -> u32 {
    let mut inverse = 1u32;
    for _ in 0..5 {
        inverse = inverse.wrapping_mul(2u32.wrapping_sub(n.wrapping_mul(inverse)));
    }
    inverse.wrapping_neg()
}

pub(crate) fn less_than(a: &[u32], b: &[u32]) -> bool {
    a.iter().rev().lt(b.iter().rev())
}

/// a += b; the carry out.
pub(crate) fn add(a: &mut [u32], b: &[u32]) -> bool {
    let mut carry = 0u64;
    for (x, y) in a.iter_mut().zip(b) {
        carry += u64::from(*x) + u64::from(*y);
        *x = carry as u32;
        carry >>= 32;
    }
    carry != 0
}

/// a -= b; the borrow out.
pub(crate) fn sub(a: &mut [u32], b: &[u32]) -> bool {
    let mut borrow = false;
    for (x, y) in a.iter_mut().zip(b) {
        let (difference, under) = x.overflowing_sub(*y);
        let (difference, under_again) = difference.overflowing_sub(u32::from(borrow));
        *x = difference;
        borrow = under || under_again;
    }
    borrow
}

/// Brings `a` (plus 2^(32 * len) when `carry`) below `n`, when it is below 2n.
pub(crate) fn reduce_once(a: &mut [u32], carry: bool, n: &[u32]) {
    if carry || !less_than(a, n) {
        sub(a, n);
    }
}

/// Reads big-endian bytes; the caller checks that they fit.
pub(crate) fn load(out: &mut [u32], bytes: &[u8]) {
    out.fill(0);
    for (i, byte) in bytes.iter().rev().enumerate() {
        out[i / 4] |= u32::from(*byte) << (8 * (i % 4));
    }
}

#[cfg(test)]
mod tests {
    use proptest::collection::vec;
    use proptest::prelude::*;
    use rsa::BigUint;
    use std::vec::Vec;

    use super::*;

    fn big(words: &[u32]) -> BigUint {
        BigUint::from_slice(words)
    }

    /// `value` mod `n`, as long as `n`.
    fn reduced(value: &[u32], n: &[u32]) -> Vec<u32> {
        let bytes = (big(value) % big(n)).to_bytes_le();
        let mut out = std::vec![0; n.len()];
        for (i, byte) in bytes.iter().enumerate() {
            out[i / 4] |= u32::from(*byte) << (8 * (i % 4));
        }
        out
    }

    /// Words where a carry is won or lost: random numbers almost never hold them.
    fn word() -> impl Strategy<Value = u32> {
        prop_oneof![
            Just(0),
            Just(1),
            Just(0x7fff_ffff),
            Just(0x8000_0000),
            Just(0xffff_fffe),
            Just(0xffff_ffff),
            any::<u32>(),
        ]
    }

    proptest! {
        #[test]
        fn carries(
            (n, a, b) in (1_usize..14).prop_flat_map(|k| (vec(word(), k), vec(word(), k), vec(word(), k))),
            largest in any::<bool>(),
        ) {
            let mut n = n;
            n[0] |= 3; // Odd, and more than one.
            let (mut a, b) = (reduced(&a, &n), reduced(&b, &n));
            if largest {
                a.copy_from_slice(&n);
                a[0] -= 1;
            }
            let (big_n, shift) = (big(&n), 32 * n.len());

            let mut out = std::vec![0xaaaa_aaaa; n.len()];
            mul(&mut out, &a, &b, &n, neg_inverse(n[0]));
            prop_assert!(big(&out) < big_n);
            prop_assert_eq!((big(&out) << shift) % &big_n, big(&a) * big(&b) % &big_n);

            let mut sum = a.clone();
            let carry = add(&mut sum, &b);
            reduce_once(&mut sum, carry, &n);
            prop_assert_eq!(big(&sum), (big(&a) + big(&b)) % &big_n);

            let mut difference = a.clone();
            if sub(&mut difference, &b) {
                add(&mut difference, &n);
            }
            prop_assert_eq!(big(&difference), (big(&a) + &big_n - big(&b)) % &big_n);
            prop_assert_eq!(less_than(&a, &b), big(&a) < big(&b));
        }
    }
}
