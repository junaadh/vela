// Async generators in typed code: annotated parameters and locals in their bodies.
// Expected: Node 26's log (tests/async.rs).
const log: string[] = [];
async function* evens(n: number): AsyncGenerator<number> {
  for (let i: number = 0; i < n; i++) {
    const doubled: number = i * 2;
    await null;
    yield doubled;
  }
}
async function* labelled(prefix: string, source: AsyncIterable<number>): AsyncGenerator<string> {
  let count: number = 0;
  for await (const value of source) {
    count = count + 1;
    yield prefix + value + "/" + count;
  }
  return count;
}
async function main(): Promise<void> {
  let sum: number = 0;
  for await (const x of evens(5)) {
    sum += x;
  }
  log.push("sum " + sum);
  const it = labelled("v", evens(3));
  let step = await it.next();
  while (!step.done) {
    log.push(String(step.value));
    step = await it.next();
  }
  log.push("returned " + step.value);
}
main();
log;
