'use strict';
// structuredClone loads nothing to know that a value is none of Node's classes, and knows their
// instances when they are loaded, before its first call or after.
structuredClone({ a: [1, new Map([[1, 2]])], d: new Date(0), e: new Error('e') });
console.log(process.moduleLoadList.some((name) => /crypto|fetch|undici|websocket|webstreams/.test(name)));
const crypto = require('crypto');
const { markAsUncloneable } = require('worker_threads');
const tried = (name, value) => {
  try {
    const made = structuredClone({ value }).value;
    console.log(name, made !== value, made instanceof value.constructor, made.type ?? made.subject);
  } catch (error) { console.log(name, error.name, error.message); }
};
const certificate = new crypto.X509Certificate(require('fs').readFileSync(__dirname + '/clone_classes.pem'));
tried('a certificate', certificate);
tried('one marked', (markAsUncloneable(certificate), certificate));
const key = crypto.createSecretKey(Buffer.from('a'));
tried('a key', key);
tried('one marked', (markAsUncloneable(key), key));
for (const [name, value] of Object.entries({
  headers: new Headers(), response: new Response(), request: new Request('http://a'), form: new FormData(),
  close: new CloseEvent('a'), message: new MessageEvent('a'), error: new ErrorEvent('a'), url: new URL('http://a'),
  derived: new (class extends Response {})(), blob: new Blob(['a']),
})) tried(name, value);
crypto.subtle.generateKey({ name: 'AES-GCM', length: 128 }, true, ['encrypt']).then((made) => tried('a CryptoKey', made));
