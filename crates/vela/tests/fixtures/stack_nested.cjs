// What reads `stack` while `Error.prepareStackTrace` runs gets V8's own text.
const short = (text) => String(text).split('\n').slice(0, 2).join(' | ').replace(/\(.*[\\/]/, '(');
let calls = 0;
Error.prepareStackTrace = (error, sites) => {
  calls++;
  const inner = new TypeError('inner');
  return 'prepared ' + short(error.stack) + ' / ' + short(inner.stack) + ' / ' + (sites.length > 0) + ' ' + (error.stack === undefined);
};
const outer = new Error('outer');
console.log(short(outer.stack));
console.log(short(outer.stack), calls);
console.log(short(new RangeError('again').stack), calls);
Error.prepareStackTrace = (error) => { throw new Error('in prepare'); };
try { new Error('x').stack; } catch (caught) { console.log('caught', short(caught.message)); }
Error.prepareStackTrace = (error, sites) => 'after ' + (sites.length > 0);
console.log(new Error('y').stack.slice(0, 5));
Error.prepareStackTrace = (error) => error.stack;
console.log(short(new Error('same').stack));
