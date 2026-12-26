// The `module.require` tracing channel and the `worker_threads` channel.
const dc = require('diagnostics_channel');
const { Worker } = require('worker_threads');

const trace = dc.tracingChannel('module.require');
const step = (name) => (event) => console.log(`${name} ${event.id} ${event.parentFilename === __filename} ${typeof event.result} ${event.error?.code}`);
const handlers = { start: step('start'), end: step('end'), error: step('error') };
trace.subscribe(handlers);
require('path');
try { require('no-such-module'); } catch (e) { console.log(e.code); }
trace.unsubscribe(handlers);

dc.subscribe('worker_threads', ({ worker }) => console.log('worker', worker instanceof Worker));
new Worker('', { eval: true });

