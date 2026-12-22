// Numbers from text and to text: parseInt, parseFloat, toString(radix), toFixed. Beyond 2^53
// parseInt is compared only for 10 and the powers of 2: V8's rounding of the other radixes
// depends on the processor.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.join(' ')) };
const v = ['42', ' 12px', '0x1F', '-0', '-0x10', '', 'z', '9007199254740993', '123456789012345678901234567890', '1'.repeat(40), '5'.repeat(310), String.fromCharCode(160) + '77', '1e3', '0b11', '+7', '-', 'Infinity', '9'.repeat(22), '0.00001'];
for (const s of v) console.log(JSON.stringify(s).slice(0, 30), Object.is(parseInt(s), -0) ? '-0' : parseInt(s), parseInt(s, 16), parseInt(s, 2), parseInt(s, 32), parseInt(s, 4), parseFloat(s));
let seed = 7; const rnd = (n) => (seed = (seed * 1103515245 + 12345) % 2147483648) % n; let h = 0;
for (let i = 0; i < 600; i++) { const radix = [2, 4, 8, 10, 16, 32][rnd(6)]; let t = ''; const len = 1 + rnd(70); for (let j = 0; j < len; j++) t += rnd(radix).toString(radix); const n = parseInt(t, radix); h = (h * 31 + [...String(n)].reduce((a, c) => a + c.charCodeAt(0), 0)) % 1e9; if (i < 400) console.log(radix, t, n); } console.log(h);
for (const a of [[1.5], [null], [undefined], [true], [{ toString: () => '8' }], [12, 1], [12, 37], [12, '16'], [12, { valueOf: () => 8 }], [12, 2 ** 32 + 8], [1e21], [1e-7], [-0], [5n], ['12', NaN], [[7, 8]]]) { console.log(String(parseInt(...a)), String(parseFloat(a[0]))); } try { parseInt(Symbol()); } catch (e) { console.log(e.name); }
const log = []; parseInt({ toString() { log.push('s'); return '1'; } }, { valueOf() { log.push('r'); return 10; } }); console.log(log.join());
for (const n of [0, -0, 1, 255, -255, 0.1, 1e21, 1e-7, 123.456, NaN, Infinity, 2 ** 53, 0.5, 1 / 3]) for (const r of [undefined, 10, 2, 16, 36, 3, '8']) console.log(n.toString(r)); for (const r of [1, 37, null, NaN]) try { console.log((5).toString(r)); } catch (e) { console.log(e.name); } try { Number.prototype.toString.call('x'); } catch (e) { console.log(e.name); } console.log(Number.prototype.toString.call(new Number(5)), (25).toString.call(7, 2));
for (const [n, d] of [[1.005, 2], [1e21, 2], [-1.5, 0], [0, 2], [2.345, 2], [1.45, 1], [123.456, 0], [NaN, 2], [-0, 1], [0.000001, 7]]) console.log(n.toFixed(d), n.toPrecision(d + 1), n.toExponential(d));}
{
const console = { log: (...parts) => lines.push(parts.join(' ')) };
const crypto = require('crypto'); const h = crypto.createHash('sha1'); const buf = new DataView(new ArrayBuffer(8)); let seed = 5; const next = () => { seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5; return seed >>> 0; }; const lim = 150; const out = [];
const emit = (...p) => { const t = p.join(' '); h.update(t + '\n'); if (out.length < lim) out.push(t); };
for (let i = 0; i < 4000; i++) { let n; switch (next() % 6) { case 0: buf.setUint32(0, next()); buf.setUint32(4, next()); n = buf.getFloat64(0); break; case 1: n = (next() % 200000 - 100000) / 1000; break; case 2: n = next() / 4294967296; break; case 3: n = (next() - 2 ** 31) * 2 ** (next() % 40 - 20); break; case 4: n = (next() % 2001 - 1000) / 8; break; default: n = next() * next() * (next() % 1000); }
  const d = next() % 24; const r = 2 + next() % 35, p = [2, 4, 8, 10, 16, 32][next() % 6]; emit('F', n, d, n.toFixed(d)); emit('R', n, r, n.toString(r)); emit('P', parseInt(n.toString(p), p), parseFloat(n.toFixed(d)), parseFloat(String(n)), parseInt(n), parseInt(n, p), Object.is(parseInt(n), -0));
  let t = ''; const len = next() % 40; for (let j = 0; j < len; j++) t += (next() % p).toString(p); emit('I', t, p, parseInt(t, p), parseInt(t)); t = ''; for (let j = next() % 12; j > 0; j--) t += '0123456789.eE+-xIn '[next() % 19]; emit('T', t, parseFloat(t), parseInt(t), parseInt(t, p)); }
console.log(out.join('\n')); console.log(h.digest('hex'));
}
module.exports = lines.join('\n').trimEnd();
