// KeyObjects and CryptoKeys in messages to and from a worker, and in its workerData.
const { Worker, isMainThread, parentPort, workerData } = require('node:worker_threads');
const crypto = require('node:crypto');
const v8 = require('node:v8');
const { subtle } = crypto.webcrypto;

const text = Buffer.from('some text');
const describe = (key) => {
  if (key instanceof CryptoKey) {
    const { type, extractable, algorithm, usages } = key;
    return ['CryptoKey', type, extractable, algorithm, usages];
  }
  return [key.constructor.name, key.type, key.asymmetricKeyType, key.asymmetricKeyDetails, key.symmetricKeySize];
};

if (!isMainThread) {
  const { secret, rsa, ec } = workerData;
  // The parent prints them: a worker's output and its messages come in no set order.
  const lines = [];
  lines.push(['worker', Object.values(workerData).map((key) => (key.publicKey ? 'pair' : describe(key)))]);
  lines.push(['same secret', secret === workerData.list[0], secret === workerData.list[1]]);
  const signatures = [
    crypto.createHmac('sha256', secret).update(text).digest('hex'),
    crypto.sign('sha256', text, rsa.privateKey),
    crypto.sign('sha256', text, ec.privateKey),
  ];
  parentPort.postMessage({ signatures, echo: [secret, rsa.publicKey, ec.privateKey] });
  parentPort.on('message', async ({ hmac, map, hidden }) => {
    lines.push([describe(hmac), describe(map.get('aes')), describe(hidden)]);
    await subtle.exportKey('raw', hidden).catch((error) => lines.push([error.name, error.message]));
    parentPort.postMessage({ signature: await subtle.sign('HMAC', hmac, text), hmac, lines });
    parentPort.close();
  });
} else {
  (async () => {
    const secret = crypto.createSecretKey(Buffer.from('0123456789abcdef'));
    const rsa = crypto.generateKeyPairSync('rsa', { modulusLength: 1024 });
    const ec = crypto.generateKeyPairSync('ec', { namedCurve: 'P-256' });
    const hmac = await subtle.generateKey({ name: 'HMAC', hash: 'SHA-256' }, true, ['sign', 'verify']);
    const aes = await subtle.generateKey({ name: 'AES-CBC', length: 128 }, true, ['decrypt', 'encrypt']);
    const hidden = await subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt']);
    const pair = await subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign', 'verify']);

    for (const key of [secret, aes]) {
      try {
        v8.serialize(key);
      } catch (error) {
        console.log(error.name, error.message);
      }
    }
    const worker = new Worker(__filename, {
      workerData: { secret, public: ec.publicKey, private: ec.privateKey, aes, signs: pair.privateKey, rsa, ec, list: [secret, secret] },
    });
    for (const value of [new MessageChannel().port1, { nested: [new MessageChannel().port1] }]) {
      try {
        worker.postMessage(value);
      } catch (error) {
        console.log(error.name, error.message);
      }
    }
    worker.once('message', ({ signatures, echo }) => {
      console.log('hmac', signatures[0] === crypto.createHmac('sha256', secret).update(text).digest('hex'));
      console.log('rsa', crypto.verify('sha256', text, rsa.publicKey, signatures[1]));
      console.log('ec', crypto.verify('sha256', text, ec.publicKey, signatures[2]));
      console.log('equal', echo[0].equals(secret), echo[1].equals(rsa.publicKey), echo[2].equals(ec.privateKey));
      worker.once('message', ({ signature, hmac: back, lines }) => {
        for (const line of lines) console.log(...line);
        worker.on('exit', async (code) => {
          console.log('exit', code);
          console.log('verified', await subtle.verify('HMAC', hmac, signature, text), await subtle.verify('HMAC', back, signature, text));
        });
      });
      worker.postMessage({ hmac, map: new Map([['aes', aes]]), hidden });
    });
  })();
}
