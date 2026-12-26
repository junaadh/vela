// Defaults of parameters that spread, or assign to a pattern. The expected output is Node's.
'use strict';
const show = (...values) => console.log(...values);
const arrow = (r, p = [...r, 3]) => p;
show(arrow([1]), arrow(new Set([1, 2])), arrow('ab'), arrow([1], 5), arrow.length);
function plain(r, p = Math.max(...r, 3), q = () => p) { return [p, q(), arguments.length]; }
show(plain([1, 7]), plain([1], undefined, () => 'given'), plain.length);
function* generator(r, p = [...r]) { yield p; yield* p; }
show([...generator(new Map([[1, 2]]))]);
const later = async (r, p = new Array(...r, 'x')) => { await null; p.push(r.length); return p; };
later([1, 2]).then((p) => show('async', p));
class Made {
  constructor(r, p = [...r, ...r]) { this.p = p; }
  method(r, p = [...this.p, ...r]) { return p; }
  static made(r, p = new Made(...r)) { return p.p; }
  set only(value) { show('set', value); }
}
show(new Made([1, 2]).p, new Made([1]).method([9]), Made.made([[4]]), Made.length);
let a, b;
const assigns = (r, p = ([a, b] = r), q = { ...r, a }) => [p, q];
show(assigns([1, 2]), a, b);
const nested = (r, p = [...r, ((x, y = [...x, 0]) => y)([...r])]) => p;
show(nested([1]));
const early = (p = [...q], q = []) => p;
try { early(); } catch (e) { show(e.name, e.message); }
try { arrow(5); } catch (e) { show(e.name); }
const same = (r, p = [...r]) => { var p; p.push('body'); return p; };
show(same([1]));
function sloppy(r, p = [...r]) { arguments[0] = 'changed'; return [r, p]; }
show(sloppy([1]));
