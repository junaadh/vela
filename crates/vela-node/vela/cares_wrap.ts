// Ported from Node.js v26.12.1, src/cares_wrap.cc (MIT: see crates/vela-node/LICENSE).
// `internalBinding('cares_wrap')`: `getaddrinfo` is the host's, and a channel asks name servers
// itself where Node has c-ares. One object, so that a test can replace its members.

import { Buffer } from 'node:buffer';
import {
  destroyNativeResource,
  enterNativeScope,
  failNativeScope,
  leaveNativeScope,
  newNativeResource,
  type NativeResource,
} from 'node:internal/async_hooks';
import { isIP } from 'node:internal/net';
import type netModule from 'node:net';
import type urlModule from 'node:url';
import { close, connect, open, bind, recv, recvStart, send } from 'vela:node/dgram';
import { lookup as hostLookup, systemFile } from 'vela:node/dns';
import { addressBytes, addressText, answer, encodeQuery, parseMessage, reverseName, Type, type Answer, type Message } from 'vela:node/dns_wire';
import { checkNet } from 'vela:node/permission';
import { refusal, type Refusal } from 'vela:node/refusal';

const {
  ArrayPrototypeIndexOf,
  ArrayPrototypeMap,
  ArrayPrototypePush,
  MathFloor,
  MathMin,
  MathRandom,
  NumberParseInt,
  ObjectDefineProperty,
  ReflectApply,
  RegExpPrototypeExec,
  SafeArrayIterator,
  SafeSet,
  StringPrototypeSplit,
  StringPrototypeStartsWith,
  StringPrototypeToLowerCase,
  TypeError,
  Error,
} = primordials;

const { setCompleted } = internalBinding('vela_loop');

/** Node's `DNS_ORDER_VERBATIM`. */
const DNS_ORDER_VERBATIM = 0;
/** Node's `DNS_ORDER_IPV4_FIRST`. */
const DNS_ORDER_IPV4_FIRST = 1;
/** Node's `DNS_ORDER_IPV6_FIRST`. */
const DNS_ORDER_IPV6_FIRST = 2;

const AI_ADDRCONFIG = 1024;
const AI_ALL = 256;
const AI_V4MAPPED = 2048;

/** libuv's numbers. */
const UV_EINVAL = -22;
const UV_EAI_NODATA = -3007;
const UV_EAI_NONAME = -3008;

/** `setServers` while queries are pending, and c-ares's `ARES_EBADSTR`. */
const DNS_ESETSRVPENDING = -1000;
const ARES_EBADSTR = 17;

/** c-ares's default wait for one attempt, in milliseconds, and its default attempts per server. */
const kTimeout = 2000;
const kTries = 3;
const kPort = 53;

interface Server {
  address: string;
  family: number;
  port: number;
}

/** The servers of the system, and what `resolv.conf` says about asking them. */
interface Config {
  servers: Server[];
  timeout: number;
  tries: number;
}

/** What `systemFile` reads. */
const kResolvConf = 0;
const kHosts = 1;
const kServices = 2;

function readLines(which: number): string[] {
  return StringPrototypeSplit(systemFile(which), '\n');
}

/** What the permission model refuses the network for `name` with, if it does. */
function refused(name: string): Refusal | undefined {
  try {
    checkNet(name);
  } catch (error) {
    return refusal(error);
  }
}

/** The words of a line of a file of `/etc`, without its comment. */
function words(line: string): string[] {
  const found: string[] = [];
  const parts = StringPrototypeSplit(StringPrototypeSplit(line, '#', 1)[0], /\s+/);
  for (let i = 0; i < parts.length; i++) {
    if (parts[i] !== '') ArrayPrototypePush(found, parts[i]);
  }
  return found;
}

function systemConfig(): Config {
  const config: Config = { servers: [], timeout: kTimeout, tries: kTries };
  const lines = readLines(kResolvConf);
  for (let i = 0; i < lines.length; i++) {
    const line = words(lines[i]);
    if (line[0] === 'nameserver' && line.length > 1) {
      const address = StringPrototypeSplit(line[1], '%', 1)[0];
      const family = isIP(address);
      if (family !== 0) ArrayPrototypePush(config.servers, { address, family, port: kPort });
    } else if (line[0] === 'options') {
      for (let j = 1; j < line.length; j++) {
        const option = RegExpPrototypeExec(/^(timeout|attempts):([1-9][0-9]*)$/, line[j]);
        if (option === null) continue;
        if (option[1] === 'timeout') config.timeout = NumberParseInt(option[2], 10) * 1000;
        else config.tries = NumberParseInt(option[2], 10);
      }
    }
  }
  if (config.servers.length === 0) ArrayPrototypePush(config.servers, { address: '127.0.0.1', family: 4, port: kPort });
  return config;
}

/** The names `/etc/hosts` gives the address of `bytes`, `null` if it has no line for it. */
function hostsNames(bytes: number[]): string[] | null {
  const wanted = addressText(bytes, 0, bytes.length);
  let found: string[] | null = null;
  const lines = readLines(kHosts);
  for (let i = 0; i < lines.length; i++) {
    const line = words(lines[i]);
    if (line.length < 2) continue;
    const at = addressBytes(line[0]);
    if (at === null || addressText(at, 0, at.length) !== wanted) continue;
    found ??= [];
    for (let j = 1; j < line.length; j++) {
      if (ArrayPrototypeIndexOf(found, line[j]) === -1) ArrayPrototypePush(found, line[j]);
    }
  }
  return found;
}

/** The TCP service of `port`, or the number. */
function serviceName(port: number): string {
  const wanted = `${port}/tcp`;
  const lines = readLines(kServices);
  for (let i = 0; i < lines.length; i++) {
    const line = words(lines[i]);
    if (line[1] === wanted) return line[0];
  }
  return `${port}`;
}

/** A name outside ASCII goes to the servers in its Punycode form. */
function asciiName(name: string): string {
  if (RegExpPrototypeExec(/[^\x00-\x7f]/, name) === null) return StringPrototypeToLowerCase(name);
  const url = (require('node:url') as { default: typeof urlModule }).default;
  return url.domainToASCII(name) || name;
}

/** What a channel says about how to ask. */
interface Asking {
  servers: Server[];
  timeout: number;
  tries: number;
  maxTimeout: number;
  local4: string;
  local6: string;
}

/** A question on its way to the servers, one after the other until one answers or the tries run out. */
class Query {
  #asking: Asking;
  #type: Type;
  #name: string;
  #done: (found: Answer) => void;
  #attempt = 0;
  /** Undoes the attempt at work: its socket and its timer. */
  #stop: (() => void) | null = null;
  #failure = 'ETIMEOUT';

  constructor(asking: Asking, type: Type, name: string, done: (found: Answer) => void) {
    this.#asking = asking;
    this.#type = type;
    this.#name = name;
    this.#done = done;
    this.#ask(false);
  }

  cancel(): void {
    this.#finish({ error: 'ECANCELLED' });
  }

  #finish(found: Answer): void {
    this.#stop?.();
    this.#stop = null;
    this.#done(found);
  }

  /** Over TCP when `stream`, for a reply a datagram could not hold. */
  #ask(stream: boolean): void {
    const { servers, timeout, tries, maxTimeout } = this.#asking;
    // RFC 7686: these names are not asked for.
    if (RegExpPrototypeExec(/\.onion\.?$/i, this.#name) !== null) {
      setImmediate(() => this.#finish({ error: 'ENOTFOUND' }));
      return;
    }
    if (servers.length === 0 || this.#attempt >= tries * servers.length) {
      setImmediate(() => this.#finish({ error: servers.length === 0 ? 'ECONNREFUSED' : this.#failure }));
      return;
    }
    const server = servers[this.#attempt % servers.length];
    // Each round through the servers waits twice as long as the one before.
    let wait = timeout * 2 ** MathFloor(this.#attempt / servers.length);
    if (maxTimeout > 0) wait = MathMin(wait, maxTimeout);
    const id = MathFloor(MathRandom() * 0x10000);
    const request = encodeQuery(id, this.#name, this.#type);
    if (request === null) {
      setImmediate(() => this.#finish({ error: 'EBADNAME' }));
      return;
    }
    let over = false;
    let release: () => void = () => {};
    const timer = setTimeout(() => next('ETIMEOUT'), wait);
    const stop = (): void => {
      over = true;
      clearTimeout(timer);
      release();
    };
    const next = (failure: string): void => {
      if (over) return;
      stop();
      this.#failure = failure;
      this.#attempt++;
      this.#ask(false);
    };
    /** Whether `bytes` is the reply to this attempt. */
    const reply = (bytes: Buffer): boolean => {
      const message: Message | null = parseMessage(bytes);
      if (message === null) {
        next('EBADRESP');
        return true;
      }
      if (message.id !== id || !message.response) return false;
      stop();
      if (message.truncated && !stream) this.#ask(true);
      else this.#finish(answer(message, this.#type));
      return true;
    };
    this.#stop = stop;
    release = stream ? this.#stream(server, request, reply, next) : this.#datagram(server, request, reply, next);
  }

  #datagram(server: Server, request: Buffer, reply: (bytes: Buffer) => boolean, fail: (failure: string) => void): () => void {
    const v6 = server.family === 6;
    const socket = open(true);
    let closed = false;
    const release = (): void => {
      if (closed) return;
      closed = true;
      close(socket);
    };
    const refused = (): void => {
      setImmediate(() => fail('ECONNREFUSED'));
    };
    const local = v6 ? this.#asking.local6 : this.#asking.local4;
    if (local !== '' && bind(socket, v6, local, 0, 0) < 0) {
      refused();
      return release;
    }
    const started = connect(socket, v6, server.address, server.port) < 0 || send(socket, v6, request, '', 0) < 0
      ? -1
      : recvStart(socket, v6);
    if (started < 0) {
      refused();
      return release;
    }
    const read = (): void => {
      recv(socket, started).then(({ 0: status, 1: bytes }) => {
        if (closed) return;
        // What the port's refusal comes back as.
        if (status < 0) fail('ECONNREFUSED');
        else if (!reply(Buffer.from(bytes.buffer, bytes.byteOffset, bytes.length))) read();
      });
    };
    read();
    return release;
  }

  #stream(server: Server, request: Buffer, reply: (bytes: Buffer) => boolean, fail: (failure: string) => void): () => void {
    const net = (require('node:net') as { default: typeof netModule }).default;
    const socket = net.connect({ host: server.address, port: server.port });
    let received: Buffer = Buffer.alloc(0);
    const length = Buffer.alloc(2);
    length.writeUInt16BE(request.length, 0);
    socket.write(Buffer.concat([length, request]));
    socket.on('data', (chunk: Buffer) => {
      received = Buffer.concat([received, chunk]);
      if (received.length < 2 || received.length < 2 + received.readUInt16BE(0)) return;
      if (!reply(received.subarray(2, 2 + received.readUInt16BE(0)))) fail('EBADRESP');
    });
    socket.on('error', () => fail('ECONNREFUSED'));
    socket.on('end', () => fail('ECONNREFUSED'));
    return () => {
      socket.destroy();
    };
  }
}

/** Runs `req`'s `oncomplete`; for a callback of the event loop, which may throw. */
function complete<Args extends unknown[]>(
  req: ReqWrap,
  oncomplete: ((...args: Args) => void) | null | undefined,
  ...args: Args
): void {
  enterNativeScope(req.made, req);
  let failed = true;
  try {
    if (oncomplete != null) ReflectApply(oncomplete, req, args);
    failed = false;
  } finally {
    if (failed) failNativeScope();
    else leaveNativeScope(false);
    destroyNativeResource(req.made!);
  }
}

class ReqWrap {
  declare made: NativeResource | undefined;

  constructor(type: string) {
    ObjectDefineProperty(this, 'made', { __proto__: null, value: newNativeResource(this, type) } as PropertyDescriptor);
  }
}

/** Node's `GetAddrInfoReqWrap`: the request `dns.lookup` hands to `getaddrinfo`. */
class GetAddrInfoReqWrap extends ReqWrap {
  declare oncomplete: ((error: number, addresses: string[] | null) => void) | null;

  constructor() {
    super('GETADDRINFOREQWRAP');
  }
}

class GetNameInfoReqWrap extends ReqWrap {
  declare oncomplete: ((error: number | Refusal, hostname: string | null, service: string | null) => void) | null;

  constructor() {
    super('GETNAMEINFOREQWRAP');
  }
}

/** Node's `QueryReqWrap`: one query of a channel. */
class QueryReqWrap extends ReqWrap {
  declare oncomplete: ((error: string | number | Refusal, result?: unknown, ttls?: number[]) => void) | null;

  constructor() {
    super('QUERYWRAP');
  }
}

/** The addresses of one family, or of both, in the order asked for. */
function ordered(addresses: string[], families: number[], order: number): string[] {
  if (order === DNS_ORDER_VERBATIM) return addresses;
  const first = order === DNS_ORDER_IPV4_FIRST ? 4 : 6;
  const front: string[] = [];
  const back: string[] = [];
  for (let i = 0; i < addresses.length; i++) {
    ArrayPrototypePush(families[i] === first ? front : back, addresses[i]);
  }
  return [...new SafeArrayIterator(front), ...new SafeArrayIterator(back)];
}

function getaddrinfo(req: GetAddrInfoReqWrap, hostname: string, family: number, hints: number, order: number): number | Refusal {
  // `AI_V4MAPPED`: a name without an IPv6 address gives its IPv4 ones as such.
  const mapped = family === 6 && (hints & AI_V4MAPPED) !== 0;
  let started: ReturnType<typeof hostLookup>;
  try {
    started = hostLookup(asciiName(hostname), mapped ? 0 : family);
  } catch (error) {
    return refusal(error);
  }
  started.then(
    ({ 0: errno, 1: addresses, 2: families }) => setCompleted(() => {
      if (errno !== 0) {
        complete(req, req.oncomplete, errno, null);
        return;
      }
      let found = ordered(addresses, families, order);
      if (mapped) {
        const six = ArrayPrototypeIndexOf(families, 6) !== -1;
        const all: string[] = [];
        for (let i = 0; i < addresses.length; i++) {
          if (families[i] === 6) ArrayPrototypePush(all, addresses[i]);
          else if (!six || (hints & AI_ALL) !== 0) ArrayPrototypePush(all, `::ffff:${addresses[i]}`);
        }
        found = all;
      }
      complete(req, req.oncomplete, found.length === 0 ? UV_EAI_NODATA : 0, found);
    }),
    () => setCompleted(() => complete(req, req.oncomplete, UV_EAI_NONAME, null)),
  );
  return 0;
}

/** `uv_getnameinfo` with `NI_NAMEREQD`: `/etc/hosts`, then a `PTR` query. */
function getnameinfo(req: GetNameInfoReqWrap, address: string, port: number): number {
  const bytes = addressBytes(address);
  if (bytes === null) return UV_EINVAL;
  const error = refused(address);
  if (error !== undefined) {
    complete(req, req.oncomplete, error, null, null);
    return 0;
  }
  const named = (name: string): void => complete(req, req.oncomplete, 0, name, serviceName(port));
  const listed = hostsNames(bytes);
  if (listed !== null) {
    setImmediate(named, listed[0]);
    return 0;
  }
  const config = systemConfig();
  const asking = { servers: config.servers, timeout: config.timeout, tries: config.tries, maxTimeout: 0, local4: '', local6: '' };
  new Query(asking, Type.PTR, reverseName(bytes), (found) => {
    setImmediate(() => {
      if (found.error === null) named((found.result as string[])[0]);
      else complete(req, req.oncomplete, UV_EAI_NONAME, null, null);
    });
  });
  return 0;
}

/** Node's `ChannelWrap`: the servers of one resolver and its queries. */
class ChannelWrap {
  #servers: Server[];
  #timeout: number;
  #tries: number;
  #maxTimeout: number;
  #local4 = '';
  #local6 = '';
  #pending = new SafeSet<Query>();

  constructor(timeout: number, tries: number, maxTimeout: number) {
    const config = systemConfig();
    this.#servers = config.servers;
    this.#timeout = timeout > 0 ? timeout : config.timeout;
    this.#tries = tries > 0 ? tries : config.tries;
    this.#maxTimeout = maxTimeout;
    newNativeResource(this, 'DNSCHANNEL');
  }

  #asking(): Asking {
    return {
      servers: this.#servers,
      timeout: this.#timeout,
      tries: this.#tries,
      maxTimeout: this.#maxTimeout,
      local4: this.#local4,
      local6: this.#local6,
    };
  }

  #query(req: QueryReqWrap, type: Type, name: string): number {
    return this.#refuses(req, name) ? 0 : this.#ask(req, type, name);
  }

  /** Whether the permission model refuses a query, which is told of it as of an answer. */
  #refuses(req: QueryReqWrap, name: string): boolean {
    const error = refused(name);
    if (error === undefined) return false;
    setImmediate(() => complete(req, req.oncomplete, error));
    return true;
  }

  #ask(req: QueryReqWrap, type: Type, name: string): number {
    let query: Query | undefined;
    query = new Query(this.#asking(), type, asciiName(name), (found) => {
      this.#pending.delete(query!);
      // c-ares's answer reaches JavaScript in a later turn of the loop.
      setImmediate(() => {
        if (found.error !== null) complete(req, req.oncomplete, found.error);
        else if (found.ttls !== undefined) complete(req, req.oncomplete, 0, found.result, found.ttls);
        else complete(req, req.oncomplete, 0, found.result);
      });
    });
    this.#pending.add(query);
    return 0;
  }

  queryAny(req: QueryReqWrap, name: string): number {
    return this.#query(req, Type.ANY, name);
  }

  queryA(req: QueryReqWrap, name: string): number {
    return this.#query(req, Type.A, name);
  }

  queryAaaa(req: QueryReqWrap, name: string): number {
    return this.#query(req, Type.AAAA, name);
  }

  queryCaa(req: QueryReqWrap, name: string): number {
    return this.#query(req, Type.CAA, name);
  }

  queryCname(req: QueryReqWrap, name: string): number {
    return this.#query(req, Type.CNAME, name);
  }

  queryMx(req: QueryReqWrap, name: string): number {
    return this.#query(req, Type.MX, name);
  }

  queryNs(req: QueryReqWrap, name: string): number {
    return this.#query(req, Type.NS, name);
  }

  queryTlsa(req: QueryReqWrap, name: string): number {
    return this.#query(req, Type.TLSA, name);
  }

  queryTxt(req: QueryReqWrap, name: string): number {
    return this.#query(req, Type.TXT, name);
  }

  querySrv(req: QueryReqWrap, name: string): number {
    return this.#query(req, Type.SRV, name);
  }

  queryPtr(req: QueryReqWrap, name: string): number {
    return this.#query(req, Type.PTR, name);
  }

  queryNaptr(req: QueryReqWrap, name: string): number {
    return this.#query(req, Type.NAPTR, name);
  }

  querySoa(req: QueryReqWrap, name: string): number {
    return this.#query(req, Type.SOA, name);
  }

  /** The names of an address: those of `/etc/hosts` beyond the first, else its `PTR` records. */
  getHostByAddr(req: QueryReqWrap, address: string): number {
    if (this.#refuses(req, address)) return 0;
    const bytes = addressBytes(address);
    if (bytes === null) return UV_EINVAL;
    const listed = hostsNames(bytes);
    if (listed === null) return this.#ask(req, Type.PTR, reverseName(bytes));
    setImmediate(() => {
      const aliases: string[] = [];
      for (let i = 1; i < listed.length; i++) ArrayPrototypePush(aliases, listed[i]);
      complete(req, req.oncomplete, 0, aliases);
    });
    return 0;
  }

  getServers(): [string, number][] {
    return ArrayPrototypeMap(this.#servers, ({ address, port }: Server): [string, number] => [address, port]);
  }

  setServers(servers: [family: number, address: string, port: number][]): number {
    if (this.#pending.size !== 0) return DNS_ESETSRVPENDING;
    const parsed: Server[] = [];
    for (let i = 0; i < servers.length; i++) {
      const { 0: family, 1: address, 2: port } = servers[i];
      const bytes = addressBytes(address);
      if (bytes === null) return ARES_EBADSTR;
      ArrayPrototypePush(parsed, { address: addressText(bytes, 0, bytes.length), family, port });
    }
    this.#servers = parsed;
    return 0;
  }

  setLocalAddress(first: string, second?: string): void {
    const one = isIP(first);
    if (one === 0) throw invalidAddress('Invalid IP address.');
    const two = second === undefined ? 0 : isIP(second);
    if (second !== undefined) {
      if (two === 0) throw invalidAddress('Invalid IP address.');
      if (one === two) throw invalidAddress(`Cannot specify two IPv${one} addresses.`);
    }
    this.#local4 = one === 4 ? first : two === 4 ? second! : '';
    this.#local6 = one === 6 ? first : two === 6 ? second! : '';
  }

  cancel(): void {
    const pending = [...new SafeArrayIterator([...this.#pending])];
    for (let i = 0; i < pending.length; i++) pending[i].cancel();
  }
}

/** The C++ side's `ERR_INVALID_ARG_VALUE`, whose message is the whole text. */
function invalidAddress(message: string): Error {
  const error: Error & { code?: string } = new TypeError(message);
  error.code = 'ERR_INVALID_ARG_VALUE';
  return error;
}

const messages = [
  'Successful completion',
  'DNS server returned answer with no data',
  'DNS server claims query was misformatted',
  'DNS server returned general failure',
  'Domain name not found',
  'DNS server does not implement requested operation',
  'DNS server refused query',
  'Misformatted DNS query',
  'Misformatted domain name',
  'Unsupported address family',
  'Misformatted DNS reply',
  'Could not contact DNS servers',
  'Timeout while contacting DNS servers',
  'End of file',
  'Error reading file',
  'Out of memory',
  'Channel is being destroyed',
  'Misformatted string',
];

function strerror(code: number): string {
  return code === DNS_ESETSRVPENDING ? 'There are pending queries.' : messages[code] ?? 'unknown';
}

/** The address as `uv_inet_ntop` writes it, `undefined` for what is none. */
function canonicalizeIP(address: string): string | undefined {
  if (!StringPrototypeStartsWith(`${address}`, '[')) {
    const bytes = addressBytes(`${address}`);
    if (bytes !== null) return addressText(bytes, 0, bytes.length);
  }
  return undefined;
}

function convertIpv6StringToBuffer(address: string): Buffer {
  const bytes = addressBytes(address);
  if (bytes === null || bytes.length !== 16) throw new Error('Invalid IPv6 address');
  return Buffer.from(bytes);
}

/** The object `internalBinding('cares_wrap')` returns. */
const cares = {
  getaddrinfo,
  getnameinfo,
  canonicalizeIP,
  convertIpv6StringToBuffer,
  strerror,
  ChannelWrap,
  GetAddrInfoReqWrap,
  GetNameInfoReqWrap,
  QueryReqWrap,
  AI_ADDRCONFIG,
  AI_ALL,
  AI_V4MAPPED,
  DNS_ORDER_VERBATIM,
  DNS_ORDER_IPV4_FIRST,
  DNS_ORDER_IPV6_FIRST,
};

export { cares };
export { cares as 'module.exports' };
export default cares;
