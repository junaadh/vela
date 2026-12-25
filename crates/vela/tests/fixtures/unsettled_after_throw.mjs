process.on('uncaughtException', (e) => console.log('handled', e.message));
process.on('exit', (c) => console.log('exit', c));
process.nextTick(() => { throw new Error('tick'); });
await new Promise(() => {});
