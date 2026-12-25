// Comparisons with a constant the instruction holds, and constants a loop has made before it.
const values = [0, -0, 1, 1.5, -1, 64, 64.5, 65, 65.5, 66, 255, 256, 257, 32767, 32768, 65535, 65535.5, 65536, 65536.5, 65537,
  -32768, -32769, -65536, -65537, 8388352, 8388608, 2147483647, -2147483648, 1e21, -1e21, Infinity, -Infinity, NaN];

function each(value) {
  let out = '';
  // Numbers from here on: `+` on what is one.
  const n = value * 1;
  if (n < 65) out += 'a'; if (n <= 65) out += 'b'; if (n > 65) out += 'c'; if (n >= 65) out += 'd';
  if (65 < n) out += 'e'; if (65 <= n) out += 'f'; if (65 > n) out += 'g'; if (65 >= n) out += 'h';
  if (!(n < 65)) out += 'i'; if (!(n <= 65)) out += 'j'; if (!(n > 65)) out += 'k'; if (!(n >= 65)) out += 'l';
  if (n < 65536) out += 'm'; if (n >= 65536) out += 'n'; if (n > 65536) out += 'o'; if (65536 <= n) out += 'p';
  if (n < -65536) out += 'q'; if (n >= -65536) out += 'r'; if (n < 65535) out += 's'; if (n >= 65537) out += 't';
  if (n < 0) out += 'u'; if (n >= -0) out += 'v'; if (n > 8388352) out += 'w'; if (n < 8388608) out += 'x';
  if (n < 1.5) out += 'y'; if (n <= -32768) out += 'z';
  return out;
}
for (const value of values) console.log(Object.is(value, -0) ? '-0' : value, each(value));

/** @param {number} n */
function typed(n) {
  const letter = n >= 65 && n <= 90 || n >= 97 && n <= 122;
  return letter ? 'letter' : n >= 48 && n <= 57 ? 'digit' : n > 127 ? n >= 65536 ? 'far' : 'high' : !(n < 32) ? 'other' : 'control';
}
for (const value of values) console.log(typed(value));

// Not numbers: as `<` converts them, once and in order.
const said = [];
const object = { valueOf() { said.push('valueOf'); return 70; } };
for (const value of ['70', '7', object, 70n, true, null, undefined, 'x', [66]]) {
  for (let i = 0; i < 2; i++) said.push(value < 65, value <= 65, value > 65, value >= 65, 65 < value, 65 >= value, value >= 65536);
}
console.log(said.join());
try { for (;;) if (Symbol() < 65) break; } catch (error) { console.log(error.message); }

// A loop with more constants than it is worth making before it.
function scan(text) {
  const out = [];
  let at = 0;
  while (true) {
    if (at >= text.length) return out;
    const unit = text.charCodeAt(at++);
    switch (unit) {
      case 32: continue;
      case 43: if (text.charCodeAt(at) === 43) { at += 1; out.push('++'); continue; } out.push('plus'); break;
      case 45: out.push(-0, 0, 100000); break;
      case 46: out.push(0, -0, 100000); break;
      case 47: out.push(null, undefined, true, false); break;
      case 48: { let sum = 0; for (let i = 0; i < 5; i++) { sum += 100000; if (i > 2) sum += 0.5; } out.push(sum); break; }
      case 49: out.push(true, false, undefined, null); break;
      case 50: out.push('text', '', 1e10, 1e10); break;
      case 51: try { throw 'thrown'; } catch (error) { out.push(error, 'caught', 200000); } break;
      case 52: return [out.length, 'end', 300000];
      case 53: { const made = []; for (const x of [1, 2]) made.push(() => x + 100000, 100000); out.push(made[0](), made[3]); break; }
      default: out.push('default', 400000, unit > 100 ? 'big' : 'small');
    }
  }
}
for (const text of ['', '+ ++', '-.', '/1', '0 0', '23', 'az~', '5', '0123454', '+-./012355a']) {
  console.log(scan(text).map((value) => Object.is(value, -0) ? '-0' : String(value)).join());
}

// The same constant for values that change apart.
function apart(n) {
  let a = 0, b = 0, c = '', d = '';
  for (let i = 0; i < n; i++) {
    let x = 100000, y = 100000, s = 'long enough', t = 'long enough';
    x += i; y -= i; s += i; if (i % 2) t = s;
    a += x; b += y; c = s; d = t;
  }
  return [a, b, c, d];
}
console.log(apart(3), apart(4));

// Up to a constant: the loop's own test.
let turns = 0;
for (let i = 0; i < 1000; i++) turns++;
for (let i = 0; i <= 1000; i++) turns++;
for (let i = 1000; i > 0; i--) turns++;
for (let i = 0; i < 65536; i += 256) turns++;
for (let i = 70000; i >= 65536; i -= 1000) turns++;
for (let i = NaN; i < 10; i++) turns++;
for (let i = NaN; !(i < 10); i++) if (turns++ > 5000) break;
console.log(turns);
