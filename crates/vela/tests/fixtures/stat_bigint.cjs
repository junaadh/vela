'use strict';
const fs = require('node:fs');
const fields = (stats) => Object.entries(stats).filter(([name]) => !/^atime|time$/.test(name));
const check = (big, plain) => {
  for (const [name, value] of fields(big)) {
    if (typeof value !== 'bigint') console.log(name, typeof value);
    if (name in plain && !name.endsWith('Ms') && Number(value) !== plain[name]) console.log(name, value, plain[name]);
  }
  console.log(fields(big).length, big.isFile(), big.isDirectory(), big.mtimeNs / 1_000_000n === big.mtimeMs, big.mtimeMs === BigInt(Math.floor(plain.mtimeMs)));
};
for (const path of [__filename, __dirname]) {
  check(fs.statSync(path, { bigint: true }), fs.statSync(path));
  check(fs.lstatSync(path, { bigint: true }), fs.lstatSync(path));
}
console.log(fs.realpathSync(__filename) === fs.realpathSync.native(__filename));
fs.promises.stat(__filename, { bigint: true }).then((big) => check(big, fs.statSync(__filename)));
