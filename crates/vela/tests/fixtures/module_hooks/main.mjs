console.log(import.meta.main, import.meta.filename === process.argv[1], globalThis.pre, (await import('./not_main.mjs')).main);
setTimeout(() => console.log('timeout'));
process.nextTick(() => console.log('tick'));
Promise.resolve().then(() => console.log('micro'));
