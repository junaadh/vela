// Ported from Node.js v26.12.1, lib/internal/blocklist.js (MIT: see crates/vela-node/LICENSE).

import { isIP, isIPv4, isIPv6 } from 'node:internal/net';
import { codes } from 'node:internal/errors';
import {
  validateInt32,
  validateOneOf,
  validateString,
} from 'node:internal/validators';

const {
  ArrayIsArray,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  BigInt,
  NumberParseInt,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeToLowerCase,
  Symbol,
  JSONParse,
  Number,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_IP_ADDRESS,
  ERR_OUT_OF_RANGE,
} = codes;

const kBlockList = Symbol('kBlockList');

type AddressFamily = 'ipv4' | 'ipv6';

interface AddressLike {
  address: string;
  family?: string;
}

interface ParsedAddr {
  family: AddressFamily;
  value: bigint;
  canonical: string;
}

interface BlockRule {
  kind: 'address' | 'range' | 'subnet';
  family: AddressFamily;
  start: bigint;
  end: bigint;
  text: string;
}

function parseIPv4(ip: string): bigint {
  const parts = StringPrototypeSplit(ip, '.');
  let val = 0n;
  for (let i = 0; i < 4; i++) {
    val = (val << 8n) | BigInt(NumberParseInt(parts[i], 10));
  }
  return val;
}

function parseIPv6(ip: string): bigint {
  const pct = StringPrototypeIndexOf(ip, '%');
  const clean = pct >= 0 ? StringPrototypeSlice(ip, 0, pct) : ip;
  const halves = StringPrototypeSplit(clean, '::');
  const left = halves[0] ? StringPrototypeSplit(halves[0], ':') : [];
  const right = halves.length > 1 && halves[1] ? StringPrototypeSplit(halves[1], ':') : [];

  // Handle IPv4-mapped suffix like ::ffff:127.0.0.1
  const expand = (groups: string[]): number[] => {
    const out: number[] = [];
    for (let i = 0; i < groups.length; i++) {
      const g = groups[i];
      if (StringPrototypeIndexOf(g, '.') >= 0) {
        const v4 = parseIPv4(g);
        ArrayPrototypePush(out, Number((v4 >> 16n) & 0xffffn), Number(v4 & 0xffffn));
      } else {
        ArrayPrototypePush(out, NumberParseInt(g, 16));
      }
    }
    return out;
  };

  const l = expand(left);
  const r = expand(right);
  const missing = 8 - l.length - r.length;
  let val = 0n;
  for (let i = 0; i < l.length; i++) val = (val << 16n) | BigInt(l[i]);
  for (let i = 0; i < missing; i++) val = val << 16n;
  for (let i = 0; i < r.length; i++) val = (val << 16n) | BigInt(r[i]);
  return val;
}

function ipv4ToMappedIPv6(v4: bigint): bigint {
  return (0xffffn << 32n) | v4;
}

function parseAddress(input: unknown, type?: string): ParsedAddr {
  let addr: string;
  let family: AddressFamily;
  if (typeof input === 'object' && input !== null && typeof (input as AddressLike).address === 'string') {
    addr = (input as AddressLike).address;
    const rawFam = (input as AddressLike).family;
    family = rawFam === 'ipv6' || rawFam === 'IPv6' ? 'ipv6' : 'ipv4';
  } else {
    validateString(input, 'address');
    addr = input;
    if (type !== undefined) {
      validateString(type, 'type');
      const lower = StringPrototypeToLowerCase(type);
      validateOneOf(lower, 'type', ['ipv4', 'ipv6']);
      family = lower as AddressFamily;
    } else {
      const ver = isIP(addr);
      if (ver === 0) throw new ERR_INVALID_IP_ADDRESS(addr);
      family = ver === 6 ? 'ipv6' : 'ipv4';
    }
  }
  if (family === 'ipv4') {
    if (!isIPv4(addr)) throw new ERR_INVALID_IP_ADDRESS(addr);
    return { family: 'ipv4', value: parseIPv4(addr), canonical: addr };
  }
  if (!isIPv6(addr)) throw new ERR_INVALID_IP_ADDRESS(addr);
  return { family: 'ipv6', value: parseIPv6(addr), canonical: addr };
}

export class BlockList {
  readonly [kBlockList] = true;
  #rules: BlockRule[] = [];

  static isBlockList(value: unknown): value is BlockList {
    return typeof value === 'object' && value !== null && (value as { [kBlockList]?: boolean })[kBlockList] === true;
  }

  addAddress(address: string | AddressLike, type?: string): void {
    const parsed = parseAddress(address, type);
    const label = parsed.family === 'ipv6' ? 'IPv6' : 'IPv4';
    ArrayPrototypePush(this.#rules, {
      kind: 'address',
      family: parsed.family,
      start: parsed.value,
      end: parsed.value,
      text: `Address: ${label} ${parsed.canonical}`,
    });
  }

  addRange(start: string | AddressLike, end: string | AddressLike, type?: string): void {
    const s = parseAddress(start, type);
    const e = parseAddress(end, type);
    if (s.family !== e.family) {
      throw new ERR_INVALID_ARG_VALUE('end', end, 'must have the same address family as start');
    }
    if (s.value > e.value) {
      throw new ERR_INVALID_ARG_VALUE('start', start, 'must come before end');
    }
    const label = s.family === 'ipv6' ? 'IPv6' : 'IPv4';
    ArrayPrototypePush(this.#rules, {
      kind: 'range',
      family: s.family,
      start: s.value,
      end: e.value,
      text: `Range: ${label} ${s.canonical}-${e.canonical}`,
    });
  }

  addSubnet(network: string | AddressLike, prefix: number, type?: string): void {
    const parsed = parseAddress(network, type);
    const maxBits = parsed.family === 'ipv6' ? 128 : 32;
    validateInt32(prefix, 'prefix', 0, maxBits);
    const shift = BigInt(maxBits - prefix);
    const allOnes = (1n << BigInt(maxBits)) - 1n;
    const mask = prefix === 0 ? 0n : (allOnes << shift) & allOnes;
    const start = parsed.value & mask;
    const end = start | ((1n << shift) - 1n);
    const label = parsed.family === 'ipv6' ? 'IPv6' : 'IPv4';
    ArrayPrototypePush(this.#rules, {
      kind: 'subnet',
      family: parsed.family,
      start,
      end,
      text: `Subnet: ${label} ${parsed.canonical}/${prefix}`,
    });
  }

  check(address: string | AddressLike, type?: string): boolean {
    const parsed = parseAddress(address, type);
    const v6Val = parsed.family === 'ipv4' ? ipv4ToMappedIPv6(parsed.value) : parsed.value;
    for (let i = 0; i < this.#rules.length; i++) {
      const r = this.#rules[i];
      if (r.family === parsed.family) {
        if (parsed.value >= r.start && parsed.value <= r.end) return true;
      } else if (r.family === 'ipv6' && parsed.family === 'ipv4') {
        if (v6Val >= r.start && v6Val <= r.end) return true;
      } else if (r.family === 'ipv4' && parsed.family === 'ipv6') {
        const mappedStart = ipv4ToMappedIPv6(r.start);
        const mappedEnd = ipv4ToMappedIPv6(r.end);
        if (parsed.value >= mappedStart && parsed.value <= mappedEnd) return true;
      }
    }
    return false;
  }

  get rules(): string[] {
    const out: string[] = [];
    for (let i = 0; i < this.#rules.length; i++) {
      ArrayPrototypePush(out, this.#rules[i].text);
    }
    return out;
  }

  toJSON(): string[] {
    return this.rules;
  }

  fromJSON(data: string | string[]): void {
    const arr = typeof data === 'string' ? JSONParse(data) as unknown : data;
    if (!ArrayIsArray(arr)) {
      throw new ERR_INVALID_ARG_TYPE('data', ['Array', 'string'], data);
    }
    for (let i = 0; i < arr.length; i++) {
      const entry = arr[i];
      if (typeof entry !== 'string') {
        throw new ERR_INVALID_ARG_TYPE('data', 'string[]', arr);
      }
      if (entry.startsWith('Address: ')) {
        const parts = StringPrototypeSplit(StringPrototypeSlice(entry, 9), ' ');
        this.addAddress(parts[1], StringPrototypeToLowerCase(parts[0]));
      } else if (entry.startsWith('Range: ')) {
        const parts = StringPrototypeSplit(StringPrototypeSlice(entry, 7), ' ');
        const bounds = StringPrototypeSplit(parts[1], '-');
        this.addRange(bounds[0], bounds[1], StringPrototypeToLowerCase(parts[0]));
      } else if (entry.startsWith('Subnet: ')) {
        const parts = StringPrototypeSplit(StringPrototypeSlice(entry, 8), ' ');
        const sub = StringPrototypeSplit(parts[1], '/');
        const prefix = NumberParseInt(sub[1], 10);
        if (prefix < 0) throw new ERR_OUT_OF_RANGE('prefix', '>= 0', prefix);
        this.addSubnet(sub[0], prefix, StringPrototypeToLowerCase(parts[0]));
      }
    }
  }
}

export default BlockList;
