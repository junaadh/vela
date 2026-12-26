// Ported from Node.js v26.12.1, lib/internal/net.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { writeSync } from 'node:fs';
import type { WriteCallback } from 'node:internal/streams/writable';

const {
  Number,
  NumberIsNaN,
  RegExpPrototypeExec,
  StringPrototypeEndsWith,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeStartsWith,
  StringPrototypeTrim,
  RegExp,
  Symbol,
} = primordials;

const kSetNoDelay: unique symbol = Symbol('kSetNoDelay') as typeof kSetNoDelay;
const kSetKeepAlive: unique symbol = Symbol('kSetKeepAlive') as typeof kSetKeepAlive;
const kSetKeepAliveInitialDelay: unique symbol = Symbol('kSetKeepAliveInitialDelay') as typeof kSetKeepAliveInitialDelay;
const kSetKeepAliveInterval: unique symbol = Symbol('kSetKeepAliveInterval') as typeof kSetKeepAliveInterval;
const kSetKeepAliveCount: unique symbol = Symbol('kSetKeepAliveCount') as typeof kSetKeepAliveCount;
const kReinitializeHandle: unique symbol = Symbol('kReinitializeHandle') as typeof kReinitializeHandle;

// IPv4 / IPv6 helpers matching Node's internal/net.js. The regexes call ToString,
// so an object with a `toString` is accepted the way Node accepts it.
const v4Seg = '(?:25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9][0-9]|[0-9])';
const v4Str = `(?:${v4Seg}\\.){3}${v4Seg}`;
const IPv4Reg = new RegExp(`^${v4Str}$`);
const v6Seg = '(?:[0-9a-fA-F]{1,4})';
const IPv6Reg = new RegExp('^(?:' +
  `(?:${v6Seg}:){7}(?:${v6Seg}|:)|` +
  `(?:${v6Seg}:){6}(?:${v4Str}|:${v6Seg}|:)|` +
  `(?:${v6Seg}:){5}(?::${v4Str}|(?::${v6Seg}){1,2}|:)|` +
  `(?:${v6Seg}:){4}(?:(?::${v6Seg}){0,1}:${v4Str}|(?::${v6Seg}){1,3}|:)|` +
  `(?:${v6Seg}:){3}(?:(?::${v6Seg}){0,2}:${v4Str}|(?::${v6Seg}){1,4}|:)|` +
  `(?:${v6Seg}:){2}(?:(?::${v6Seg}){0,3}:${v4Str}|(?::${v6Seg}){1,5}|:)|` +
  `(?:${v6Seg}:){1}(?:(?::${v6Seg}){0,4}:${v4Str}|(?::${v6Seg}){1,6}|:)|` +
  `(?::(?:(?::${v6Seg}){0,5}:${v4Str}|(?::${v6Seg}){1,7}|:))` +
')(?:%[0-9a-zA-Z-.:]{1,})?$');

function isIPv4(input: unknown): boolean {
  return IPv4Reg.test(input as string);
}

function isIPv6(input: unknown): boolean {
  if (typeof input === 'string') {
    if (input.length < 2 || input.indexOf(':') === -1) {
      return false;
    }
  }
  return IPv6Reg.test(input as string);
}

function isIP(input: unknown): 0 | 4 | 6 {
  if (isIPv4(input)) return 4;
  if (isIPv6(input)) return 6;
  return 0;
}

function isLegalPort(port: unknown): boolean {
  if ((typeof port !== 'symbol' &&
       typeof port !== 'bigint' &&
       typeof port !== 'object' &&
       typeof port !== 'boolean' &&
       typeof port !== 'undefined' &&
       typeof port !== 'function') &&
      (typeof port === 'number' ||
       (typeof port === 'string' && StringPrototypeTrim(port) !== ''))) {
    const num = Number(port);
    return !NumberIsNaN(num) && num >= 0 && num <= 0xFFFF && (num | 0) === num;
  }
  return false;
}

const normalizedArgsSymbol: unique symbol = Symbol('normalizedArgs') as typeof normalizedArgsSymbol;

/** What writes for a socket whose descriptor `fd` blocks. */
function makeSyncWrite(fd: number) {
  return function(this: { _handle: object | null }, chunk: unknown, enc: string, cb: WriteCallback): void {
    const bytes = enc !== 'buffer' ? Buffer.from(chunk as string, enc) : chunk as Buffer;
    (this._handle as { bytesWritten: number }).bytesWritten += bytes.length;
    try {
      writeSync(fd, bytes);
    } catch (err) {
      cb(err as Error);
      return;
    }
    cb();
  };
}

function isLoopback(host: unknown): boolean {
  if (typeof host !== 'string') return false;
  let address = host;
  if (StringPrototypeStartsWith(address, '[') && StringPrototypeEndsWith(address, ']')) {
    address = StringPrototypeSlice(address, 1, -1);
  }
  if (address === 'localhost' || address === '::1' || address === '0:0:0:0:0:0:0:1') {
    return true;
  }
  const parts = StringPrototypeSplit(address, '.');
  if (parts.length !== 4 || parts[0] !== '127') return false;
  for (let i = 0; i < parts.length; i++) {
    if (RegExpPrototypeExec(/^\d+$/, parts[i]) === null) return false;
    const n = Number(parts[i]);
    if (n > 255) return false;
  }
  return true;
}

function isPipeName(s: unknown): s is string {
  return typeof s === 'string' && isNaN(Number(s)) && RegExpPrototypeExec(/^\s*$/, s) === null;
}

const internalNet = {
  isIP,
  isIPv4,
  isIPv6,
  isLegalPort,
  isPipeName,
  isLoopback,
  normalizedArgsSymbol,
  kSetNoDelay,
  kSetKeepAlive,
  kSetKeepAliveInitialDelay,
  kSetKeepAliveInterval,
  kSetKeepAliveCount,
  kReinitializeHandle,
  makeSyncWrite,
};

export {
  isIP,
  isIPv4,
  isIPv6,
  isLegalPort,
  isPipeName,
  isLoopback,
  normalizedArgsSymbol,
  kSetNoDelay,
  kSetKeepAlive,
  kSetKeepAliveInitialDelay,
  kSetKeepAliveInterval,
  kSetKeepAliveCount,
  kReinitializeHandle,
  makeSyncWrite,
  internalNet as 'module.exports',
};
