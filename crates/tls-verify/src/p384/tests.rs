//! The branches of the point addition that no message can be chosen to reach: the digest is
//! given directly, and the key is G or -G, so that both terms meet on the same point.

use p384::elliptic_curve::{
    bigint::U384, ops::Reduce, point::AffineCoordinates, sec1::ToEncodedPoint, PrimeField,
};
use p384::{AffinePoint, FieldBytes, ProjectivePoint, Scalar};

use super::*;

fn x_as_scalar(k: Scalar) -> Scalar {
    let x = (ProjectivePoint::GENERATOR * k).to_affine().x();
    <Scalar as Reduce<U384>>::reduce_bytes(&x)
}

fn der_integer(value: &FieldBytes) -> std::vec::Vec<u8> {
    let start = value.iter().position(|&b| b != 0).unwrap_or(BYTES - 1);
    let pad = usize::from(value[start] >= 0x80);
    let mut out = std::vec![2, (BYTES - start + pad) as u8];
    out.extend(std::iter::repeat_n(0, pad));
    out.extend_from_slice(&value[start..]);
    out
}

fn verify(q: AffinePoint, h: Scalar, r: Scalar, s: Scalar) -> bool {
    let fields = [der_integer(&r.to_repr()), der_integer(&s.to_repr())].concat();
    let signature = [std::vec![0x30, fields.len() as u8], fields].concat();
    let digest: [u8; BYTES] = h.to_repr().into();
    verify_digest(q.to_encoded_point(false).as_bytes(), &digest, &signature)
}

#[test]
fn equal_and_opposite_terms() {
    let g = AffinePoint::GENERATOR;
    let minus_g = (-ProjectivePoint::GENERATOR).to_affine();
    for k in [1_u64, 2, 7, 1234567, u64::MAX] {
        let k = Scalar::from(k);
        let r = x_as_scalar(k);
        let inverse = k.invert().unwrap();
        let s = (r + r) * inverse;
        // u1 = u2 with Q = G: every addition of the second term doubles; the sum is k G.
        assert!(verify(g, r, r, s));
        assert!(!verify(g, r, r, s + Scalar::ONE));
        // u1 = -u2 with Q = -G: the same, with the signs crossed.
        assert!(verify(minus_g, -r, r, -s));
        // u1 G = -u2 Q: the sum is the point at infinity.
        assert!(!verify(minus_g, r, r, s));
        assert!(!verify(g, -r, r, s));
    }
}

#[test]
fn zero_digest() {
    // u1 = 0: only the key's term remains. Q = G, so s = r / k.
    let k = Scalar::from(99_u64);
    let r = x_as_scalar(k);
    let s = r * k.invert().unwrap();
    assert!(verify(AffinePoint::GENERATOR, Scalar::ZERO, r, s));
}

#[test]
fn constants() {
    // R^2 mod m is 1 doubled 768 times.
    for (m, rr) in [(P, RR_P), (N, RR_N)] {
        let mut x = [0; WORDS];
        x[0] = 1;
        for _ in 0..768 {
            let copy = x;
            let carry = mont::add(&mut x, &copy);
            mont::reduce_once(&mut x, carry, &m);
        }
        assert_eq!(x, rr);
    }
    assert_eq!(mont::neg_inverse(P[0]), 1);
    assert_eq!(mont::neg_inverse(N[0]), 0xe88fdc45);
    assert_eq!(mul(&ONE, &ONE), ONE);
}

#[test]
fn recoding_gives_the_scalar_back() {
    let mut largest = N;
    largest[0] -= 1;
    for k in [[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], largest] {
        // Horner from the top, modulo n.
        let mut value = Scalar::ZERO;
        for &digit in digits(k).iter().rev() {
            assert!(digit == 0 || (digit % 2 != 0 && digit.unsigned_abs() < 8));
            let term = Scalar::from(u64::from(digit.unsigned_abs()));
            value = value.double() + if digit < 0 { -term } else { term };
        }
        let mut bytes = FieldBytes::default();
        for (i, byte) in bytes.iter_mut().rev().enumerate() {
            *byte = (k[i / 4] >> (8 * (i % 4))) as u8;
        }
        assert_eq!(value, Option::from(Scalar::from_repr(bytes)).unwrap());
    }
}
