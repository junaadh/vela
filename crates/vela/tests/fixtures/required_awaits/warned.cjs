// What `--trace-require-module` tells of.
process.on('warning', (warning) => console.log(warning.name, warning.message.replaceAll(__dirname, '.')));
require('./node_modules/p/x.cjs');
require('./ok.mjs');
require('./' + 'ok2.mjs');
