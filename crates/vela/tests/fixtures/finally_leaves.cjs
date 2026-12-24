// `break` and `continue` in a `finally` that a `return`, `break` or `continue` inside a
// `switch` or another loop runs: they are about the loops around the `try`.
const show = (name, run) => { const log = []; const out = (x) => log.push(x); let result; try { result = run(out); } catch (error) { result = error.message; } console.log(name, log.join(), result); };
function* two() { yield 1; yield 2; }
show('return in a switch, break', (out) => { for (let i = 0; i < 3; i++) { try { switch (i) { default: return 5; } } finally { out('f' + i); break; } } return 6; });
show('return in a loop, break', (out) => { for (let i = 0; i < 3; i++) { try { for (const x of two()) return x; } finally { out('f' + i); break; } } return 6; });
show('return in a loop, continue', (out) => { for (let i = 0; i < 3; i++) { try { for (const x of [1, 2]) return x; } finally { out('f' + i); if (i < 2) continue; } } return 6; });
show('break in a switch, continue', (out) => { for (let i = 0; i < 3; i++) { try { switch (i) { case 1: break; default: out('d'); } } finally { out('f' + i); continue; } } return 6; });
show('labelled', (out) => { outer: for (let i = 0; i < 3; i++) { for (const x of two()) { try { while (true) { if (x === 1) continue outer; return x; } } finally { out('f' + i + x); if (i === 1) break; } } out('after'); } return 6; });
show('nested', (out) => { for (let i = 0; i < 2; i++) { try { for (;;) { try { switch (1) { case 1: return 'r'; } } finally { out('a'); break; } } out('b'); return 's'; } finally { out('c'); if (i === 0) continue; } } return 6; });
show('throw in a switch, break', (out) => { for (let i = 0; i < 3; i++) { try { switch (i) { default: throw new Error('no'); } } finally { out('f' + i); break; } } return 6; });
