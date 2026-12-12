//! Three independent checks of π: BigInt series in TypeScript against Størmer's formula
//! in Rust, Simpson integration's order of convergence over typed arrays sampled on Rust
//! worker threads, and the rounding of the exact digits to `Math.PI`. A Rust class keeps
//! the ledger of claims.

use std::convert::Infallible;
use vela::prelude::*;
use vela::{Options, Rt, Value};

const SOURCE: &str = include_str!("../../../examples/pi.ts");
const EXPECTED: &str = "\
✓ 1. Machin = Størmer to 60 digits: 3.141592653589793238462643383279502884197169399375105820974944
✓ 2. Simpson converges at order 6: 5.998, 6.000, 5.999
✓ 3. the BigInt value rounds to Math.PI: 3.141592653589793
3/3 claims hold ∎";

/// atan(1/x) · one, by its Taylor series.
fn atan_inverse(x: u32, one: &BigInt) -> BigInt {
    let x = BigInt::from(x);
    let x_squared = &x * &x;
    let zero = BigInt::from(0);
    let mut power = one / &x;
    let mut sum = power.clone();
    let mut k = 1u32;
    while power != zero {
        power /= &x_squared;
        let term = &power / BigInt::from(2 * k + 1);
        if k % 2 == 0 {
            sum += term;
        } else {
            sum -= term;
        }
        k += 1;
    }
    sum
}

/// ⌊π · 10^digits⌋ by Størmer's formula:
/// π/4 = 44·atan(1/57) + 7·atan(1/239) − 12·atan(1/682) + 24·atan(1/12943).
fn stormer(digits: u32) -> BigInt {
    const GUARD: u32 = 10;
    let one = BigInt::from(10).pow(digits + GUARD);
    let quarter = BigInt::from(44) * atan_inverse(57, &one)
        + BigInt::from(7) * atan_inverse(239, &one)
        - BigInt::from(12) * atan_inverse(682, &one)
        + BigInt::from(24) * atan_inverse(12943, &one);
    quarter * BigInt::from(4) / BigInt::from(10).pow(GUARD)
}

/// ⌊π · 10^digits⌋ from Størmer's formula, computed on a worker thread.
#[vela::function]
fn stormer_digits(digits: u32, resolver: Resolver<BigInt>) {
    resolver.spawn_blocking(move || Ok::<_, Infallible>(stormer(digits)));
}

/// 4 / (1 + x²) at the intervals + 1 points of [0, 1], sampled on a worker thread.
#[vela::function]
fn simpson_samples(intervals: u32, resolver: Resolver<Typed<f64>>) {
    resolver.spawn_blocking(move || {
        let step = 1.0 / f64::from(intervals);
        let samples = (0..=intervals).map(|i| {
            let x = f64::from(i) * step;
            4.0 / (1.0 + x * x)
        });
        Ok::<_, Infallible>(Typed(samples.collect()))
    });
}

/// Multiplies samples by Simpson's weights, 1, 4, 2, 4, ..., 2, 4, 1, in place.
#[vela::function]
fn apply_simpson_weights(samples: &mut [f64]) {
    let last = samples.len().saturating_sub(1);
    for (i, sample) in samples.iter_mut().enumerate() {
        let weight = match i {
            0 => 1.0,
            _ if i == last => 1.0,
            _ if i % 2 == 1 => 4.0,
            _ => 2.0,
        };
        *sample *= weight;
    }
}

/// A claim the program checked, and what it saw.
#[vela::object]
struct Claim {
    statement: String,
    holds: bool,
    evidence: String,
}

/// The claims, in the order they were checked.
#[vela::class]
struct Ledger {
    claims: Vec<Claim>,
}

#[vela::methods]
impl Ledger {
    #[vela(constructor)]
    pub fn new() -> Ledger {
        Ledger { claims: Vec::new() }
    }

    /// Records a claim; its number.
    pub fn record(&mut self, claim: Claim) -> u32 {
        self.claims.push(claim);
        self.claims.len() as u32
    }

    /// Whether every claim holds.
    #[vela(getter)]
    pub fn proven(&self) -> bool {
        self.claims.iter().all(|claim| claim.holds)
    }

    /// One line per claim, then the verdict.
    pub fn report(&self) -> String {
        let mut lines: Vec<String> = self
            .claims
            .iter()
            .enumerate()
            .map(|(i, claim)| {
                let mark = if claim.holds { "✓" } else { "✗" };
                format!("{mark} {}. {}: {}", i + 1, claim.statement, claim.evidence)
            })
            .collect();
        let held = self.claims.iter().filter(|claim| claim.holds).count();
        let verdict = if self.proven() { "∎" } else { "not proven" };
        lines.push(format!(
            "{held}/{} claims hold {verdict}",
            self.claims.len()
        ));
        lines.join("\n")
    }
}

fn run(use_type_evidence: bool) -> Result<Value, vela::Error> {
    let mut rt = Rt::new();
    rt.set_options(Options { use_type_evidence });
    rt.module("proof")
        .functions(vela::functions![
            stormer_digits,
            simpson_samples,
            apply_simpson_weights
        ])?
        .class::<Ledger>()?;
    rt.run_source("examples/pi.ts", SOURCE)
}

fn main() -> Result<(), vela::Error> {
    let typed = run(true)?;
    let generic = run(false)?;
    assert_eq!(typed, generic);
    let Value::String(report) = &typed else {
        return Err(format!("unexpected result: {typed:?}").into());
    };
    let report = String::from_utf16_lossy(report);
    println!("{report}");
    assert_eq!(report, EXPECTED);
    Ok(())
}
