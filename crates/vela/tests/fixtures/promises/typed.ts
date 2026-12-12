// Typed code around promises: the handlers' parameters are typed, the values are not
// always what the types say.
const log: string[] = [];
function double(n: number): number { return n * 2; }
const chain = (start: number): Promise<number> => Promise.resolve(start).then(double).then((n: number) => n + 1);
chain(5).then((n: number) => log.push("chain " + n));
chain("x" as any).then((n: number) => log.push("chain-x " + n));
async_like().then((s: string) => log.push(s));
function async_like(): Promise<string> {
  return new Promise<string>((resolve) => queueMicrotask(() => resolve("micro")));
}
let total = 0;
const all: Promise<number>[] = [];
for (let i = 0; i < 50; i++) all.push(new Promise<number>((r) => r(i)));
Promise.all(all).then((vs: number[]) => { for (const v of vs) total += v; log.push("sum " + total); });
log;
