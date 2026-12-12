async function twice(n: number): Promise<number> { return n * 2; }
const n: number = await twice(21);
let total: number = 0;
for await (const v of [1, 2, Promise.resolve(3)]) { total += v; }
const s: string = "v" + n + "/" + total;
[s];