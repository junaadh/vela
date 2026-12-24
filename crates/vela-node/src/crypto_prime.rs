//! The big number work of `checkPrime`, `generatePrime` and Diffie-Hellman, on the integers of
//! the `rsa` crate.

use rand::RngCore;
use rsa::BigUint;

fn zero() -> BigUint {
    BigUint::from(0u32)
}

/// `base ^ exponent mod modulus`; nothing for a modulus of zero.
pub(crate) fn mod_pow(base: &[u8], exponent: &[u8], modulus: &[u8]) -> Option<Vec<u8>> {
    let modulus = BigUint::from_bytes_be(modulus);
    if modulus == zero() {
        return None;
    }
    let base = BigUint::from_bytes_be(base);
    Some(base.modpow(&BigUint::from_bytes_be(exponent), &modulus).to_bytes_be())
}

const SMALL: [u32; 53] = [
    3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97,
    101, 103, 107, 109, 113, 127, 131, 137, 139, 149, 151, 157, 163, 167, 173, 179, 181, 191, 193,
    197, 199, 211, 223, 227, 229, 233, 239, 241, 251,
];

/// Miller-Rabin with random bases, after division by the small primes.
fn probably_prime(n: &BigUint, rounds: u32, rng: &mut impl RngCore) -> bool {
    let one = BigUint::from(1u32);
    let two = BigUint::from(2u32);
    if *n < two {
        return false;
    }
    if *n == two {
        return true;
    }
    if n % &two == zero() {
        return false;
    }
    for p in SMALL {
        let p = BigUint::from(p);
        if *n == p {
            return true;
        }
        if n % &p == zero() {
            return false;
        }
    }
    let less = n - &one;
    let mut odd = less.clone();
    let mut twos = 0;
    while &odd % &two == zero() {
        odd = &odd / &two;
        twos += 1;
    }
    let mut bytes = vec![0; n.bits().div_ceil(8) + 8];
    (0..rounds).all(|_| {
        rng.fill_bytes(&mut bytes);
        // A base in [2, n - 2].
        let base = BigUint::from_bytes_be(&bytes) % (n - &BigUint::from(3u32)) + &two;
        let mut x = base.modpow(&odd, n);
        if x == one || x == less {
            return true;
        }
        (1..twos).any(|_| {
            x = (&x * &x) % n;
            x == less
        })
    })
}

/// Rounds for a caller's `checks`: never fewer than 64, so that 0 means a safe default.
fn rounds(checks: u32) -> u32 {
    checks.clamp(64, 256)
}

pub(crate) fn is_prime(candidate: &[u8], checks: u32) -> bool {
    probably_prime(&BigUint::from_bytes_be(candidate), rounds(checks), &mut rand::thread_rng())
}

/// The odd primes below `limit`.
fn sieve_primes(limit: usize) -> Vec<u32> {
    let mut composite = vec![false; limit];
    let mut primes = Vec::new();
    for n in (3..limit).step_by(2) {
        if !composite[n] {
            primes.push(n as u32);
            for multiple in (n * n..limit).step_by(2 * n) {
                composite[multiple] = true;
            }
        }
    }
    primes
}

fn low(n: BigUint) -> u64 {
    n.to_bytes_be().iter().fold(0, |value, &byte| (value << 8) | u64::from(byte))
}

/// A prime of `bits` bits, as `BN_generate_prime_ex` chooses one: `safe` when `(p - 1) / 2` is
/// prime too; with `add`, one with `p % add == rem`. Empty `add` or `rem` are none.
pub(crate) fn generate(bits: usize, safe: bool, add: &[u8], rem: &[u8]) -> Vec<u8> {
    let mut rng = rand::thread_rng();
    let add = Some(BigUint::from_bytes_be(add)).filter(|add| *add != zero());
    // Without `add`, the candidates are the odd numbers, or those `3 mod 4` for a safe prime.
    let step = add.clone().unwrap_or_else(|| BigUint::from(if safe { 4u32 } else { 2u32 }));
    let rem = if add.is_none() || rem.is_empty() {
        BigUint::from(if safe { 3u32 } else { 1u32 })
    } else {
        BigUint::from_bytes_be(rem)
    };
    // Only primes below every candidate and its half: a multiple of one is then composite.
    let primes = sieve_primes(1 << bits.saturating_sub(2).min(16));
    let steps: Vec<u64> = primes.iter().map(|&p| low(&step % &BigUint::from(p))).collect();
    let size = bits.div_ceil(8);
    let excess = size * 8 - bits;
    let mut bytes = vec![0u8; size];
    // Bit `i` counted from the least significant one.
    let set = |bytes: &mut [u8], i: usize| bytes[size - 1 - i / 8] |= 1 << (i % 8);
    loop {
        rng.fill_bytes(&mut bytes);
        bytes[0] &= 0xff >> excess;
        set(&mut bytes, bits - 1);
        if add.is_none() {
            set(&mut bytes, bits - 2);
        }
        let random = BigUint::from_bytes_be(&bytes);
        let start = &random - (&random % &step) + &rem;
        let residues: Vec<u64> = primes.iter().map(|&p| low(&start % &BigUint::from(p))).collect();
        // The candidates `start + k * step`, those with a small factor passed over unmade.
        for k in 0..0x4000u64 {
            let divisible = primes.iter().zip(&residues).zip(&steps).any(|((&p, &residue), &stride)| {
                let left = (residue + k * stride) % u64::from(p);
                left == 0 || (safe && left == 1)
            });
            if divisible {
                continue;
            }
            let n = &start + &step * &BigUint::from(k);
            if n.bits() != bits {
                // Past the size asked for, or still below it: start again elsewhere.
                if n.bits() > bits {
                    break;
                }
                continue;
            }
            let half = &n / &BigUint::from(2u32);
            // One round each first: nearly every candidate falls to it.
            if !probably_prime(&n, 1, &mut rng) || (safe && !probably_prime(&half, 1, &mut rng)) {
                continue;
            }
            if probably_prime(&n, rounds(0), &mut rng) && (!safe || probably_prime(&half, rounds(0), &mut rng)) {
                return n.to_bytes_be();
            }
        }
    }
}
