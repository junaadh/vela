// Where the ES modules that `require` refuses await (`--experimental-print-required-tla`).
const attempt = (load) => {
  try {
    console.log(load());
  } catch (error) {
    console.log(error.message.replaceAll(__dirname, '.'), Object.keys(error));
    console.log(error.topLevelAwaitLocations?.map(({ url, line, column, sourceLine }) => [url.split('/').pop(), line, column, sourceLine]));
  }
};
attempt(() => require('./a.mjs'));
attempt(() => require('./b.mjs'));
attempt(() => require('./using.mjs'));
for (const name of ['a', 'c', 'using']) attempt(() => require('./' + name + '.mjs'));
