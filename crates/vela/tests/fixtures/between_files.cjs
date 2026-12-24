'use strict';
// Calls between files: what a call in one file does is the same when the function is another's.
const vm = require('node:vm');
const far = require('./between_files/far.cjs');
const log = [];
const where = (stack) => stack.replaceAll(__dirname, '.').split('\n').filter((line) => !/node:|^\s+at Module|Object\.<anon/.test(line));

console.log(where(far.stack()));
console.log(where(far.late()()()));
console.log(where(far.calls(function here() { return far.calls(() => far.stack()); })));
try { far.calls(() => far.throws('over')); } catch (error) { console.log(error instanceof RangeError, where(error.stack)); }

console.log(far.guards(() => far.throws('one'), log), far.guards(() => 5, log));
try { far.passes(() => far.passes(() => far.throws('two'), log), log); } catch (error) { log.push('out ' + error.message); }
const unwound = () => { for (const x of [1, 2, 3]) { try { far.calls(() => { if (x === 2) far.throws('at ' + x); log.push(x); }); } catch (e) { log.push(e.message); continue; } finally { log.push('f' + x); } } return log.length; };
console.log(unwound(), log);

const seen = [];
for (const x of far.count(5, (i) => { seen.push(i); return i * i; })) if (x === 4) break;
const running = far.count(3, (i) => (i === 1 ? far.throws('in a generator') : i));
running.next();
try { running.next(); } catch (error) { seen.push(error.message, running.next().done); }
console.log(seen, [...far.count(3, (i) => [...far.count(i, (j) => j)].length)]);

class Mine extends far.Base { constructor(n) { super(n + 1); } over(by) { return super.over(by) + 1; } }
console.log(new Mine(4).twice, Mine.make(1).n, new far.Base(3).twice, Reflect.construct(far.Base, [7], Mine) instanceof Mine);
console.log(['far-one', 'far-' + 'two', ['shared', 'text'].join(' '), 'x'].map(far.pick), far.pick === require('./between_files/far.cjs').pick);
console.log([3, 1, 2].sort((a, b) => far.calls((x, y) => x - y, a, b)), 'a-b'.replace(/[ab]/g, (m) => far.calls((s) => s.toUpperCase(), m)));
console.log(far.sloppy(Object.freeze({ x: 0 })), String({ toString: () => far.calls(() => 'text') }), JSON.stringify({ toJSON: () => far.pick('far-two') }));

let depth = 0;
const dive = (n) => { depth = n; return far.down(dive, n); };
try { dive(0); } catch (error) { console.log(error instanceof RangeError, error.message, depth > 1000); }
globalThis.shared = far;
console.log((0, eval)('shared.calls((x) => x + 1, 1)'), new Function('far', 'return far.calls(() => far.pick("far-one"))')(far));

(async () => {
    const steps = [];
    const other = Promise.resolve().then(() => steps.push('a')).then(() => steps.push('b')).then(() => steps.push('c')).then(() => steps.push('d'));
    steps.push(await far.wait(async (x = 1) => { steps.push('in ' + x); return x + 1; }));
    try { await far.wait(() => far.throws('awaited')); } catch (error) { steps.push(error.message, where(error.stack).length); }
    for await (const x of far.each([1, Promise.resolve(2)])) steps.push(x);
    await other;
    console.log(steps);
    try { await far.wait(async () => { await null; far.throws('after'); }); } catch (error) { console.log(where(error.stack)); }

    globalThis.place = 'main';
    const context = vm.createContext({ far, out: [], place: 'context' });
    vm.runInContext('out.push(far.calls(() => place)); try { far.throws("realm"); } catch (e) { out.push(e.message, place); } var tell = () => place', context);
    console.log(context.out.join(), far.calls(context.tell), far.calls(() => place), [1].map(context.tell)[0], place);
})();
