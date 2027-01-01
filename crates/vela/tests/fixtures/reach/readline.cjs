const readline = require('node:readline');
const { Readable } = require('node:stream');
const lines = readline.createInterface({ input: Readable.from(['a\nb\n']), crlfDelay: Infinity });
lines.on('line', (line) => console.log(line));
lines.on('close', async () => {
  const promises = require('node:readline/promises');
  const asked = promises.createInterface({ input: Readable.from(['yes\n']), output: process.stdout });
  console.log(await asked.question('? '));
  asked.close();
});
