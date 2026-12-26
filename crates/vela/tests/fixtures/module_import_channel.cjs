// The `module.import` tracing channel.
const dc = require('diagnostics_channel');
const { pathToFileURL } = require('url');

const here = pathToFileURL(__filename).href;
const step = (name) => (event) =>
  console.log(name, event.url, event.parentURL === here, typeof event.result, event.error?.code);
const handlers = { start: step('start'), end: step('end'), asyncStart: step('asyncStart'), asyncEnd: step('asyncEnd'), error: step('error') };
const trace = dc.tracingChannel('module.import');

(async () => {
  await import('os');
  trace.subscribe(handlers);
  await import('path').then(() => console.log('imported'));
  const name = 'no-such-' + 'module';
  await import(name).catch((error) => console.log(error.code));
  await import('./module_import_channel.cjs').then(() => console.log('imported'));
  trace.unsubscribe(handlers);
  await import('fs');
  console.log('done');
})();
