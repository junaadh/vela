'use strict';
const { markAsUncloneable, MessageChannel, receiveMessageOnPort } = require('node:worker_threads');
const v8 = require('node:v8');
const lines = [];
const say = (label, fn) => {
  try {
    lines.push(label + ' ' + fn());
  } catch (e) {
    lines.push(label + ' !' + e.name + ': ' + e.message);
  }
};
const show = (v) => {
  if (v instanceof Map) return 'Map ' + v.size;
  if (v instanceof Set) return 'Set ' + v.size;
  if (ArrayBuffer.isView(v)) return v.constructor.name + ' ' + v.byteLength;
  if (v instanceof ArrayBuffer) return 'ArrayBuffer ' + v.byteLength;
  if (v instanceof Date) return 'Date';
  if (v instanceof RegExp) return 'RegExp';
  if (v instanceof Error) return 'Error ' + v.message;
  return JSON.stringify(v);
};
class Point { constructor() { this.x = 1; } }
const makers = {
  object: () => ({ a: 1 }),
  nullProto: () => Object.assign(Object.create(null), { a: 1 }),
  instance: () => new Point(),
  array: () => [1],
  map: () => new Map([[1, 2]]),
  set: () => new Set([1]),
  date: () => new Date(0),
  regexp: () => /a/,
  error: () => new Error('boom'),
  boxedNumber: () => new Number(1),
  boxedString: () => new String('s'),
  arrayBuffer: () => new ArrayBuffer(2),
  typed: () => new Uint8Array(2),
  dataView: () => new DataView(new ArrayBuffer(2)),
  buffer: () => Buffer.from('ab'),
  blob: () => new Blob(['x']),
  domException: () => new DOMException('m', 'AbortError'),
};
for (const [name, make] of Object.entries(makers)) {
  const marked = make();
  markAsUncloneable(marked);
  say(name + ' top', () => show(structuredClone(marked)));
  say(name + ' nested', () => show(structuredClone({ deep: [marked] }).deep[0]));
  say(name + ' post', () => {
    const { port1, port2 } = new MessageChannel();
    try {
      port1.postMessage(marked);
      return show(receiveMessageOnPort(port2).message);
    } finally {
      port1.close();
    }
  });
  say(name + ' post nested', () => {
    const { port1, port2 } = new MessageChannel();
    try {
      port1.postMessage({ deep: new Map([['k', marked]]) });
      return show(receiveMessageOnPort(port2).message.deep.get('k'));
    } finally {
      port1.close();
    }
  });
}
const inner = { a: 1 };
markAsUncloneable(inner);
say('in set', () => show(structuredClone(new Set([inner]))));
say('as map key', () => show(structuredClone(new Map([[inner, 1]]))));
say('as error cause', () => show(structuredClone(new Error('c', { cause: inner }))));
say('inherits mark', () => show(structuredClone(Object.create(inner))));
const order = [];
say('order', () => {
  try {
    structuredClone({ get first() { order.push('first'); return 1; }, bad: inner, get last() { order.push('last'); return 2; } });
    return 'cloned ' + order.join();
  } catch (e) {
    return e.name + ' after ' + order.join();
  }
});
const late = { a: 1 };
say('marked by an earlier getter', () => show(structuredClone({ get m() { markAsUncloneable(late); return 1; }, late })));
say('marked frozen', () => {
  const frozen = Object.freeze({ a: 1 });
  markAsUncloneable(frozen);
  return show(structuredClone([frozen]));
});
say('keys after mark', () => Reflect.ownKeys(inner).length);
say('v8.serialize', () => show(v8.deserialize(v8.serialize({ inner }))));
say('primitive', () => String(markAsUncloneable(1)));
const { createSecretKey } = require('node:crypto');
say('key object', () => {
  const key = createSecretKey(Buffer.from('k'));
  markAsUncloneable(key);
  return show(structuredClone({ key }));
});
say('marked port transferred', () => {
  const { port1, port2 } = new MessageChannel();
  markAsUncloneable(port2);
  try {
    structuredClone(port2, { transfer: [port2] });
    return 'moved';
  } finally {
    port1.close();
  }
});
say('marked arguments', () => {
  const args = (function () { return arguments; })();
  markAsUncloneable(args);
  return show(structuredClone(args));
});
console.log(lines.join('\n'));
