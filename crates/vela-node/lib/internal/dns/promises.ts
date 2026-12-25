// Ported from Node.js v26.12.1, lib/internal/dns/promises.js (MIT: see crates/vela-node/LICENSE).

import {
  bindDefaultResolver,
  createResolverClass,
  errorCodes,
  getDefaultResultOrder,
  setDefaultResolver,
  setDefaultResultOrder,
  validateHints,
  validDnsOrders,
  validFamilies,
  type BindingName,
  type QueryMethod,
  type ResolverBase,
  type ResultOrder,
} from 'node:internal/dns/utils';
import { codes, DNSException } from 'node:internal/errors';
import { isIP } from 'node:internal/net';
import { hasObserver, startPerf, stopPerf, type PerfContext } from 'node:internal/perf/observe';
import {
  validateBoolean,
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
  FunctionPrototypeCall,
  ObjectDefineProperty,
  Promise,
  Symbol,
} = primordials;

// Taken when the module loads, so that a test replaces them before it does.
const {
  getaddrinfo,
  getnameinfo,
  GetAddrInfoReqWrap,
  GetNameInfoReqWrap,
  QueryReqWrap,
  DNS_ORDER_VERBATIM,
  DNS_ORDER_IPV4_FIRST,
  DNS_ORDER_IPV6_FIRST,
} = cares;

const kPerfHooksDnsLookupContext: unique symbol = Symbol('kPerfHooksDnsLookupContext') as typeof kPerfHooksDnsLookupContext;
const kPerfHooksDnsLookupServiceContext: unique symbol = Symbol('kPerfHooksDnsLookupServiceContext') as typeof kPerfHooksDnsLookupServiceContext;
const kPerfHooksDnsLookupResolveContext: unique symbol = Symbol('kPerfHooksDnsLookupResolveContext') as typeof kPerfHooksDnsLookupResolveContext;

interface Settling<Value> {
  resolve: (value: Value) => void;
  reject: (error: Error) => void;
}

interface LookupAddress {
  address: string;
  family: number;
}

type LookupReq = InstanceType<typeof GetAddrInfoReqWrap> & Settling<LookupAddress | LookupAddress[]> & {
  family: number;
  hostname: string;
  [kPerfHooksDnsLookupContext]?: PerfContext;
};

function onlookup(this: LookupReq, err: number, addresses: string[] | null): void {
  if (err || addresses === null) {
    this.reject(new DNSException(err, 'getaddrinfo', this.hostname));
    return;
  }

  const family = this.family || isIP(addresses[0]);
  this.resolve({ address: addresses[0], family });
  if (this[kPerfHooksDnsLookupContext] && hasObserver('dns')) {
    stopPerf(this, kPerfHooksDnsLookupContext, { detail: { addresses } });
  }
}

function onlookupall(this: LookupReq, err: number, addresses: string[] | null): void {
  if (err || addresses === null) {
    this.reject(new DNSException(err, 'getaddrinfo', this.hostname));
    return;
  }

  const family = this.family;
  const found = ArrayPrototypeMap(addresses, (address: string) => ({ address, family: family || isIP(address) }));

  this.resolve(found);
  if (this[kPerfHooksDnsLookupContext] && hasObserver('dns')) {
    stopPerf(this, kPerfHooksDnsLookupContext, { detail: { addresses: found } });
  }
}

/** A promise of the addresses of `hostname`, or of the first one without `all`. */
function createLookupPromise(
  family: number,
  hostname: string,
  all: boolean,
  hints: number,
  dnsOrder: ResultOrder,
): Promise<LookupAddress | LookupAddress[]> {
  return new Promise((resolve, reject) => {
    if (!hostname) {
      reject(new ERR_INVALID_ARG_VALUE('hostname', hostname, 'must be a non-empty string'));
      return;
    }

    const matchedFamily = isIP(hostname);

    if (matchedFamily !== 0) {
      const result = { address: hostname, family: matchedFamily };
      resolve(all ? [result] : result);
      return;
    }

    const req = new GetAddrInfoReqWrap() as LookupReq;

    req.family = family;
    req.hostname = hostname;
    req.oncomplete = all ? onlookupall : onlookup;
    req.resolve = resolve;
    req.reject = reject;

    let order = DNS_ORDER_VERBATIM;

    if (dnsOrder === 'ipv4first') {
      order = DNS_ORDER_IPV4_FIRST;
    } else if (dnsOrder === 'ipv6first') {
      order = DNS_ORDER_IPV6_FIRST;
    }

    const err = getaddrinfo(req, hostname, family, hints, order);

    if (err) {
      reject(new DNSException(err, 'getaddrinfo', hostname));
    } else if (hasObserver('dns')) {
      const detail = {
        hostname,
        family,
        hints,
        verbatim: order === DNS_ORDER_VERBATIM,
        order: dnsOrder,
      };
      startPerf(req, kPerfHooksDnsLookupContext, { type: 'dns', name: 'lookup', detail });
    }
  });
}

interface LookupOptions {
  family?: number;
  hints?: number;
  all?: boolean;
  order?: ResultOrder;
  verbatim?: boolean;
}

/** The addresses of `hostname`, as the system finds them. */
function lookup(hostname: string, options?: number | LookupOptions): Promise<LookupAddress | LookupAddress[]> {
  let hints = 0;
  let family = 0;
  let all = false;
  let dnsOrder = getDefaultResultOrder();

  // Parse arguments
  if (hostname) {
    validateStringWithoutNullBytes(hostname, 'hostname');
  }

  if (typeof options === 'number') {
    validateOneOf(options, 'family', validFamilies);
    // Coerce -0 to +0.
    family = options + 0;
  } else if (options !== undefined && typeof options !== 'object') {
    throw new ERR_INVALID_ARG_TYPE('options', ['integer', 'object'], options);
  } else {
    if (options?.hints != null) {
      validateNumber(options.hints, 'options.hints');
      hints = options.hints >>> 0;
      validateHints(hints);
    }
    if (options?.family != null) {
      validateOneOf(options.family, 'options.family', validFamilies);
      // Coerce -0 to +0.
      family = options.family + 0;
    }
    if (options?.all != null) {
      validateBoolean(options.all, 'options.all');
      all = options.all;
    }
    if (options?.verbatim != null) {
      validateBoolean(options.verbatim, 'options.verbatim');
      dnsOrder = options.verbatim ? 'verbatim' : 'ipv4first';
    }
    if (options?.order != null) {
      validateOneOf(options.order, 'options.order', validDnsOrders);
      dnsOrder = options.order;
    }
  }

  return createLookupPromise(family, hostname, all, hints, dnsOrder);
}

interface Service {
  hostname: string | null;
  service: string | null;
}

type LookupServiceReq = InstanceType<typeof GetNameInfoReqWrap> & Settling<Service> & {
  hostname: string;
  host?: string;
  port: number;
  [kPerfHooksDnsLookupServiceContext]?: PerfContext;
};

function onlookupservice(this: LookupServiceReq, err: number | Refusal, hostname: string | null, service: string | null): void {
  if (err) {
    this.reject(new DNSException(err, 'getnameinfo', this.host));
    return;
  }

  this.resolve({ hostname, service });
  if (this[kPerfHooksDnsLookupServiceContext] && hasObserver('dns')) {
    stopPerf(this, kPerfHooksDnsLookupServiceContext, { detail: { hostname, service } });
  }
}

function createLookupServicePromise(hostname: string, port: number): Promise<Service> {
  return new Promise((resolve, reject) => {
    const req = new GetNameInfoReqWrap() as LookupServiceReq;

    req.hostname = hostname;
    req.port = port;
    req.oncomplete = onlookupservice;
    req.resolve = resolve;
    req.reject = reject;

    const err = getnameinfo(req, hostname, port);

    if (err) {
      reject(new DNSException(err, 'getnameinfo', hostname));
    } else if (hasObserver('dns')) {
      startPerf(req, kPerfHooksDnsLookupServiceContext, {
        type: 'dns',
        name: 'lookupService',
        detail: {
          host: hostname,
          port,
        },
      });
    }
  });
}

function lookupService(address: string, port: number): Promise<Service> {
  if (arguments.length !== 2) throw new ERR_MISSING_ARGS('address', 'port');

  validateString(address, 'address');

  if (isIP(address) === 0) throw new ERR_INVALID_ARG_VALUE('address', address);

  validatePort(port);

  return createLookupServicePromise(address, +port);
}

type QueryReq = InstanceType<typeof QueryReqWrap> & Settling<unknown> & {
  bindingName: string;
  hostname: string;
  ttl: boolean;
  [kPerfHooksDnsLookupResolveContext]?: PerfContext;
};

function onresolve(this: QueryReq, err: string | number | Refusal, result?: unknown, ttls?: number[]): void {
  if (err) {
    this.reject(new DNSException(err, this.bindingName, this.hostname));
    return;
  }

  if (ttls && this.ttl) {
    result = ArrayPrototypeMap(result as string[], (address: string, index: number) => ({ address, ttl: ttls[index] }));
  }

  this.resolve(result);
  if (this[kPerfHooksDnsLookupResolveContext] && hasObserver('dns')) {
    stopPerf(this, kPerfHooksDnsLookupResolveContext, { detail: { result } });
  }
}

function createResolverPromise(resolver: ResolverBase, bindingName: BindingName, hostname: string, ttl: boolean): Promise<unknown> {
  return new Promise((resolve, reject) => {
    const req = new QueryReqWrap() as QueryReq;

    req.bindingName = bindingName;
    req.hostname = hostname;
    req.oncomplete = onresolve;
    req.resolve = resolve;
    req.reject = reject;
    req.ttl = ttl;

    const err = resolver._handle[bindingName](req, hostname);

    if (err) {
      reject(new DNSException(err, bindingName, hostname));
    } else if (hasObserver('dns')) {
      startPerf(req, kPerfHooksDnsLookupResolveContext, {
        type: 'dns',
        name: bindingName,
        detail: {
          host: hostname,
          ttl,
        },
      });
    }
  });
}

function resolver(bindingName: BindingName): QueryMethod<Promise<unknown>> {
  function query(this: ResolverBase, name: string, options?: unknown): Promise<unknown> {
    validateStringWithoutNullBytes(name, 'name');

    const ttl = !!((options as { ttl?: boolean } | undefined)?.ttl);
    return createResolverPromise(this, bindingName, name, ttl);
  }

  ObjectDefineProperty(query, 'name', { __proto__: null, value: bindingName } as PropertyDescriptor);
  return query;
}

// Promise-based resolver.
const { Resolver, resolveMap } = createResolverClass(resolver);

function resolve(this: ResolverBase, hostname: string, rrtype?: unknown): unknown {
  let method: QueryMethod<Promise<unknown>> | undefined;

  if (rrtype !== undefined) {
    validateString(rrtype, 'rrtype');

    method = resolveMap[rrtype as string];

    if (typeof method !== 'function') throw new ERR_INVALID_ARG_VALUE('rrtype', rrtype);
  } else {
    method = resolveMap.A!;
  }

  return FunctionPrototypeCall(method, this, hostname);
}

Resolver.prototype.resolve = resolve;

function setServers(servers: string[]): void {
  const resolver = new Resolver();

  resolver.setServers(servers);
  setDefaultResolver(resolver);
  bindDefaultResolver(dnsPromises, Resolver.prototype);
}

/** What `require('node:dns/promises')` gives; the query methods are bound to the default resolver. */
const base = {
  lookup,
  lookupService,
  Resolver,
  getDefaultResultOrder,
  setDefaultResultOrder,
  setServers,
  ...errorCodes,
};
const dnsPromises = base as typeof base & Record<
  | 'getServers' | 'resolve' | 'resolve4' | 'resolve6' | 'resolveAny' | 'resolveCaa' | 'resolveCname' | 'resolveMx'
  | 'resolveNaptr' | 'resolveNs' | 'resolvePtr' | 'resolveSoa' | 'resolveSrv' | 'resolveTlsa' | 'resolveTxt' | 'reverse',
  (...args: unknown[]) => Promise<unknown>
>;
bindDefaultResolver(dnsPromises, Resolver.prototype);

export { dnsPromises, Resolver };
