import {
  UVException,
  codes,
} from 'node:internal/errors';
import { isIP } from 'node:internal/net';
import { customPromisifyArgs } from 'node:internal/util';
import {
  validateArray,
  validateBoolean,
  validateFunction,
  validateInt32,
  validateObject,
  validateOneOf,
  validatePort,
  validateString,
} from 'node:internal/validators';
import {
  lookup as hostLookup,
  lookupService as hostLookupService,
} from 'vela:node/dns';

const {
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ObjectDefineProperty,
  Promise,
  StringPrototypeIncludes,
} = primordials;

const {
  ERR_DNS_SET_SERVERS_FAILED,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_IP_ADDRESS,
  ERR_MISSING_ARGS,
} = codes;

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

const ADDRCONFIG = 1024;
const V4MAPPED = 2048;
const ALL = 16;

const NODATA = 'ENODATA';
const FORMERR = 'EFORMERR';
const SERVFAIL = 'ESERVFAIL';
const NOTFOUND = 'ENOTFOUND';
const NOTIMP = 'ENOTIMP';
const REFUSED = 'EREFUSED';
const BADQUERY = 'EBADQUERY';
const BADNAME = 'EBADNAME';
const BADFAMILY = 'EBADFAMILY';
const BADRESP = 'EBADRESP';
const CONNREFUSED = 'ECONNREFUSED';
const TIMEOUT = 'ETIMEOUT';
const EOF = 'EOF';
const FILE = 'EFILE';
const NOMEM = 'ENOMEM';
const DESTRUCTION = 'EDESTRUCTION';
const BADSTR = 'EBADSTR';
const BADFLAGS = 'EBADFLAGS';
const NONAME = 'ENONAME';
const BADHINTS = 'EBADHINTS';
const NOTINITIALIZED = 'ENOTINITIALIZED';
const LOADIPHLPAPI = 'ELOADIPHLPAPI';
const ADDRGETNETWORKPARAMS = 'EADDRGETNETWORKPARAMS';
const CANCELLED = 'ECANCELLED';

type ResultOrder = 'ipv4first' | 'ipv6first' | 'verbatim';
const VALID_ORDERS: ResultOrder[] = ['ipv4first', 'ipv6first', 'verbatim'];

let defaultResultOrder: ResultOrder = 'verbatim';

function getDefaultResultOrder(): ResultOrder {
  return defaultResultOrder;
}

function setDefaultResultOrder(order: ResultOrder): void {
  validateOneOf(order, 'dnsOrder', VALID_ORDERS);
  defaultResultOrder = order;
}

export interface LookupAddress {
  address: string;
  family: number;
}

export interface LookupOptions {
  family?: number | 'IPv4' | 'IPv6';
  hints?: number;
  all?: boolean;
  order?: ResultOrder;
  verbatim?: boolean;
}

function makeDnsError(code: string, syscall: string, hostname?: string): Error {
  const err = new Error(
    hostname ? `${syscall} ${code} ${hostname}` : `${syscall} ${code}`,
  ) as Error & { code?: string; syscall?: string; hostname?: string };
  err.code = code;
  err.syscall = syscall;
  if (hostname !== undefined) {
    err.hostname = hostname;
  }
  return err;
}

function parseLookupOptions(
  options: number | LookupOptions | undefined,
): { family: number; all: boolean; order: ResultOrder } {
  let family = 0;
  let all = false;
  let order: ResultOrder = defaultResultOrder;

  if (options === undefined || options === null) {
    return { family, all, order };
  }
  if (typeof options === 'number') {
    if (options !== 0 && options !== 4 && options !== 6) {
      throw new ERR_INVALID_ARG_VALUE('options.family', options, 'must be one of: 0, 4, 6');
    }
    return { family: options, all, order };
  }
  if (typeof options !== 'object') {
    throw new ERR_INVALID_ARG_TYPE('options', ['integer', 'object'], options);
  }
  if (options.family !== undefined) {
    if (options.family === 'IPv4' || options.family === 4) {
      family = 4;
    } else if (options.family === 'IPv6' || options.family === 6) {
      family = 6;
    } else if (options.family === 0) {
      family = 0;
    } else {
      throw new ERR_INVALID_ARG_VALUE('options.family', options.family, 'must be one of: 0, 4, 6, "IPv4", "IPv6"');
    }
  }
  if (options.hints !== undefined) {
    validateInt32(options.hints, 'options.hints');
    const validMask = ADDRCONFIG | V4MAPPED | ALL;
    if ((options.hints & ~validMask) !== 0) {
      throw new ERR_INVALID_ARG_VALUE('options.hints', options.hints);
    }
  }
  if (options.all !== undefined) {
    validateBoolean(options.all, 'options.all');
    all = options.all;
  }
  if (options.verbatim !== undefined && options.order !== undefined) {
    throw new ERR_INVALID_ARG_VALUE('options.verbatim', options.verbatim, 'cannot be used with options.order');
  }
  if (options.verbatim !== undefined) {
    validateBoolean(options.verbatim, 'options.verbatim');
    order = options.verbatim ? 'verbatim' : 'ipv4first';
  } else if (options.order !== undefined) {
    validateOneOf(options.order, 'options.order', VALID_ORDERS);
    order = options.order;
  }
  return { family, all, order };
}

function sortResults(addrs: string[], fams: number[], order: ResultOrder): LookupAddress[] {
  const list: LookupAddress[] = [];
  for (let i = 0; i < addrs.length; i++) {
    ArrayPrototypePush(list, { address: addrs[i], family: fams[i] });
  }
  if (order === 'ipv4first') {
    const v4: LookupAddress[] = [];
    const v6: LookupAddress[] = [];
    for (let i = 0; i < list.length; i++) {
      if (list[i].family === 4) ArrayPrototypePush(v4, list[i]);
      else ArrayPrototypePush(v6, list[i]);
    }
    return [...v4, ...v6];
  }
  if (order === 'ipv6first') {
    const v4: LookupAddress[] = [];
    const v6: LookupAddress[] = [];
    for (let i = 0; i < list.length; i++) {
      if (list[i].family === 6) ArrayPrototypePush(v6, list[i]);
      else ArrayPrototypePush(v4, list[i]);
    }
    return [...v6, ...v4];
  }
  return list;
}

type LookupCallback = (
  err: Error | null,
  address?: string | LookupAddress[] | null,
  family?: number,
) => void;

function lookup(
  hostname: string,
  options?: number | LookupOptions | LookupCallback,
  callback?: LookupCallback,
): void {
  let opts: number | LookupOptions | undefined;
  let cb: LookupCallback;

  if (typeof options === 'function') {
    cb = options;
    opts = undefined;
  } else {
    opts = options;
    cb = callback!;
  }
  validateFunction(cb, 'callback');

  if (hostname !== null && hostname !== undefined && typeof hostname !== 'string') {
    throw new ERR_INVALID_ARG_TYPE('hostname', 'string', hostname);
  }
  const parsed = parseLookupOptions(opts);

  if (!hostname) {
    process.nextTick(() => {
      if (parsed.all) {
        cb(null, []);
      } else {
        cb(null, null, parsed.family === 6 ? 6 : 4);
      }
    });
    return;
  }

  hostLookup(hostname, parsed.family).then(
    ([errno, addrs, fams]) => {
      try {
        if (errno !== 0 || addrs.length === 0) {
          const err = makeDnsError(NOTFOUND, 'getaddrinfo', hostname);
          cb(err);
          return;
        }
        const sorted = sortResults(addrs, fams, parsed.order);
        if (parsed.all) {
          cb(null, sorted);
        } else {
          cb(null, sorted[0].address, sorted[0].family);
        }
      } catch (err) {
        process.nextTick(() => {
          throw err;
        });
      }
    },
    (err: unknown) => {
      try {
        cb(err as Error);
      } catch (e) {
        process.nextTick(() => {
          throw e;
        });
      }
    },
  );
}

ObjectDefineProperty(lookup, customPromisifyArgs, {
  __proto__: null,
  value: ['address', 'family'],
  enumerable: false,
});

function lookupService(
  address: string,
  port: number,
  callback: (err: Error | null, hostname?: string, service?: string) => void,
): void {
  if (arguments.length !== 3) {
    throw new ERR_MISSING_ARGS('address', 'port', 'callback');
  }
  validateString(address, 'address');
  if (isIP(address) === 0) {
    throw new ERR_INVALID_ARG_VALUE('address', address);
  }
  const portNum = validatePort(port, 'port');
  validateFunction(callback, 'callback');

  hostLookupService(address, portNum).then(
    ([errno, hostname, service]) => {
      try {
        if (errno !== 0) {
          callback(new UVException({ errno, syscall: 'getnameinfo' }));
        } else {
          callback(null, hostname, service);
        }
      } catch (err) {
        process.nextTick(() => {
          throw err;
        });
      }
    },
    (err: unknown) => {
      try {
        callback(err as Error);
      } catch (e) {
        process.nextTick(() => {
          throw e;
        });
      }
    },
  );
}

ObjectDefineProperty(lookupService, customPromisifyArgs, {
  __proto__: null,
  value: ['hostname', 'service'],
  enumerable: false,
});

// ---------------------------------------------------------------------------
// Resolver
// ---------------------------------------------------------------------------

export interface ResolverOptions {
  timeout?: number;
  tries?: number;
  maxTimeout?: number;
}

function validateServerAddress(server: string): void {
  let host = server;
  if (host.startsWith('[')) {
    const close = host.indexOf(']');
    if (close < 0) throw new ERR_DNS_SET_SERVERS_FAILED('Invalid IP', server);
    host = host.slice(1, close);
  } else {
    const firstColon = host.indexOf(':');
    const lastColon = host.lastIndexOf(':');
    if (firstColon > 0 && firstColon === lastColon) {
      host = host.slice(0, firstColon);
    }
  }
  if (isIP(host) === 0) {
    throw new ERR_DNS_SET_SERVERS_FAILED('Invalid IP', server);
  }
}

class Resolver {
  #servers: string[] = ['127.0.0.1'];
  #cancelled = false;

  constructor(options?: ResolverOptions) {
    if (options !== undefined) {
      validateObject(options, 'options');
      if (options.timeout !== undefined) {
        validateInt32(options.timeout, 'options.timeout', -1);
      }
      if (options.tries !== undefined) {
        validateInt32(options.tries, 'options.tries', 1);
      }
      if (options.maxTimeout !== undefined) {
        validateInt32(options.maxTimeout, 'options.maxTimeout', 0);
      }
    }
  }

  getServers(): string[] {
    return ArrayPrototypeSlice(this.#servers);
  }

  setServers(servers: string[]): void {
    validateArray(servers, 'servers');
    const next: string[] = [];
    for (let i = 0; i < servers.length; i++) {
      const s = servers[i];
      validateString(s, `servers[${i}]`);
      validateServerAddress(s);
      ArrayPrototypePush(next, s);
    }
    this.#servers = next;
  }

  setLocalAddress(ipv4?: string, ipv6?: string): void {
    if (ipv4 !== undefined) {
      validateString(ipv4, 'ipv4');
      if (isIP(ipv4) !== 4) {
        throw new ERR_INVALID_IP_ADDRESS(ipv4);
      }
    }
    if (ipv6 !== undefined) {
      validateString(ipv6, 'ipv6');
      if (isIP(ipv6) !== 6) {
        throw new ERR_INVALID_IP_ADDRESS(ipv6);
      }
    }
  }

  cancel(): void {
    this.#cancelled = true;
    void this.#cancelled;
  }

  #resolveHost(
    hostname: string,
    family: number,
    callback: (err: Error | null, addresses?: string[]) => void,
  ): void {
    validateString(hostname, 'hostname');
    validateFunction(callback, 'callback');
    if (StringPrototypeIncludes(hostname, '\0')) {
      throw new ERR_INVALID_ARG_VALUE('hostname', hostname, 'must be a string without null bytes');
    }
    hostLookup(hostname, family).then(
      ([errno, addrs]) => {
        if (errno !== 0 || addrs.length === 0) {
          callback(makeDnsError(NOTFOUND, family === 6 ? 'queryAaaa' : 'queryA', hostname));
        } else {
          callback(null, addrs);
        }
      },
      (err: unknown) => callback(err as Error),
    );
  }

  resolve4(
    hostname: string,
    optionsOrCb: Record<string, unknown> | ((err: Error | null, addresses?: string[]) => void),
    cb?: (err: Error | null, addresses?: string[]) => void,
  ): void {
    const callback = typeof optionsOrCb === 'function' ? optionsOrCb : cb!;
    this.#resolveHost(hostname, 4, callback);
  }

  resolve6(
    hostname: string,
    optionsOrCb: Record<string, unknown> | ((err: Error | null, addresses?: string[]) => void),
    cb?: (err: Error | null, addresses?: string[]) => void,
  ): void {
    const callback = typeof optionsOrCb === 'function' ? optionsOrCb : cb!;
    this.#resolveHost(hostname, 6, callback);
  }

  resolve(
    hostname: string,
    rrtypeOrCb: string | ((err: Error | null, records?: unknown) => void),
    cb?: (err: Error | null, records?: unknown) => void,
  ): void {
    validateString(hostname, 'hostname');
    if (StringPrototypeIncludes(hostname, '\0')) {
      throw new ERR_INVALID_ARG_VALUE('hostname', hostname, 'must be a string without null bytes');
    }
    let rrtype = 'A';
    let callback: (err: Error | null, records?: unknown) => void;
    if (typeof rrtypeOrCb === 'function') {
      callback = rrtypeOrCb;
    } else {
      validateString(rrtypeOrCb, 'rrtype');
      rrtype = rrtypeOrCb;
      callback = cb!;
    }
    validateFunction(callback, 'callback');
    if (rrtype === 'A') {
      this.#resolveHost(hostname, 4, callback);
    } else if (rrtype === 'AAAA') {
      this.#resolveHost(hostname, 6, callback);
    } else {
      process.nextTick(() => callback(makeDnsError(NOTIMP, `query${rrtype}`, hostname)));
    }
  }

  resolveAny(hostname: string, callback: (err: Error | null, ret?: unknown[]) => void): void {
    validateString(hostname, 'hostname');
    validateFunction(callback, 'callback');
    process.nextTick(() => callback(makeDnsError(NOTIMP, 'queryAny', hostname)));
  }

  resolveCname(hostname: string, callback: (err: Error | null, addresses?: string[]) => void): void {
    validateString(hostname, 'hostname');
    validateFunction(callback, 'callback');
    process.nextTick(() => callback(makeDnsError(NOTIMP, 'queryCname', hostname)));
  }

  resolveCaa(hostname: string, callback: (err: Error | null, records?: unknown[]) => void): void {
    validateString(hostname, 'hostname');
    validateFunction(callback, 'callback');
    process.nextTick(() => callback(makeDnsError(NOTIMP, 'queryCaa', hostname)));
  }

  resolveMx(hostname: string, callback: (err: Error | null, addresses?: unknown[]) => void): void {
    validateString(hostname, 'hostname');
    validateFunction(callback, 'callback');
    process.nextTick(() => callback(makeDnsError(NOTIMP, 'queryMx', hostname)));
  }

  resolveNaptr(hostname: string, callback: (err: Error | null, addresses?: unknown[]) => void): void {
    validateString(hostname, 'hostname');
    validateFunction(callback, 'callback');
    process.nextTick(() => callback(makeDnsError(NOTIMP, 'queryNaptr', hostname)));
  }

  resolveNs(hostname: string, callback: (err: Error | null, addresses?: string[]) => void): void {
    validateString(hostname, 'hostname');
    validateFunction(callback, 'callback');
    process.nextTick(() => callback(makeDnsError(NOTIMP, 'queryNs', hostname)));
  }

  resolvePtr(hostname: string, callback: (err: Error | null, addresses?: string[]) => void): void {
    validateString(hostname, 'hostname');
    validateFunction(callback, 'callback');
    process.nextTick(() => callback(makeDnsError(NOTIMP, 'queryPtr', hostname)));
  }

  resolveSoa(hostname: string, callback: (err: Error | null, address?: unknown) => void): void {
    validateString(hostname, 'hostname');
    validateFunction(callback, 'callback');
    process.nextTick(() => callback(makeDnsError(NOTIMP, 'querySoa', hostname)));
  }

  resolveSrv(hostname: string, callback: (err: Error | null, addresses?: unknown[]) => void): void {
    validateString(hostname, 'hostname');
    validateFunction(callback, 'callback');
    process.nextTick(() => callback(makeDnsError(NOTIMP, 'querySrv', hostname)));
  }

  resolveTxt(hostname: string, callback: (err: Error | null, records?: string[][]) => void): void {
    validateString(hostname, 'hostname');
    validateFunction(callback, 'callback');
    process.nextTick(() => callback(makeDnsError(NOTIMP, 'queryTxt', hostname)));
  }

  reverse(ip: string, callback: (err: Error | null, hostnames?: string[]) => void): void {
    validateString(ip, 'ip');
    validateFunction(callback, 'callback');
    if (isIP(ip) === 0) {
      throw new ERR_INVALID_IP_ADDRESS(ip);
    }
    process.nextTick(() => callback(makeDnsError(NOTFOUND, 'getHostByAddr', ip)));
  }
}

const defaultResolver = new Resolver();

function getServers(): string[] {
  return defaultResolver.getServers();
}

function setServers(servers: string[]): void {
  defaultResolver.setServers(servers);
}

// ---------------------------------------------------------------------------
// Promises API
// ---------------------------------------------------------------------------

function lookupPromise(
  hostname: string,
  options?: number | LookupOptions,
): Promise<LookupAddress | LookupAddress[]> {
  return new Promise((resolve, reject) => {
    lookup(hostname, options, (err, address, family) => {
      if (err) {
        reject(err);
      } else if (typeof options === 'object' && options !== null && options.all) {
        resolve(address as LookupAddress[]);
      } else {
        resolve({ address: address as string, family: family! });
      }
    });
  });
}

function lookupServicePromise(
  address: string,
  port: number,
): Promise<{ hostname: string; service: string }> {
  return new Promise((resolve, reject) => {
    lookupService(address, port, (err, hostname, service) => {
      if (err) reject(err);
      else resolve({ hostname: hostname!, service: service! });
    });
  });
}

class PromiseResolver {
  #inner: Resolver;

  constructor(options?: ResolverOptions) {
    this.#inner = new Resolver(options);
  }

  getServers(): string[] {
    return this.#inner.getServers();
  }

  setServers(servers: string[]): void {
    this.#inner.setServers(servers);
  }

  setLocalAddress(ipv4?: string, ipv6?: string): void {
    this.#inner.setLocalAddress(ipv4, ipv6);
  }

  cancel(): void {
    this.#inner.cancel();
  }

  resolve4(hostname: string, options?: Record<string, unknown>): Promise<string[]> {
    return new Promise((resolve, reject) => {
      this.#inner.resolve4(hostname, options ?? {}, (err, addrs) => {
        if (err) reject(err);
        else resolve(addrs!);
      });
    });
  }

  resolve6(hostname: string, options?: Record<string, unknown>): Promise<string[]> {
    return new Promise((resolve, reject) => {
      this.#inner.resolve6(hostname, options ?? {}, (err, addrs) => {
        if (err) reject(err);
        else resolve(addrs!);
      });
    });
  }

  resolve(hostname: string, rrtype?: string): Promise<unknown> {
    return new Promise((resolve, reject) => {
      this.#inner.resolve(hostname, rrtype ?? 'A', (err, records) => {
        if (err) reject(err);
        else resolve(records);
      });
    });
  }

  reverse(ip: string): Promise<string[]> {
    return new Promise((resolve, reject) => {
      this.#inner.reverse(ip, (err, hostnames) => {
        if (err) reject(err);
        else resolve(hostnames!);
      });
    });
  }
}

const defaultPromiseResolver = new PromiseResolver();

const promises = {
  lookup: lookupPromise,
  lookupService: lookupServicePromise,
  Resolver: PromiseResolver,
  getServers,
  setServers,
  getDefaultResultOrder,
  setDefaultResultOrder,
  resolve: (hostname: string, rrtype?: string) => defaultPromiseResolver.resolve(hostname, rrtype),
  resolve4: (hostname: string, options?: Record<string, unknown>) => defaultPromiseResolver.resolve4(hostname, options),
  resolve6: (hostname: string, options?: Record<string, unknown>) => defaultPromiseResolver.resolve6(hostname, options),
  reverse: (ip: string) => defaultPromiseResolver.reverse(ip),
  ADDRCONFIG,
  V4MAPPED,
  ALL,
  NODATA,
  FORMERR,
  SERVFAIL,
  NOTFOUND,
  NOTIMP,
  REFUSED,
  BADQUERY,
  BADNAME,
  BADFAMILY,
  BADRESP,
  CONNREFUSED,
  TIMEOUT,
  EOF,
  FILE,
  NOMEM,
  DESTRUCTION,
  BADSTR,
  BADFLAGS,
  NONAME,
  BADHINTS,
  NOTINITIALIZED,
  LOADIPHLPAPI,
  ADDRGETNETWORKPARAMS,
  CANCELLED,
};


const resolve = defaultResolver.resolve.bind(defaultResolver);
const resolve4 = defaultResolver.resolve4.bind(defaultResolver);
const resolve6 = defaultResolver.resolve6.bind(defaultResolver);
const resolveAny = defaultResolver.resolveAny.bind(defaultResolver);
const resolveCname = defaultResolver.resolveCname.bind(defaultResolver);
const resolveCaa = defaultResolver.resolveCaa.bind(defaultResolver);
const resolveMx = defaultResolver.resolveMx.bind(defaultResolver);
const resolveNaptr = defaultResolver.resolveNaptr.bind(defaultResolver);
const resolveNs = defaultResolver.resolveNs.bind(defaultResolver);
const resolvePtr = defaultResolver.resolvePtr.bind(defaultResolver);
const resolveSoa = defaultResolver.resolveSoa.bind(defaultResolver);
const resolveSrv = defaultResolver.resolveSrv.bind(defaultResolver);
const resolveTxt = defaultResolver.resolveTxt.bind(defaultResolver);
const reverse = defaultResolver.reverse.bind(defaultResolver);

export {
  lookup,
  lookupService,
  Resolver,
  getServers,
  setServers,
  getDefaultResultOrder,
  setDefaultResultOrder,
  resolve,
  resolve4,
  resolve6,
  resolveAny,
  resolveCname,
  resolveCaa,
  resolveMx,
  resolveNaptr,
  resolveNs,
  resolvePtr,
  resolveSoa,
  resolveSrv,
  resolveTxt,
  reverse,
  promises,
  ADDRCONFIG,
  V4MAPPED,
  ALL,
  NODATA,
  FORMERR,
  SERVFAIL,
  NOTFOUND,
  NOTIMP,
  REFUSED,
  BADQUERY,
  BADNAME,
  BADFAMILY,
  BADRESP,
  CONNREFUSED,
  TIMEOUT,
  EOF,
  FILE,
  NOMEM,
  DESTRUCTION,
  BADSTR,
  BADFLAGS,
  NONAME,
  BADHINTS,
  NOTINITIALIZED,
  LOADIPHLPAPI,
  ADDRGETNETWORKPARAMS,
  CANCELLED,
};


const dnsExports = {
  lookup,
  lookupService,
  Resolver,
  getServers,
  setServers,
  getDefaultResultOrder,
  setDefaultResultOrder,
  resolve,
  resolve4,
  resolve6,
  resolveAny,
  resolveCname,
  resolveCaa,
  resolveMx,
  resolveNaptr,
  resolveNs,
  resolvePtr,
  resolveSoa,
  resolveSrv,
  resolveTxt,
  reverse,
  promises,
  ADDRCONFIG,
  V4MAPPED,
  ALL,
  NODATA,
  FORMERR,
  SERVFAIL,
  NOTFOUND,
  NOTIMP,
  REFUSED,
  BADQUERY,
  BADNAME,
  BADFAMILY,
  BADRESP,
  CONNREFUSED,
  TIMEOUT,
  EOF,
  FILE,
  NOMEM,
  DESTRUCTION,
  BADSTR,
  BADFLAGS,
  NONAME,
  BADHINTS,
  NOTINITIALIZED,
  ADDRGETNETWORKPARAMS,
  CANCELLED,
};

export { dnsExports as 'module.exports' };
export default dnsExports;

