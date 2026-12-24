'use strict';
// checkPrime, generatePrime and randomUUIDv7. Only what does not depend on chance is printed.
const crypto = require('crypto');
const { checkPrime, checkPrimeSync, generatePrime, generatePrimeSync } = crypto;

function outcome(fn) {
  try {
    return String(fn());
  } catch (error) {
    return `${error.name} ${error.code} ${error.message}`;
  }
}

console.log([0n, 1n, 2n, 3n, 4n, 251n, 257n, 65535n, 65537n, 561n, 41041n, 825265n, 2n ** 61n - 1n,
  2n ** 89n - 1n, 2n ** 127n - 1n, 2n ** 128n + 1n].map((n) => Number(checkPrimeSync(n))).join(''));
console.log(checkPrimeSync(Buffer.from([0, 0, 3]), { checks: -0 }), checkPrimeSync(new Uint8Array(0)),
  checkPrimeSync(new DataView(Uint8Array.of(9, 7, 9).buffer, 1, 1)));

for (const size of [2, 3, 8, 17, 64, 521]) {
  const prime = generatePrimeSync(size, { bigint: true });
  console.log(size, prime.toString(2).length, checkPrimeSync(prime), generatePrimeSync(size).byteLength);
}
for (const size of [3, 6, 7, 32, 128]) {
  const prime = generatePrimeSync(size, { safe: true, bigint: true });
  console.log(size, prime.toString(2).length, checkPrimeSync(prime), checkPrimeSync(prime / 2n));
}
console.log(generatePrimeSync(4, { add: 15n, rem: 13n, bigint: true }));
console.log(generatePrimeSync(128, { add: 5n, bigint: true }) % 5n,
  generatePrimeSync(128, { add: 5n, safe: true, bigint: true }) % 5n,
  generatePrimeSync(32, { add: Buffer.from([12]), rem: Buffer.from([11]), bigint: true }) % 12n);

console.log(outcome(() => generatePrimeSync(1)));
console.log(outcome(() => generatePrimeSync(5, { safe: true })));
console.log(outcome(() => generatePrimeSync(3, { add: 8n, rem: 7n })));
console.log(outcome(() => generatePrimeSync(64, { add: 7n, rem: 7n })));
console.log(outcome(() => generatePrimeSync(64, { add: 2n ** 64n })));
console.log(outcome(() => generatePrimeSync(8, { add: -1n })));
console.log(outcome(() => generatePrimeSync(8, { rem: 'x' })));
console.log(outcome(() => checkPrimeSync(-1n)));
console.log(outcome(() => checkPrimeSync(2n, { checks: -1 })));
console.log(outcome(() => checkPrimeSync(Buffer.alloc(67108864, 1))));

generatePrime(1, (error) => console.log('async', error.code));
generatePrime(40, { bigint: true }, (error, prime) => {
  checkPrime(prime, (failure, result) => console.log('async', error, failure, result));
});

const before = Date.now();
for (const options of [undefined, { disableEntropyCache: true }]) {
  const uuid = crypto.randomUUIDv7(options);
  const time = parseInt(uuid.slice(0, 8) + uuid.slice(9, 13), 16);
  console.log(/^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(uuid),
    time >= before && time <= Date.now());
}
console.log(outcome(() => crypto.randomUUIDv7(1)));
console.log(outcome(() => crypto.randomUUID({ disableEntropyCache: 1 })));
