// An entry whose rejection a listener handled is not an unsettled one.
process.on('uncaughtException', (error) => console.log('handled', error.message));
process.on('exit', (code) => console.log('exit', code));
await Promise.reject(new Error('x'));
