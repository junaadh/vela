'use strict';
// One method call site whose receivers differ in shape, calling a function called before.
function read() { return this === undefined ? 'no this' : this.name; }
function count(a, b) { return arguments.length + ':' + a + ':' + b; }
const receivers = [];
for (let i = 0; i < 40; i++) {
  const receiver = { name: 'r' + i, read, count };
  receiver['own' + i] = i;
  receivers.push(receiver);
}
const call = (receiver) => receiver.read() + ' ' + receiver.count(1) + ' ' + receiver.count(1, 2, 3);
let all = '';
for (let round = 0; round < 3; round++) for (const receiver of receivers) all += call(receiver) + ';';
console.log(all.length, all.slice(0, 60), all.slice(-60));
// A getter gives the method, an inherited one, a proxy, and a class at the same site.
const inherited = Object.create(Object.create({ name: 'deep', read, count }));
const got = { name: 'got', get read() { return read; }, count };
console.log(call(inherited), '|', call(got), '|', call(new Proxy(receivers[3], {})));
class K { constructor() { this.name = 'k'; } }
for (const receiver of [{ name: 'n', read: K, count }, { read: 1 }, {}]) {
  try { call(receiver); } catch (error) { console.log(error.constructor.name, error.message.replace(/^.* is not a function$/, 'not a function')); }
}
// Recursion through such a site still ends in a RangeError with the method's frames.
const deep = [0, 1].map((i) => ({ ['k' + i]: i, down(other) { return other.down(this); } }));
try { deep[0].down(deep[1]); } catch (error) { console.log(error.constructor.name, error.message, /at [\w.]*down /.test(error.stack.split('\n')[1])); }
