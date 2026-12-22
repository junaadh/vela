'use strict';
// A write to a property the object lacks goes to a proxy on its prototype chain, whose
// set trap gets the object written to as the receiver.
const out = [];
const trapping = new Proxy({}, { set(t, k, v, r) { out.push(['trap', k, v, r === q].join(' ')); return true; } });
const q = Object.create(trapping);
q.w = 1;
q.w = 2;
out.push(JSON.stringify(Object.keys(q)));
class Y { constructor(a) { this.a = a; } }
Object.setPrototypeOf(Y.prototype, trapping);
const y = new Y(3);
out.push(JSON.stringify(Object.keys(y)));
const plain = Object.create(new Proxy({}, {}));
plain.v = 4;
out.push(JSON.stringify(Object.keys(plain)), String(plain.v));
const refusing = Object.create(new Proxy({}, { set() { return false; } }));
try { refusing.z = 1; out.push('no error'); } catch (e) { out.push(e.constructor.name); }
module.exports = out.join('\n');
