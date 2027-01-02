const ah = require('async_hooks'), fs = require('fs'), net = require('net'), http = require('http');
const names = new Map(), out = [];
const say = (...a) => out.push(a.join(' '));
const n = (id) => names.get(id) ?? id;
let k = 0;
ah.createHook({ init(id, type, trigger, r) { names.set(id, type + '#' + ++k); say('init', n(id), 'by', n(trigger)); }, before(id) { say('before', n(id), n(ah.executionAsyncId()), n(ah.triggerAsyncId())); }, after(id) { say('after', n(id), n(ah.executionAsyncId())); } }).enable();
const r = new ah.AsyncResource('MINE');
r.runInAsyncScope(() => { say(n(ah.executionAsyncId()), n(ah.triggerAsyncId()), ah.executionAsyncResource() === r); const q = new ah.AsyncResource('INNER', { triggerAsyncId: 7 }); q.runInAsyncScope(() => say(n(ah.executionAsyncId()), ah.triggerAsyncId(), ah.executionAsyncResource() === q)); say(n(ah.executionAsyncId())); });
process.on('uncaughtException', (e) => { say('uncaught', e.message, n(ah.executionAsyncId())); });
fs.stat('.', () => { say('stat', n(ah.executionAsyncId())); throw new Error('in stat'); });
// The last timer starts once the second stat is done: started at the top, it is due first on a machine that stalls.
const last = () => { try { r.runInAsyncScope(() => { throw new Error('x'); }); } catch { say('caught', n(ah.executionAsyncId())); } };
setTimeout(() => { say('at rest', n(ah.executionAsyncId())); fs.stat('.', () => { say('second', n(ah.executionAsyncId())); setTimeout(last, 1); }); }, 30);
process.on('exit', () => console.log(out.join('\n')));
