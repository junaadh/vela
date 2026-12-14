// Ported from Node.js v26.12.1, lib/internal/net.js (MIT: see crates/vela-node/LICENSE).

import { isIP as hostIsIP } from 'vela:node/net';

const {
  Number,
  NumberIsNaN,
  RegExpPrototypeExec,
  StringPrototypeTrim,
} = primordials;

// IPv4 / IPv6 helpers matching Node's internal/net.js.
function isIP(input: unknown): 0 | 4 | 6 {
  if (typeof input !== 'string') {
    return 0;
  }
  return hostIsIP(input) as 0 | 4 | 6;
}

function isIPv4(input: unknown): boolean {
  return isIP(input) === 4;
}

function isIPv6(input: unknown): boolean {
  return isIP(input) === 6;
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

const kNormalizedArgsSymbol = Symbol('normalizedArgs');

function isPipeName(s: unknown): s is string {
  return typeof s === 'string' && isNaN(Number(s)) && RegExpPrototypeExec(/^\s*$/, s) === null;
}

export {
  isIP,
  isIPv4,
  isIPv6,
  isLegalPort,
  isPipeName,
  kNormalizedArgsSymbol,
};
