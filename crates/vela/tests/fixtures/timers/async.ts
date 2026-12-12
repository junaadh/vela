// Await across timers: an async function that sleeps on a promise a timer resolves.
const out: string[] = [];
const sleep = (ms: number): Promise<number> => new Promise((resolve) => setTimeout(() => resolve(ms), ms));
async function run(): Promise<void> {
  const first = await sleep(20);
  out.push("slept " + first);
  const all = await Promise.all([sleep(10), sleep(5)]);
  out.push("all " + all.join());
  setImmediate(() => out.push("immediate after await"));
  await null;
  out.push("after null");
}
run().then(() => out.push("done"));
out;
