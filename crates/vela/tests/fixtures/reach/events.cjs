const { EventEmitter, once, on } = require('node:events');
const emitter = new EventEmitter();
emitter.once('a', (value) => console.log(value));
emitter.prependListener('a', () => console.log('first'));
emitter.emit('a', 1);
once(emitter, 'b').then(([value]) => console.log(value));
(async () => { let left = 2; for await (const [value] of on(emitter, 'c')) { console.log(value); if (--left === 0) break; } })();
emitter.emit('b', 2);
emitter.emit('c', 3);
emitter.emit('c', 4);
const target = new EventTarget();
target.addEventListener('d', (event) => console.log(event.type, event.detail), { once: true });
target.dispatchEvent(new CustomEvent('d', { detail: 5 }));
try { emitter.emit('error', new Error('unheard')); } catch (error) { console.log(error.message); }
