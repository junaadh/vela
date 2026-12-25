process.on('warning', (warning) => console.log(warning.name, warning.message.replaceAll(__dirname, '.')));
for (const name of ['ok', 'ok2']) require('./' + name + '.mjs');
