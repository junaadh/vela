// Loop latches run as one instruction (`loop`, `loop.inc`): every kind of counter and
// limit must still loop as JavaScript does, `valueOf` calls and `continue` included.
const out = [];
let s = 0; for (let i = 0; i < 10; i++) s += i; out.push(s);
s = 0; for (let i = 0; i < 10; i += 3) s += i; out.push(s);
s = 0; for (let i = 0.5; i < 5; i++) s += i; out.push(s);
s = 0; for (let i = 2147483640; i < 2147483650; i++) s += 1; out.push(s);
s = ''; for (let i = '0'; i < 5; i++) s += typeof i; out.push(s);
s = ''; for (let i = '0'; i < '0111'; i += 1) s += i + ','; out.push(s);
s = 0; for (let i = 0n; i < 5n; i++) s += Number(i); out.push(s);
let calls = 0; const o = { valueOf() { calls++; return 2; } };
s = 0; for (let i = o; i < 6; i++) s++; out.push(s, calls);
s = 0; for (let i = 0; i < NaN; i++) s++; out.push(s);
s = 0; let n = { valueOf() { return 4; } }; for (let i = 0; i < n; i++) s++; out.push(s);
s = 0; for (let i = 0; i < 10; i++) { if (i % 2) continue; s += i; } out.push(s);
s = 0; for (let i = 0; i < 1e6; i++) s ^= i; out.push(s);
module.exports = out.join(' ');
