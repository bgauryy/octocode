//! Safe, dependency-free RFC 8032 `Ed25519` signing and verification using `sha2::Sha512`.

mod field;
#[cfg(test)]
mod tests;

use sha2::{Digest, Sha512};

use field::{
    BX, BY, D, D2, GF0, GF1, I_SQRT, Point, add, inv25519, mul, neq25519, pack25519, par25519,
    pow2523, sel25519, sqr, sub, unpack25519,
};

const L: [i64; 32] = [
    0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10,
];

fn cswap(p: &mut Point, q: &mut Point, b: u8) {
    for i in 0..4 {
        sel25519(&mut p[i], &mut q[i], i64::from(b));
    }
}

fn point_add(acc: &mut Point, rhs: &Point) {
    let diff_prod = mul(&sub(&acc[1], &acc[0]), &sub(&rhs[1], &rhs[0]));
    let sum_prod = mul(&add(&acc[0], &acc[1]), &add(&rhs[0], &rhs[1]));
    let t_prod = mul(&mul(&acc[3], &rhs[3]), &D2);
    let z_prod = mul(&acc[2], &rhs[2]);
    let z_dbl = add(&z_prod, &z_prod);
    let term_e = sub(&sum_prod, &diff_prod);
    let term_f = sub(&z_dbl, &t_prod);
    let term_g = add(&z_dbl, &t_prod);
    let term_h = add(&sum_prod, &diff_prod);
    acc[0] = mul(&term_e, &term_f);
    acc[1] = mul(&term_h, &term_g);
    acc[2] = mul(&term_g, &term_f);
    acc[3] = mul(&term_e, &term_h);
}

fn scalarmult(q: &Point, s: &[u8; 32]) -> Point {
    let mut p = [GF0, GF1, GF1, GF0];
    let mut base = *q;
    for i in (0..=255).rev() {
        let b = (s[i >> 3] >> (i & 7)) & 1;
        cswap(&mut p, &mut base, b);
        point_add(&mut base, &p);
        let p_copy = p;
        point_add(&mut p, &p_copy);
        cswap(&mut p, &mut base, b);
    }
    p
}

fn scalarbase(s: &[u8; 32]) -> Point {
    let b = [BX, BY, GF1, mul(&BX, &BY)];
    scalarmult(&b, s)
}

fn pack_point(p: &Point) -> [u8; 32] {
    let zi = inv25519(&p[2]);
    let tx = mul(&p[0], &zi);
    let ty = mul(&p[1], &zi);
    let mut s = pack25519(&ty);
    s[31] ^= par25519(&tx) << 7;
    s
}

fn is_canonical_y(bytes: &[u8; 32]) -> bool {
    let mut y = *bytes;
    y[31] &= 0x7f;
    if y[31] < 0x7f {
        return true;
    }
    for i in (1..31).rev() {
        if y[i] < 0xff {
            return true;
        }
    }
    y[0] < 0xed
}

fn unpack_neg(encoded: &[u8; 32]) -> Option<Point> {
    if !is_canonical_y(encoded) {
        return None;
    }
    let y_coord = unpack25519(encoded);
    let z_coord = GF1;
    let num = sub(&sqr(&y_coord), &z_coord);
    let den = add(&mul(&sqr(&y_coord), &D), &z_coord);
    let den2 = sqr(&den);
    let den4 = sqr(&den2);
    let uv3 = mul(&num, &mul(&den2, &den));
    let uv7 = mul(&num, &mul(&den4, &mul(&den2, &den)));
    let mut x_coord = mul(&uv3, &pow2523(&uv7));

    if neq25519(&mul(&den, &sqr(&x_coord)), &num) {
        x_coord = mul(&x_coord, &I_SQRT);
    }
    if neq25519(&mul(&den, &sqr(&x_coord)), &num) {
        return None;
    }
    if par25519(&x_coord) == (encoded[31] >> 7) {
        x_coord = sub(&GF0, &x_coord);
    }
    if !neq25519(&x_coord, &GF0) && (encoded[31] >> 7) == 1 {
        return None;
    }
    let t_coord = mul(&x_coord, &y_coord);
    Some([x_coord, y_coord, z_coord, t_coord])
}

fn is_canonical_scalar(s: &[u8; 32]) -> bool {
    for i in (0..32).rev() {
        let limb = i64::from(s[i]);
        if limb < L[i] {
            return true;
        }
        if limb > L[i] {
            return false;
        }
    }
    false
}

#[expect(
    clippy::cast_sign_loss,
    reason = "limbs are masked to 0..=255 before converting to u8"
)]
fn mod_l(x: &mut [i64; 64]) -> [u8; 32] {
    for i in (32..=63).rev() {
        let mut carry = 0i64;
        for j in (i - 32)..(i - 12) {
            x[j] += carry - 16 * x[i] * L[j - (i - 32)];
            carry = (x[j] + 128) >> 8;
            x[j] -= carry << 8;
        }
        x[i - 12] += carry;
        x[i] = 0;
    }
    let mut carry = 0i64;
    for j in 0..32 {
        x[j] += carry - (x[31] >> 4) * L[j];
        carry = x[j] >> 8;
        x[j] &= 0xff;
    }
    for j in 0..32 {
        x[j] -= carry * L[j];
    }
    let mut r = [0u8; 32];
    for i in 0..32 {
        x[i + 1] += x[i] >> 8;
        r[i] = (x[i] & 0xff) as u8;
    }
    r
}

/// Derives the 32-byte `Ed25519` public key from a 32-byte private seed.
pub fn public_key_from_seed(seed: &[u8; 32]) -> [u8; 32] {
    let mut digest = [0u8; 64];
    digest.copy_from_slice(&Sha512::digest(seed));
    digest[0] &= 0xf8;
    digest[31] &= 0x7f;
    digest[31] |= 0x40;
    let mut scalar = [0u8; 32];
    scalar.copy_from_slice(&digest[..32]);
    pack_point(&scalarbase(&scalar))
}

/// Signs `message` using a 32-byte `Ed25519` private `seed`, returning the 64-byte signature.
pub fn sign(seed: &[u8; 32], message: &[u8]) -> [u8; 64] {
    let mut d = [0u8; 64];
    d.copy_from_slice(&Sha512::digest(seed));
    d[0] &= 0xf8;
    d[31] &= 0x7f;
    d[31] |= 0x40;

    let mut a_scalar = [0u8; 32];
    a_scalar.copy_from_slice(&d[..32]);
    let pub_key = pack_point(&scalarbase(&a_scalar));

    let mut r_hasher = Sha512::new();
    r_hasher.update(&d[32..64]);
    r_hasher.update(message);
    let r_hash = r_hasher.finalize();
    let mut r_wide = [0i64; 64];
    for (dst, src) in r_wide.iter_mut().zip(r_hash.iter()) {
        *dst = i64::from(*src);
    }
    let r_scalar = mod_l(&mut r_wide);
    let r_point = pack_point(&scalarbase(&r_scalar));

    let mut k_hasher = Sha512::new();
    k_hasher.update(r_point);
    k_hasher.update(pub_key);
    k_hasher.update(message);
    let k_hash = k_hasher.finalize();
    let mut h_wide = [0i64; 64];
    for (dst, src) in h_wide.iter_mut().zip(k_hash.iter()) {
        *dst = i64::from(*src);
    }
    let k_scalar = mod_l(&mut h_wide);

    let mut x = [0i64; 64];
    for (dst, src) in x.iter_mut().zip(r_scalar.iter()) {
        *dst = i64::from(*src);
    }
    for i in 0..32 {
        for j in 0..32 {
            x[i + j] += i64::from(k_scalar[i]) * i64::from(a_scalar[j]);
        }
    }
    let s_scalar = mod_l(&mut x);

    let mut sig = [0u8; 64];
    sig[..32].copy_from_slice(&r_point);
    sig[32..].copy_from_slice(&s_scalar);
    sig
}

/// Strictly verifies a 64-byte `Ed25519` `signature` over `message` against `public_key`.
pub fn verify(public_key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    let mut r_bytes = [0u8; 32];
    let mut s_bytes = [0u8; 32];
    r_bytes.copy_from_slice(&signature[..32]);
    s_bytes.copy_from_slice(&signature[32..]);

    if !is_canonical_scalar(&s_bytes) || !is_canonical_y(&r_bytes) {
        return false;
    }
    let Some(neg_a) = unpack_neg(public_key) else {
        return false;
    };

    let mut hasher = Sha512::new();
    hasher.update(r_bytes);
    hasher.update(public_key);
    hasher.update(message);
    let h_digest = hasher.finalize();
    let mut h_wide = [0i64; 64];
    for (dst, src) in h_wide.iter_mut().zip(h_digest.iter()) {
        *dst = i64::from(*src);
    }
    let k_scalar = mod_l(&mut h_wide);

    let mut p = scalarbase(&s_bytes);
    let q = scalarmult(&neg_a, &k_scalar);
    point_add(&mut p, &q);
    let check_r = pack_point(&p);

    let mut diff = 0u8;
    for i in 0..32 {
        diff |= check_r[i] ^ r_bytes[i];
    }
    diff == 0
}
