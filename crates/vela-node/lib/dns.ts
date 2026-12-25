// Ported from Node.js v26.12.1, lib/dns.js (MIT: see crates/vela-node/LICENSE).
// `node:dns`: the system's lookups, and the resolvers that ask name servers.

import { Resolver } from 'node:internal/dns/callback_resolver';
import { dnsPromises, Resolver as PromiseResolver } from 'node:internal/dns/promises';
import {
  bindDefaultResolver,
  errorCodes,
  getDefaultResultOrder,
  setDefaultResolver,
  setDefaultResultOrder,
  validateHints,
  validDnsOrders,
  validFamilies,
  type ResolverOptions,
  type ResultOrder,
} from 'node:internal/dns/utils';
import { codes, DNSException } from 'node:internal/errors';
import { isIP } from 'node:internal/net';
import { hasObserver, startPerf, stopPerf, type PerfContext } from 'node:internal/perf/observe';
import { customPromisifyArgs } from 'node:internal/util';
import {
  validateBoolean,
  validateFunction,
  validateNumber,
  validateOneOf,
  validatePort,
  validateString,
  validateStringWithoutNullBytes,
} from 'node:internal/validators';
import cares from 'vela:node/cares_wrap';
import type { Refusal } from 'vela:node/refusal';

const { ERR_INVALID_ARG_TYPE, ERR_INVALID_ARG_VALUE, ERR_MISSING_ARGS } = codes;

const {
  ArrayPrototypeMap,
  ObjectDefineProperty,
  Symbol,
} = primordials;

const {
  GetAddrInfoReqWrap,
  GetNameInfoReqWrap,
  DNS_ORDER_VERBATIM,
  DNS_ORDER_IPV4_FIRST,
  DNS_ORDER_IPV6_FIRST,
} = cares;

const kPerfHooksDnsLookupContext: unique symbol = Symbol('kPerfHooksDnsLookupContext') as typeof kPerfHooksDnsLookupContext;
const kPerfHooksDnsLookupServiceContext: unique symbol = Symbol('kPerfHooksDnsLookupServiceContext') as typeof kPerfHooksDnsLookupServiceContext;

interface LookupAddress {
  address: string;
  family: number;
}

interface LookupOptions {
  family?: number | 'IPv4' | 'IPv6';
  hints?: number;
  all?: boolean;
  order?: ResultOrder;
  verbatim?: boolean;
}

type LookupCallback = (err: Error | null, address?: string | LookupAddress[], family?: number) => void;

type LookupReq = InstanceType<typeof GetAddrInfoReqWrap> & {
  callback: LookupCallback;
  family: number;
  hostname: string;
  [kPerfHooksDnsLookupContext]?: PerfContext;
};

function onlookup(this: LookupReq, err: number, addresses: string[] | null): void {
  if (err || addresses === null) {
    return this.callback(new DNSException(err, 'getaddrinfo', this.hostname));
  }
  this.callback(null, addresses[0], this.family || isIP(addresses[0]));
  if (this[kPerfHooksDnsLookupContext] && hasObserver('dns')) {
    stopPerf(this, kPerfHooksDnsLookupContext, { detail: { addresses } });
  }
}

function onlookupall(this: LookupReq, err: number, addresses: string[] | null): void {
  if (err || addresses === null) {
    return this.callback(new DNSException(err, 'getaddrinfo', this.hostname));
  }

  const family = this.family;
  const found = ArrayPrototypeMap(addresses, (address: string) => ({ address, family: family || isIP(address) }));

  this.callback(null, found);
  if (this[kPerfHooksDnsLookupContext] && hasObserver('dns')) {
    stopPerf(this, kPerfHooksDnsLookupContext, { detail: { addresses: found } });
  }
}

// Easy DNS A/AAAA look up
// lookup(hostname, [options,] callback)
function lookup(hostname: string, options?: unknown, callback?: LookupCallback): object {
  let hints = 0;
  let family = 0;
  let all = false;
  let dnsOrder = getDefaultResultOrder();

  // Parse arguments
  if (hostname) {
    validateStringWithoutNullBytes(hostname, 'hostname');
  }

  if (typeof options === 'function') {
    callback = options as LookupCallback;
    family = 0;
  } else if (typeof options === 'number') {
    validateFunction(callback, 'callback');

    validateOneOf(options, 'family', validFamilies);
    // Coerce -0 to +0.
    family = options + 0;
  } else if (options !== undefined && typeof options !== 'object') {
    validateFunction(arguments.length === 2 ? options : callback, 'callback');
    throw new ERR_INVALID_ARG_TYPE('options', ['integer', 'object'], options);
  } else {
    validateFunction(callback, 'callback');
    const given = options as LookupOptions | null | undefined;

    if (given?.hints != null) {
      validateNumber(given.hints, 'options.hints');
      hints = given.hints >>> 0;
      validateHints(hints);
    }
    if (given?.family != null) {
      switch (given.family) {
        case 'IPv4':
          family = 4;
          break;
        case 'IPv6':
          family = 6;
          break;
        default:
          validateOneOf(given.family, 'options.family', validFamilies);
          // Coerce -0 to +0.
          family = given.family + 0;
          break;
      }
    }
    if (given?.all != null) {
      validateBoolean(given.all, 'options.all');
      all = given.all;
    }
    if (given?.verbatim != null) {
      validateBoolean(given.verbatim, 'options.verbatim');
      dnsOrder = given.verbatim ? 'verbatim' : 'ipv4first';
    }
    if (given?.order != null) {
      validateOneOf(given.order, 'options.order', validDnsOrders);
      dnsOrder = given.order;
    }
  }

  if (!hostname) {
    throw new ERR_INVALID_ARG_VALUE('hostname', hostname, 'must be a non-empty string');
  }

  const done = callback!;
  const matchedFamily = isIP(hostname);
  if (matchedFamily) {
    if (all) {
      process.nextTick(done, null, [{ address: hostname, family: matchedFamily }]);
    } else {
      process.nextTick(done, null, hostname, matchedFamily);
    }
    return {};
  }

  const req = new GetAddrInfoReqWrap() as LookupReq;
  req.callback = done;
  req.family = family;
  req.hostname = hostname;
  req.oncomplete = all ? onlookupall : onlookup;

  let order = DNS_ORDER_VERBATIM;

  if (dnsOrder === 'ipv4first') {
    order = DNS_ORDER_IPV4_FIRST;
  } else if (dnsOrder === 'ipv6first') {
    order = DNS_ORDER_IPV6_FIRST;
  }

  // The member of the object, which a test may have replaced since.
  const err = cares.getaddrinfo(req, hostname, family, hints, order);
  if (err) {
    process.nextTick(done, new DNSException(err, 'getaddrinfo', hostname));
    return {};
  }
  if (hasObserver('dns')) {
    const detail = {
      hostname,
      family,
      hints,
      verbatim: order === DNS_ORDER_VERBATIM,
      order: dnsOrder,
    };

    startPerf(req, kPerfHooksDnsLookupContext, { type: 'dns', name: 'lookup', detail });
  }
  return req;
}

ObjectDefineProperty(lookup, customPromisifyArgs,
  { __proto__: null, value: ['address', 'family'], enumerable: false } as PropertyDescriptor);

type ServiceCallback = (err: Error | null, hostname?: string | null, service?: string | null) => void;

type LookupServiceReq = InstanceType<typeof GetNameInfoReqWrap> & {
  callback: ServiceCallback;
  hostname: string;
  port: number;
  [kPerfHooksDnsLookupServiceContext]?: PerfContext;
};

function onlookupservice(this: LookupServiceReq, err: number | Refusal, hostname: string | null, service: string | null): void {
  if (err) return this.callback(new DNSException(err, 'getnameinfo', this.hostname));

  this.callback(null, hostname, service);
  if (this[kPerfHooksDnsLookupServiceContext] && hasObserver('dns')) {
    stopPerf(this, kPerfHooksDnsLookupServiceContext, { detail: { hostname, service } });
  }
}

function lookupService(address: string, port: number, callback: ServiceCallback): object {
  if (arguments.length !== 3) throw new ERR_MISSING_ARGS('address', 'port', 'callback');

  validateString(address, 'address');

  if (isIP(address) === 0) throw new ERR_INVALID_ARG_VALUE('address', address);

  validatePort(port);

  validateFunction(callback, 'callback');

  // Coerce -0 to +0.
  port = +port + 0;

  const req = new GetNameInfoReqWrap() as LookupServiceReq;
  req.callback = callback;
  req.hostname = address;
  req.port = port;
  req.oncomplete = onlookupservice;

  const err = cares.getnameinfo(req, address, port);
  if (err) throw new DNSException(err, 'getnameinfo', address);
  if (hasObserver('dns')) {
    startPerf(req, kPerfHooksDnsLookupServiceContext, {
      type: 'dns',
      name: 'lookupService',
      detail: {
        host: address,
        port,
      },
    });
  }
  return req;
}

ObjectDefineProperty(lookupService, customPromisifyArgs,
  { __proto__: null, value: ['hostname', 'service'], enumerable: false } as PropertyDescriptor);

/** The query methods of the default resolver, bound to it. */
type Bound = Record<
  | 'getServers' | 'resolve' | 'resolve4' | 'resolve6' | 'resolveAny' | 'resolveCaa' | 'resolveCname' | 'resolveMx'
  | 'resolveNaptr' | 'resolveNs' | 'resolvePtr' | 'resolveSoa' | 'resolveSrv' | 'resolveTlsa' | 'resolveTxt' | 'reverse',
  (...args: unknown[]) => unknown
> & { promises: typeof dnsPromises };

function setServers(servers: string[]): void {
  const resolver = new Resolver();

  resolver.setServers(servers);
  setDefaultResolver(resolver);
  bindDefaultResolver(dns, Resolver.prototype);
  bindDefaultResolver(dnsPromises, PromiseResolver.prototype);
}

const base = {
  lookup,
  lookupService,

  Resolver,
  getDefaultResultOrder,
  setDefaultResultOrder,
  setServers,

  // uv_getaddrinfo flags
  ADDRCONFIG: cares.AI_ADDRCONFIG,
  ALL: cares.AI_ALL,
  V4MAPPED: cares.AI_V4MAPPED,

  // ERROR CODES
  ...errorCodes,
};
const dns = base as typeof base & Bound;

bindDefaultResolver(dns, Resolver.prototype);
dns.promises = dnsPromises;

export default dns;
export { dns as 'module.exports' };
export {
  lookup,
  lookupService,
  Resolver,
  getDefaultResultOrder,
  setDefaultResultOrder,
  setServers,
  dnsPromises as promises,
};
export const {
  getServers,
  resolve,
  resolve4,
  resolve6,
  resolveAny,
  resolveCaa,
  resolveCname,
  resolveMx,
  resolveNaptr,
  resolveNs,
  resolvePtr,
  resolveSoa,
  resolveSrv,
  resolveTlsa,
  resolveTxt,
  reverse,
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
} = dns;
export type { LookupAddress, LookupOptions, ResolverOptions };
