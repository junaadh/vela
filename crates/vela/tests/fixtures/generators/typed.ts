function* scale(n: number, k: number) {
  let acc = 0;
  for (let i = 0; i < n; i++) {
    const sent: any = yield acc;
    acc = acc + i * k;
    if (sent !== undefined) k = sent;
  }
  return acc;
}
const out: unknown[] = [];
for (const v of scale(4, 2)) out.push(v);
const it = scale(5, 3);
out.push(it.next().value, it.next().value, it.next("x" as any).value, it.next().value, it.next(1.5).value, it.next().value);
const bad = scale(3, "z" as any);
out.push([...bad].join("/"));
function* strs(a: string) { let s = a; for (let i = 0; i < 3; i++) { s = s + i; yield s.length; } }
out.push([...strs("ab")].join("/"), [...strs(7 as any)].join("/"));
function* inner(x: number) { try { yield x + 1; yield x + 2; } finally { out.push("fin" + x); } }
function* outer2(n: number) { for (let i = 0; i < n; i++) yield* inner(i * 10); }
out.push([...outer2(2)].join("/"));
const g2 = outer2(3); g2.next(); out.push(String(g2.return(99).value));
out.join(",");