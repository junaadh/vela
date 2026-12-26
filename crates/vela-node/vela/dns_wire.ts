// The DNS messages (RFC 1035) that c-ares writes and reads for Node's `cares_wrap` (Node.js
// v26.12.1, src/cares_wrap.cc): which records answer a query, and the objects they become.

import { Buffer } from 'node:buffer';
import { isIPv4 } from 'node:internal/net';

const {
  ArrayPrototypeJoin,
  ArrayPrototypePush,
  MathMax,
  NumberParseInt,
  NumberPrototypeToString,
  RegExpPrototypeExec,
  String,
  StringPrototypeCharCodeAt,
  StringPrototypeIndexOf,
  StringPrototypePadStart,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringFromCharCode,
  TypedArrayPrototypeSlice,
  Uint8Array,
} = primordials;

/** The record types Node asks for. */
const Type = {
  A: 1,
  NS: 2,
  CNAME: 5,
  SOA: 6,
  PTR: 12,
  MX: 15,
  TXT: 16,
  AAAA: 28,
  SRV: 33,
  NAPTR: 35,
  TLSA: 52,
  ANY: 255,
  CAA: 257,
} as const;
type Type = (typeof Type)[keyof typeof Type];

/** A record of the answer section: its type, its TTL and where its data is in the message. */
interface Entry {
  type: number;
  ttl: number;
  at: number;
  length: number;
}

interface Message {
  id: number;
  response: boolean;
  truncated: boolean;
  rcode: number;
  /** The type and the name of the question. */
  type: number;
  name: string;
  answers: Entry[];
  bytes: Buffer;
}

/** What a query gives its `oncomplete`: the c-ares error code, or the records. */
interface Answer {
  error: string | null;
  result?: unknown;
  ttls?: number[];
}

/** The 4 or 16 bytes of an address, as `uv_inet_pton` reads it; `null` for anything else. */
function addressBytes(address: string): number[] | null {
  if (isIPv4(address)) {
    const parts = StringPrototypeSplit(address, '.');
    return [+parts[0], +parts[1], +parts[2], +parts[3]];
  }
  const gap = StringPrototypeIndexOf(address, '::');
  if (gap !== -1 && StringPrototypeIndexOf(address, '::', gap + 1) !== -1) return null;
  const head = groupBytes(gap === -1 ? address : StringPrototypeSlice(address, 0, gap));
  const tail = groupBytes(gap === -1 ? '' : StringPrototypeSlice(address, gap + 2));
  if (head === null || tail === null) return null;
  const missing = 16 - head.length - tail.length;
  if (gap === -1 ? missing !== 0 : missing < 2) return null;
  for (let i = 0; i < missing; i++) ArrayPrototypePush(head, 0);
  for (let i = 0; i < tail.length; i++) ArrayPrototypePush(head, tail[i]);
  return head;
}

/** The bytes of the colon separated groups of one side of an IPv6 address. */
function groupBytes(text: string): number[] | null {
  const bytes: number[] = [];
  if (text === '') return bytes;
  const groups = StringPrototypeSplit(text, ':');
  for (let i = 0; i < groups.length; i++) {
    const group = groups[i];
    if (i === groups.length - 1 && isIPv4(group)) {
      const four = addressBytes(group)!;
      for (let j = 0; j < 4; j++) ArrayPrototypePush(bytes, four[j]);
    } else {
      if (RegExpPrototypeExec(/^[0-9a-fA-F]{1,4}$/, group) === null) return null;
      const value = NumberParseInt(group, 16);
      ArrayPrototypePush(bytes, value >> 8, value & 0xff);
    }
  }
  return bytes;
}

/** An address as `uv_inet_ntop` writes it, from its bytes at `at`. */
function addressText(bytes: ArrayLike<number>, at: number, length: number): string {
  if (length === 4) return `${bytes[at]}.${bytes[at + 1]}.${bytes[at + 2]}.${bytes[at + 3]}`;
  const words: number[] = [];
  for (let i = 0; i < 16; i += 2) ArrayPrototypePush(words, (bytes[at + i] << 8) | bytes[at + i + 1]);
  // The longest run of two or more zero groups is written `::`.
  let best = -1;
  let bestLength = 1;
  for (let i = 0; i < 8; i++) {
    let end = i;
    while (end < 8 && words[end] === 0) end++;
    if (end - i > bestLength) {
      best = i;
      bestLength = end - i;
    }
    i = MathMax(i, end - 1);
  }
  // An IPv4 address inside one keeps its dots.
  if (best === 0 && (bestLength === 6 || (bestLength === 5 && words[5] === 0xffff))) {
    return `::${bestLength === 5 ? 'ffff:' : ''}${addressText(bytes, at + 12, 4)}`;
  }
  let text = '';
  for (let i = 0; i < 8; i++) {
    if (i === best) {
      text += '::';
      i += bestLength - 1;
      continue;
    }
    if (i !== 0 && !(best >= 0 && i === best + bestLength)) text += ':';
    text += NumberPrototypeToString(words[i], 16);
  }
  return text;
}

/** The name a `PTR` query for the address of `bytes` asks about. */
function reverseName(bytes: number[]): string {
  if (bytes.length === 4) return `${bytes[3]}.${bytes[2]}.${bytes[1]}.${bytes[0]}.in-addr.arpa`;
  const digits: string[] = [];
  for (let i = 15; i >= 0; i--) {
    ArrayPrototypePush(digits, NumberPrototypeToString(bytes[i] & 0xf, 16), NumberPrototypeToString(bytes[i] >> 4, 16));
  }
  return `${ArrayPrototypeJoin(digits, '.')}.ip6.arpa`;
}

/** The labels of `name`, with `\\.` and `\\DDD` read; `null` for a name no message can carry. */
function labels(name: string): number[][] | null {
  const all: number[][] = [];
  let label: number[] = [];
  let total = 1;
  for (let i = 0; i < name.length; i++) {
    let code = StringPrototypeCharCodeAt(name, i);
    if (code === 0x2e) {
      if (label.length === 0) return name.length === 1 ? all : null;
      ArrayPrototypePush(all, label);
      label = [];
      continue;
    }
    if (code === 0x5c) {
      if (++i === name.length) return null;
      const digits = RegExpPrototypeExec(/^[0-9]{3}/, StringPrototypeSlice(name, i, i + 3));
      if (digits !== null) {
        code = +digits[0];
        i += 2;
      } else {
        code = StringPrototypeCharCodeAt(name, i);
      }
    }
    ArrayPrototypePush(label, code & 0xff);
    if (label.length > 63 || ++total + all.length > 255) return null;
  }
  if (label.length !== 0) ArrayPrototypePush(all, label);
  return all;
}

/** A recursive query for the records of `type` of `name`; `null` if the name cannot be written. */
function encodeQuery(id: number, name: string, type: number): Buffer | null {
  const parts = labels(name);
  if (parts === null) return null;
  const bytes: number[] = [id >> 8, id & 0xff, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i];
    ArrayPrototypePush(bytes, part.length);
    for (let j = 0; j < part.length; j++) ArrayPrototypePush(bytes, part[j]);
  }
  ArrayPrototypePush(bytes, 0, type >> 8, type & 0xff, 0, 1);
  return Buffer.from(bytes);
}

/** The name at `at`, following compression pointers, and where the message goes on; `null` if it is broken. */
function readName(bytes: Buffer, at: number): [name: string, next: number] | null {
  let name = '';
  let next = 0;
  let jumps = 0;
  for (;;) {
    if (at >= bytes.length) return null;
    const length = bytes[at];
    if (length === 0) return [name, next || at + 1];
    if ((length & 0xc0) === 0xc0) {
      if (at + 1 >= bytes.length || ++jumps > 64) return null;
      next ||= at + 2;
      at = ((length & 0x3f) << 8) | bytes[at + 1];
      continue;
    }
    if ((length & 0xc0) !== 0 || at + 1 + length > bytes.length || name.length > 1024) return null;
    if (name !== '') name += '.';
    for (let i = at + 1; i <= at + length; i++) {
      const code = bytes[i];
      if (code === 0x2e || code === 0x5c) name += `\\${StringFromCharCode(code)}`;
      else if (code <= 0x20 || code >= 0x7f) name += `\\${StringPrototypePadStart(String(code), 3, '0')}`;
      else name += StringFromCharCode(code);
    }
    at += 1 + length;
  }
}

/** The header, the question and the answer section of `bytes`; `null` if they are broken. */
function parseMessage(bytes: Buffer): Message | null {
  if (bytes.length < 12) return null;
  const flags = bytes.readUInt16BE(2);
  const message: Message = {
    id: bytes.readUInt16BE(0),
    response: (flags & 0x8000) !== 0,
    truncated: (flags & 0x0200) !== 0,
    rcode: flags & 0xf,
    type: 0,
    name: '',
    answers: [],
    bytes,
  };
  let at = 12;
  const questions = bytes.readUInt16BE(4);
  for (let i = 0; i < questions; i++) {
    const name = readName(bytes, at);
    if (name === null || name[1] + 4 > bytes.length) return null;
    message.name = name[0];
    message.type = bytes.readUInt16BE(name[1]);
    at = name[1] + 4;
  }
  const answers = bytes.readUInt16BE(6);
  for (let i = 0; i < answers; i++) {
    const name = readName(bytes, at);
    if (name === null || name[1] + 10 > bytes.length) return null;
    at = name[1];
    const length = bytes.readUInt16BE(at + 8);
    if (at + 10 + length > bytes.length) return null;
    ArrayPrototypePush(message.answers, {
      type: bytes.readUInt16BE(at),
      ttl: bytes.readUInt32BE(at + 4),
      at: at + 10,
      length,
    });
    at += 10 + length;
  }
  return message;
}

/** A name that is the data of a record, or part of it. */
function nameAt(message: Message, at: number): [name: string, next: number] {
  const name = readName(message.bytes, at);
  if (name === null) throw new BadResponse();
  return name;
}

/** A record whose data is not what its type says. */
class BadResponse {}

function need(entry: Entry, length: number): void {
  if (entry.length < length) throw new BadResponse();
}

/** A length-prefixed string at `at`, inside `entry`, and where the data goes on. */
function stringAt(message: Message, entry: Entry, at: number): [value: string, next: number] {
  const end = entry.at + entry.length;
  if (at >= end) throw new BadResponse();
  const next = at + 1 + message.bytes[at];
  if (next > end) throw new BadResponse();
  return [message.bytes.toString('latin1', at + 1, next), next];
}

function records(message: Message, type: number): Entry[] {
  const found: Entry[] = [];
  for (let i = 0; i < message.answers.length; i++) {
    if (message.answers[i].type === type) ArrayPrototypePush(found, message.answers[i]);
  }
  return found;
}

/** The target of the last `CNAME` record, `null` without one. */
function cname(message: Message): string | null {
  const found = records(message, Type.CNAME);
  return found.length === 0 ? null : nameAt(message, found[found.length - 1].at)[0];
}

function addresses(message: Message, type: typeof Type.A | typeof Type.AAAA): { list: string[]; ttls: number[] } {
  const length = type === Type.A ? 4 : 16;
  const list: string[] = [];
  const ttls: number[] = [];
  const found = records(message, type);
  for (let i = 0; i < found.length; i++) {
    need(found[i], length);
    ArrayPrototypePush(list, addressText(message.bytes, found[i].at, length));
    ArrayPrototypePush(ttls, found[i].ttl);
  }
  return { list, ttls };
}

function names(message: Message, type: typeof Type.NS | typeof Type.PTR): string[] {
  const list: string[] = [];
  const found = records(message, type);
  for (let i = 0; i < found.length; i++) ArrayPrototypePush(list, nameAt(message, found[i].at)[0]);
  return list;
}

function mx(message: Message): object[] {
  const list: object[] = [];
  const found = records(message, Type.MX);
  for (let i = 0; i < found.length; i++) {
    need(found[i], 3);
    const at = found[i].at;
    ArrayPrototypePush(list, { exchange: nameAt(message, at + 2)[0], priority: message.bytes.readUInt16BE(at), type: 'MX' });
  }
  return list;
}

/** The chunks of each `TXT` record. */
function txt(message: Message): string[][] {
  const list: string[][] = [];
  const found = records(message, Type.TXT);
  for (let i = 0; i < found.length; i++) {
    const entry = found[i];
    const chunks: string[] = [];
    let at = entry.at;
    do {
      const chunk = stringAt(message, entry, at);
      ArrayPrototypePush(chunks, chunk[0]);
      at = chunk[1];
    } while (at < entry.at + entry.length);
    ArrayPrototypePush(list, chunks);
  }
  return list;
}

function srv(message: Message): object[] {
  const list: object[] = [];
  const found = records(message, Type.SRV);
  for (let i = 0; i < found.length; i++) {
    need(found[i], 7);
    const at = found[i].at;
    const bytes = message.bytes;
    ArrayPrototypePush(list, {
      name: nameAt(message, at + 6)[0],
      port: bytes.readUInt16BE(at + 4),
      priority: bytes.readUInt16BE(at),
      weight: bytes.readUInt16BE(at + 2),
      type: 'SRV',
    });
  }
  return list;
}

/** Node names the type only in the answers to `resolveAny`, but the property is always there. */
function naptr(message: Message, any: boolean): object[] {
  const list: object[] = [];
  const found = records(message, Type.NAPTR);
  for (let i = 0; i < found.length; i++) {
    const entry = found[i];
    need(entry, 7);
    const flags = stringAt(message, entry, entry.at + 4);
    const service = stringAt(message, entry, flags[1]);
    const regexp = stringAt(message, entry, service[1]);
    ArrayPrototypePush(list, {
      flags: flags[0],
      service: service[0],
      regexp: regexp[0],
      replacement: nameAt(message, regexp[1])[0],
      order: message.bytes.readUInt16BE(entry.at),
      preference: message.bytes.readUInt16BE(entry.at + 2),
      type: any ? 'NAPTR' : undefined,
    });
  }
  return list;
}

function soa(message: Message, any: boolean): object | null {
  const found = records(message, Type.SOA);
  if (found.length === 0) return null;
  const nsname = nameAt(message, found[0].at);
  const hostmaster = nameAt(message, nsname[1]);
  const at = hostmaster[1];
  const bytes = message.bytes;
  if (at + 20 > bytes.length) throw new BadResponse();
  return {
    nsname: nsname[0],
    hostmaster: hostmaster[0],
    serial: bytes.readUInt32BE(at),
    refresh: bytes.readInt32BE(at + 4),
    retry: bytes.readInt32BE(at + 8),
    expire: bytes.readInt32BE(at + 12),
    minttl: bytes.readUInt32BE(at + 16),
    type: any ? 'SOA' : undefined,
  };
}

/**
 * Node puts each record at the end of what `list` held plus the record's place among all the
 * answers, so records of other types before it leave holes.
 */
function tlsa(message: Message, list: object[]): object[] {
  const offset = list.length;
  for (let i = 0; i < message.answers.length; i++) {
    const { type, at, length } = message.answers[i];
    if (type !== Type.TLSA || length <= 3) continue;
    const bytes = message.bytes;
    const data = TypedArrayPrototypeSlice(new Uint8Array(bytes.buffer, bytes.byteOffset + at + 3, length - 3));
    list[offset + i] = { certUsage: bytes[at], selector: bytes[at + 1], match: bytes[at + 2], data: data.buffer };
  }
  return list;
}

function caa(message: Message): object[] {
  const list: object[] = [];
  const found = records(message, Type.CAA);
  for (let i = 0; i < found.length; i++) {
    const entry = found[i];
    need(entry, 2);
    const property = stringAt(message, entry, entry.at + 1);
    const record: Record<string, string | number> = { critical: message.bytes[entry.at], type: 'CAA' };
    record[property[0]] = message.bytes.toString('latin1', property[1], entry.at + entry.length);
    ArrayPrototypePush(list, record);
  }
  return list;
}

/** Everything `resolveAny` gives, in the order Node reads the types. */
function any(message: Message): object[] {
  const list: object[] = [];
  const append = (items: readonly object[]): void => {
    for (let i = 0; i < items.length; i++) ArrayPrototypePush(list, items[i]);
  };
  const alias = cname(message);
  if (alias !== null) {
    ArrayPrototypePush(list, { value: alias, type: 'CNAME' });
  } else {
    const { list: found, ttls } = addresses(message, Type.A);
    for (let i = 0; i < found.length; i++) ArrayPrototypePush(list, { address: found[i], ttl: ttls[i], type: 'A' });
  }
  const { list: six, ttls } = addresses(message, Type.AAAA);
  for (let i = 0; i < six.length; i++) ArrayPrototypePush(list, { address: six[i], ttl: ttls[i], type: 'AAAA' });
  append(mx(message));
  const servers = names(message, Type.NS);
  for (let i = 0; i < servers.length; i++) ArrayPrototypePush(list, { value: servers[i], type: 'NS' });
  const texts = txt(message);
  for (let i = 0; i < texts.length; i++) ArrayPrototypePush(list, { entries: texts[i], type: 'TXT' });
  append(srv(message));
  const pointers = names(message, Type.PTR);
  for (let i = 0; i < pointers.length; i++) ArrayPrototypePush(list, { value: pointers[i], type: 'PTR' });
  append(naptr(message, true));
  const authority = soa(message, true);
  if (authority !== null) ArrayPrototypePush(list, authority);
  tlsa(message, list);
  append(caa(message));
  return list;
}

/** The c-ares codes of a reply's RCODE, by number. */
const rcodes = ['', 'EFORMERR', 'ESERVFAIL', 'ENOTFOUND', 'ENOTIMP', 'EREFUSED'];

const noData: Answer = { error: 'ENODATA' };

function nonEmpty(result: readonly unknown[]): Answer {
  return result.length === 0 ? noData : { error: null, result };
}

/** What the reply `message` answers to a query for `type`. */
function answer(message: Message, type: Type): Answer {
  if (message.rcode !== 0) return { error: rcodes[message.rcode] ?? 'EBADRESP' };
  if (message.answers.length === 0) return noData;
  try {
    switch (type) {
      case Type.A:
      case Type.AAAA: {
        const { list, ttls } = addresses(message, type);
        if (list.length === 0 && cname(message) === null) return noData;
        return { error: null, result: list, ttls };
      }
      case Type.CNAME: {
        const alias = cname(message) ?? (records(message, Type.A).length !== 0 ? message.name : null);
        return alias === null ? noData : { error: null, result: [alias] };
      }
      case Type.NS:
        return nonEmpty(names(message, type));
      case Type.PTR:
        return nonEmpty(names(message, type));
      case Type.MX:
        return { error: null, result: mx(message) };
      case Type.TXT:
        return { error: null, result: txt(message) };
      case Type.SRV:
        return { error: null, result: srv(message) };
      case Type.NAPTR:
        return { error: null, result: naptr(message, false) };
      case Type.TLSA:
        return { error: null, result: tlsa(message, []) };
      case Type.CAA:
        return { error: null, result: caa(message) };
      case Type.SOA: {
        const record = soa(message, false);
        return record === null ? { error: 'EBADRESP' } : { error: null, result: record };
      }
      case Type.ANY:
        return { error: null, result: any(message) };
    }
  } catch (error) {
    if (error instanceof BadResponse) return { error: 'EBADRESP' };
    throw error;
  }
}

export { addressBytes, addressText, answer, encodeQuery, parseMessage, reverseName, Type };
export type { Answer, Message };
