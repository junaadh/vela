const d = Object.getOwnPropertyDescriptor(Error, 'prepareStackTrace'); console.log(d.value.name, d.enumerable, d.writable, d.configurable);
const e = new Error('x'); console.log(Error.prepareStackTrace(e, ['a', 'b'])); const own = Error.prepareStackTrace;
Error.prepareStackTrace = (e, t) => t.length > 0 && typeof t[0].getLineNumber(); console.log(new Error('y').stack);
Error.prepareStackTrace = own; console.log(new Error('z').stack.split('\n')[0]); delete Error.prepareStackTrace; console.log(new TypeError('w').stack.split('\n')[0]);
