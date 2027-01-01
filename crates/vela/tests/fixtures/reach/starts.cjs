const { Worker } = require('node:worker_threads');
new Worker('require("node:path"); console.log(process.execArgv.length)', { eval: true, execArgv: ['-i'] }).on('exit', (code) => console.log(code));
