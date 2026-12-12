// Typed copies of async bodies: annotated parameters, and calls that break the
// annotations and continue in the generic copy.
const out: string[] = [];
async function sum(n: number): Promise<number> {
  let total = 0;
  for (let i = 0; i < n; i++) {
    total += await i;
  }
  return total;
}
async function twice(x: number): Promise<number> {
  const y = await x;
  return y * 2;
}
sum(50).then((v) => out.push("sum " + v));
twice(21).then((v) => out.push("twice " + v));
twice("x" as unknown as number).then((v) => out.push("twice-x " + v));
out;
