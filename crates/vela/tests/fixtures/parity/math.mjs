// `Math`: what each function does with every kind of argument, in which order it converts
// them, and the edges of `hypot` and `f16round`.
const lines = [];
const say = (...parts) => lines.push(parts.map(String).join(" "));
for (const k of Object.getOwnPropertyNames(Math)) if (typeof Math[k] === 'function') say(k, Math[k].length, Math[k].name, 'prototype' in Math[k]);
for (const k of ['max', 'min', 'hypot']) { const l = []; const o = (v) => ({ valueOf() { l.push(v); return v; } }); say(k, Math[k](NaN, o(2), o(3)), Math[k](Infinity, o(NaN), o(1)), Math[k](), Object.is(Math[k](-0), -0), Object.is(Math[k](0, -0), -0), Object.is(Math[k](-0, 0), -0), Math[k]('3', 2), Math[k](null, -1), Math[k](undefined, 1), l.join()); try { Math[k](1n, o(9)); } catch (e) { say(e.name, l.join()); } try { Math[k](NaN, Symbol()); } catch (e) { say(e.name, e.message); } }
const D = new Date(5000), out = []; for (const k of Object.getOwnPropertyNames(Math)) { const f = Math[k]; if (typeof f !== 'function' || k === 'random') continue; const l = []; const o = (v) => ({ valueOf() { l.push(v); return v; } }); const r = (g) => { try { const x = g(); return Object.is(x, -0) ? '-0' : String(x); } catch (e) { return e.name + ': ' + e.message; } }; if (k !== 'sumPrecise') out.push(k + ' ' + [r(() => f(D, D)), r(() => f(o(0.5), o(2))), l.join('+'), r(() => f('2', '3')), r(() => f([2], [3])), r(() => f(1n)), r(() => f(Symbol())), r(() => f()), r(() => f(null)), r(() => f(-0))].join(' | ')); }
say(out.sort().join('\n')); say(Object.getOwnPropertyNames(Math).join());
const vals = [0, 1, 1.5, 65504, 65520, 65519.99, 5.960464477539063e-8, 2.98e-8, 2.9802322387695312e-8, 2.9802322387695316e-8, 1.1, -1.1, NaN, Infinity, -Infinity, 1e-7, 0.1, 1 / 3, 2049, 2051]; if (Math.f16round) say(vals.map((v) => Math.f16round(v)).join());
say([[3, 4], [1, 1], [1e200, 1e200], [1e-200, 1e-200], [3, 4, 12], [0.1, 0.2, 0.3], [1, 2, 3, 4, 5, 6, 7], [-3], [NaN, Infinity], [1e308, 1e308]].map((a) => Math.hypot(...a)).join());
lines.join("\n");
