import { applySimpsonWeights, Ledger, simpsonSamples, stormerDigits } from "proof";

// Three independent checks of π, each recorded as a claim in a Rust ledger.
//
// 1. Machin's formula, π = 16·atan(1/5) − 4·atan(1/239), evaluated here in exact
//    fixed-point BigInt arithmetic, agrees to 60 digits with Størmer's four-term formula,
//    π/4 = 44·atan(1/57) + 7·atan(1/239) − 12·atan(1/682) + 24·atan(1/12943), which
//    Rust evaluates on a worker thread.
// 2. Composite Simpson integration of 4 / (1 + x²) on [0, 1] converges at order 6, not
//    the textbook 4: the integrand's third derivative vanishes at both endpoints, so the
//    leading error term cancels and halving the step divides the error by 2⁶ = 64.
// 3. The 60-digit value, cut to 16 significant digits, is the double `Math.PI`.

const DIGITS = 60;
const GUARD = 10; // extra digits that absorb the series' truncation errors

/** atan(1/x) · one, by its Taylor series: Σ (−1)ᵏ / ((2k + 1) · x^(2k+1)). */
function atanInverse(x: bigint, one: bigint): bigint {
  const xSquared = x * x;
  let power = one / x;
  let sum = power;
  for (let k = 1n; power !== 0n; k++) {
    power /= xSquared;
    const term = power / (2n * k + 1n);
    sum += k % 2n === 0n ? term : -term;
  }
  return sum;
}

/** ⌊π · 10^digits⌋ by Machin's formula. */
async function machinDigits(digits: number): Promise<bigint> {
  const one = 10n ** BigInt(digits + GUARD);
  const pi = 16n * atanInverse(5n, one) - 4n * atanInverse(239n, one);
  return pi / 10n ** BigInt(GUARD);
}

interface Estimate {
  intervals: number;
  value: number;
  error: number;
}

/** Simpson estimates for intervals, 2·intervals, ...: one per round, as Rust samples them. */
async function* refine(intervals: number, rounds: number): AsyncGenerator<Estimate> {
  for (let round = 0; round < rounds; round++, intervals *= 2) {
    const samples: Float64Array = await simpsonSamples(intervals); // a worker thread's Float64Array
    applySimpsonWeights(samples); // 1, 4, 2, 4, ..., 4, 1, in place through a Rust &mut [f64]
    let sum = 0;
    for (const sample of samples) {
      sum += sample;
    }
    const value = sum / (3 * intervals);
    yield { intervals, value, error: Math.abs(value - Math.PI) };
  }
}

async function collect<T>(items: AsyncIterable<T>): Promise<T[]> {
  const out: T[] = [];
  for await (const item of items) {
    out.push(item);
  }
  return out;
}

const digitsText = (pi: bigint): string => {
  const text = pi.toString();
  return `${text[0]}.${text.slice(1)}`;
};

// Both Rust jobs run on the worker pool at once, while the BigInt series runs here.
const [machin, stormer, estimates] = await Promise.all([
  machinDigits(DIGITS),
  stormerDigits(DIGITS),
  collect(refine(8, 4)),
]);

const ledger = new Ledger();

ledger.record({
  statement: `Machin = Størmer to ${DIGITS} digits`,
  holds: machin === stormer,
  evidence: digitsText(machin),
});

const orders = estimates.slice(1).map((estimate, i) => Math.log2(estimates[i].error / estimate.error));
ledger.record({
  statement: "Simpson converges at order 6",
  holds: orders.every((order) => Math.abs(order - 6) < 0.05),
  evidence: orders.map((order) => order.toFixed(3)).join(", "),
});

const rounded = Number(machin / 10n ** BigInt(DIGITS - 15)) / 1e15;
ledger.record({
  statement: "the BigInt value rounds to Math.PI",
  holds: rounded === Math.PI,
  evidence: `${rounded}`,
});

ledger.report();
