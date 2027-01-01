process.on('exit', (code) => console.log('exit', code));
process.on('custom', () => { console.log(process.memoryUsage().rss > 0, process.uptime() > 0, process.versions.node !== undefined); process.exit(3); });
process.emitWarning('careful');
setImmediate(() => process.emit('custom'));
