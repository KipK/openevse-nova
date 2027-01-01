//! ECDSA verification on NIST P-384 (FIPS 186-5, 6.4.2).

use crate::{der, mont, Hash};

const WORDS: usize = 12;
const BYTES: usize = 48;
/// A number of 384 bits, least significant word first.
type Elem = [u32; WORDS];

// The curve's constants. "mont" marks a value multiplied by R = 2^384.
/// The prime of the field.
const P: Elem = [
    0xffffffff, 0, 0, 0xffffffff, 0xfffffffe, 0xffffffff, 0xffffffff, 0xffffffff, 0xffffffff,
    0xffffffff, 0xffffffff, 0xffffffff,
];
/// The order of the group.
const N: Elem = [
    0xccc52973, 0xecec196a, 0x48b0a77a, 0x581a0db2, 0xf4372ddf, 0xc7634d81, 0xffffffff, 0xffffffff,
    0xffffffff, 0xffffffff, 0xffffffff, 0xffffffff,
];
/// 1 (mont, mod p).
const ONE: Elem = [1, 0xffffffff, 0xffffffff, 0, 1, 0, 0, 0, 0, 0, 0, 0];
/// R^2 mod p and mod n: a product by it enters Montgomery form.
const RR_P: Elem = [1, 0xfffffffe, 0, 2, 0, 0xfffffffe, 0, 2, 1, 0, 0, 0];
const RR_N: Elem = [
    0x19b409a9, 0x2d319b24, 0xdf1aa419, 0xff3d81e5, 0xfcb82947, 0xbc3e483a, 0x4aab1cc5, 0xd40d4917,
    0x28266895, 0x3fb05b7a, 0x2b39bf21, 0x0c84ee01,
];
/// The b of y^2 = x^3 - 3x + b (mont).
const B: Elem = [
    0x9d412dcc, 0x08118871, 0x7a4c32ec, 0xf729add8, 0x1920022e, 0x77f2209b, 0x94938ae2, 0xe3374bee,
    0x1f022094, 0xb62b21f4, 0x604fbff9, 0xcd08114b,
];
/// The generator (mont).
const G: Point = Point {
    x: [
        0x49c0b528, 0x3dd07566, 0xa0d6ce38, 0x20e378e2, 0x541b4d6e, 0x879c3afc, 0x59a30eff,
        0x64548684, 0x614ede2b, 0x812ff723, 0x299e1513, 0x4d3aadc2,
    ],
    y: [
        0x4b03a4fe, 0x23043dad, 0x7bb4a9ac, 0xa1bfa8bf, 0x2e83b050, 0x8bade756, 0x68f4ffd9,
        0xc6c35219, 0x3969a840, 0xdd800226, 0x5a15c5e9, 0x2b78abc2,
    ],
    z: ONE,
};

fn is_zero(a: &Elem) -> bool {
    *a == [0; WORDS]
}

/// Montgomery product modulo n.
fn mul_n(a: &Elem, b: &Elem) -> Elem {
    let mut out = [0; WORDS];
    mont::mul(&mut out, a, b, &N, 0xe88fdc45);
    out
}

// Arithmetic modulo p. Out of line: each call site would otherwise copy the loops.
#[inline(never)]
fn mul(a: &Elem, b: &Elem) -> Elem {
    let mut out = [0; WORDS];
    mont::mul(&mut out, a, b, &P, 1);
    out
}

#[inline(never)]
fn add(a: &Elem, b: &Elem) -> Elem {
    let mut out = *a;
    let carry = mont::add(&mut out, b);
    mont::reduce_once(&mut out, carry, &P);
    out
}

#[inline(never)]
fn sub(a: &Elem, b: &Elem) -> Elem {
    let mut out = *a;
    if mont::sub(&mut out, b) {
        mont::add(&mut out, &P);
    }
    out
}

/// Jacobian coordinates (mont): the affine point is (x / z^2, y / z^3); z = 0 is infinity.
#[derive(Clone, Copy)]
struct Point {
    x: Elem,
    y: Elem,
    z: Elem,
}

const INFINITY: Point = Point {
    x: ONE,
    y: ONE,
    z: [0; WORDS],
};

/// 2p ("dbl-2001-b", for a = -3). Infinity stays infinity.
#[inline(never)]
fn double(p: &Point) -> Point {
    let delta = mul(&p.z, &p.z);
    let gamma = mul(&p.y, &p.y);
    let beta = mul(&p.x, &gamma);
    let t = mul(&sub(&p.x, &delta), &add(&p.x, &delta));
    let alpha = add(&add(&t, &t), &t);
    let beta2 = add(&beta, &beta);
    let beta4 = add(&beta2, &beta2);
    let x = sub(&mul(&alpha, &alpha), &add(&beta4, &beta4));
    let yz = add(&p.y, &p.z);
    let z = sub(&sub(&mul(&yz, &yz), &gamma), &delta);
    let gg = mul(&gamma, &gamma);
    let gg2 = add(&gg, &gg);
    let gg4 = add(&gg2, &gg2);
    let y = sub(&mul(&alpha, &sub(&beta4, &x)), &add(&gg4, &gg4));
    Point { x, y, z }
}

/// p + q, the cases where both are the same or opposite included.
#[inline(never)]
fn add_points(p: &Point, q: &Point) -> Point {
    if is_zero(&p.z) {
        return *q;
    }
    if is_zero(&q.z) {
        return *p;
    }
    let zz1 = mul(&p.z, &p.z);
    let zz2 = mul(&q.z, &q.z);
    let u1 = mul(&p.x, &zz2);
    let h = sub(&mul(&q.x, &zz1), &u1);
    let s1 = mul(&mul(&p.y, &q.z), &zz2);
    let r = sub(&mul(&mul(&q.y, &p.z), &zz1), &s1);
    if is_zero(&h) {
        return if is_zero(&r) { double(p) } else { INFINITY };
    }
    let hh = mul(&h, &h);
    let hhh = mul(&h, &hh);
    let v = mul(&u1, &hh);
    let x = sub(&sub(&mul(&r, &r), &hhh), &add(&v, &v));
    let y = sub(&mul(&r, &sub(&v, &x)), &mul(&s1, &hhh));
    let z = mul(&mul(&p.z, &q.z), &h);
    Point { x, y, z }
}

/// p, 3p, 5p, 7p.
fn odd_multiples(p: &Point) -> [Point; 4] {
    let twice = double(p);
    let mut table = [*p; 4];
    for i in 1..table.len() {
        table[i] = add_points(&table[i - 1], &twice);
    }
    table
}

/// Signed digits of `k` < n: zero or odd, -7 to 7, at least three zeros after each non-zero
/// one (width-4 NAF). It divides the additions of [`combine`] by two.
fn digits(mut k: Elem) -> [i8; 385] {
    let mut out = [0; 385];
    for digit in &mut out {
        if k[0] & 1 == 1 {
            let low = (k[0] & 15) as i8;
            *digit = if low < 8 { low } else { low - 16 };
            // k -= digit. n is far enough from 2^384 for the addition never to overflow.
            let mut magnitude = [0; WORDS];
            magnitude[0] = u32::from(digit.unsigned_abs());
            if *digit > 0 {
                mont::sub(&mut k, &magnitude);
            } else {
                mont::add(&mut k, &magnitude);
            }
        }
        for i in 0..WORDS {
            k[i] = k[i] >> 1 | k.get(i + 1).map_or(0, |next| next << 31);
        }
    }
    out
}

/// u1 * G + u2 * q, both scalars in one pass over the bits.
fn combine(u1: Elem, u2: Elem, q: &Point) -> Point {
    // Two arrays, not one of pairs: the compiler then builds each in place.
    let scalars = [digits(u1), digits(u2)];
    let tables = [odd_multiples(&G), odd_multiples(q)];
    let mut sum = INFINITY;
    for i in (0..385).rev() {
        sum = double(&sum);
        for (digits, table) in scalars.iter().zip(&tables) {
            let digit = digits[i];
            if digit != 0 {
                let mut term = table[usize::from(digit.unsigned_abs() / 2)];
                if digit < 0 {
                    term.y = sub(&[0; WORDS], &term.y);
                }
                sum = add_points(&sum, &term);
            }
        }
    }
    sum
}

/// s^-1 mod n (mont in and out) as s^(n - 2).
#[inline(never)]
fn invert_n(s: &Elem) -> Elem {
    let mut exponent = N;
    exponent[0] -= 2;
    // The top bit of n - 2 is one.
    let mut out = *s;
    for i in (0..383).rev() {
        out = mul_n(&out, &out);
        if exponent[i / 32] >> (i % 32) & 1 == 1 {
            out = mul_n(&out, s);
        }
    }
    out
}

/// The public key, if it is an uncompressed point of the curve.
fn public_point(key: &[u8]) -> Option<Point> {
    let (&[4], coordinates) = key.split_first_chunk::<1>()? else {
        return None;
    };
    if coordinates.len() != 2 * BYTES {
        return None;
    }
    let (mut x, mut y) = ([0; WORDS], [0; WORDS]);
    mont::load(&mut x, &coordinates[..BYTES]);
    mont::load(&mut y, &coordinates[BYTES..]);
    if !mont::less_than(&x, &P) || !mont::less_than(&y, &P) {
        return None;
    }
    let (x, y) = (mul(&x, &RR_P), mul(&y, &RR_P));
    let x3 = mul(&mul(&x, &x), &x);
    let three_x = add(&add(&x, &x), &x);
    (mul(&y, &y) == add(&sub(&x3, &three_x), &B)).then_some(Point { x, y, z: ONE })
}

/// r or s of a signature: from 1 to n - 1.
fn scalar(input: &mut &[u8]) -> Option<Elem> {
    let bytes = der::unsigned(input)?;
    if bytes.len() > BYTES {
        return None;
    }
    let mut out = [0; WORDS];
    mont::load(&mut out, bytes);
    (!is_zero(&out) && mont::less_than(&out, &N)).then_some(out)
}

/// The DER `Ecdsa-Sig-Value`: (r, s).
fn parse_signature(signature: &[u8]) -> Option<(Elem, Elem)> {
    let mut input = signature;
    let mut fields = der::read(&mut input, der::SEQUENCE)?;
    let r = scalar(&mut fields)?;
    let s = scalar(&mut fields)?;
    (input.is_empty() && fields.is_empty()).then_some((r, s))
}

fn verify_digest(key: &[u8], digest: &[u8], signature: &[u8]) -> bool {
    let (Some(q), Some((r, s))) = (public_point(key), parse_signature(signature)) else {
        return false;
    };
    // A shorter digest is a smaller number; of a longer one, the first 384 bits count.
    let mut h = [0; WORDS];
    mont::load(&mut h, digest.get(..BYTES).unwrap_or(digest));
    mont::reduce_once(&mut h, false, &N);
    // A product of a plain number by one in Montgomery form is plain.
    let w = invert_n(&mul_n(&s, &RR_N));
    let point = combine(mul_n(&h, &w), mul_n(&r, &w), &q);
    if is_zero(&point.z) {
        return false;
    }
    // x / z^2 mod n == r, without inverting z: r or r + n, when that is still below p.
    let zz = mul(&point.z, &point.z);
    let matches = |x: &Elem| mul(&mul(x, &RR_P), &zz) == point.x;
    if matches(&r) {
        return true;
    }
    let mut r_plus_n = r;
    !mont::add(&mut r_plus_n, &N) && mont::less_than(&r_plus_n, &P) && matches(&r_plus_n)
}

/// ECDSA P-384. `key` is the uncompressed point (97 bytes), `signature` the DER
/// `Ecdsa-Sig-Value`.
// Never inlined, as the two of `rsa.rs`: the caller's frame stays small when it calls another one.
#[inline(never)]
pub fn verify(hash: Hash, key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    verify_digest(key, hash.digest(message).as_bytes(), signature)
}

#[cfg(test)]
mod tests;
