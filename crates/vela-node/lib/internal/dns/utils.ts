// Ported from Node.js v26.12.1, lib/internal/dns/utils.js (MIT: see crates/vela-node/LICENSE).

import { codes, DNSException } from 'node:internal/errors';
import { isIP } from 'node:internal/net';
import { getOptionValue } from 'node:internal/options';
import {
  validateArray,
  validateInt32,
  validateOneOf,
  validatePort,
  validateString,
  validateStringWithoutNullBytes,
  validateUint32,
} from 'node:internal/validators';
import cares from 'vela:node/cares_wrap';

const { ERR_DNS_SET_SERVERS_FAILED, ERR_INVALID_ARG_VALUE, ERR_INVALID_IP_ADDRESS } = codes;

const {
  ArrayPrototypeForEach,
  ArrayPrototypeMap,
  ArrayPrototypePush,
  FunctionPrototypeBind,
  NumberParseInt,
  ObjectCreate,
  ReflectGet,
  ReflectSet,
  RegExpPrototypeExec,
  RegExpPrototypeSymbolReplace,
} = primordials;

const IANA_DNS_PORT = 53;
const IPv6RE = /^\[([^[\]]*)\]/;
const addrSplitRE = /(^.+?)(?::(\d+))?$/;

interface ResolverOptions {
  timeout?: number;
  tries?: number;
  maxTimeout?: number;
}

function validateTimeout(options?: ResolverOptions): number {
  let { timeout = -1 } = { ...options };
  validateInt32(timeout, 'options.timeout', -1);
  // Coerce -0 to +0.
  timeout += 0;
  return timeout;
}

function validateMaxTimeout(options?: ResolverOptions): number {
  let { maxTimeout = 0 } = { ...options };
  validateUint32(maxTimeout, 'options.maxTimeout');
  // Coerce -0 to +0.
  maxTimeout += 0;
  return maxTimeout;
}

function validateTries(options?: ResolverOptions): number {
  const { tries = 4 } = { ...options };
  validateInt32(tries, 'options.tries', 1);
  return tries;
}

type ServerEntry = [family: number, address: string, port: number];

/** Resolver instances correspond 1:1 to channels. */
class ResolverBase {
  declare _handle: InstanceType<typeof cares.ChannelWrap>;

  constructor(options: ResolverOptions | undefined = undefined) {
    const timeout = validateTimeout(options);
    const tries = validateTries(options);
    const maxTimeout = validateMaxTimeout(options);
    this._handle = new cares.ChannelWrap(timeout, tries, maxTimeout);
  }

  cancel(): void {
    this._handle.cancel();
  }

  getServers(): string[] {
    return ArrayPrototypeMap(this._handle.getServers() || [], (val: [string, number]) => {
      if (!val[1] || val[1] === IANA_DNS_PORT) return val[0];

      const host = isIP(val[0]) === 6 ? `[${val[0]}]` : val[0];
      return `${host}:${val[1]}`;
    });
  }

  setServers(servers: string[]): void {
    validateArray(servers, 'servers');

    // Cache the original servers because in the event of an error while
    // setting the servers, there would be none for resolution.
    const newSet: ServerEntry[] = [];
    ArrayPrototypeForEach(servers, (serv: string, index: number) => {
      validateString(serv, `servers[${index}]`);
      let ipVersion = isIP(serv);

      if (ipVersion !== 0) return ArrayPrototypePush(newSet, [ipVersion, serv, IANA_DNS_PORT]);

      const match = RegExpPrototypeExec(IPv6RE, serv);

      // Check for an IPv6 in brackets.
      if (match) {
        ipVersion = isIP(match[1]);

        if (ipVersion !== 0) {
          const port = NumberParseInt(RegExpPrototypeSymbolReplace(addrSplitRE, serv, '$2'), 10) || IANA_DNS_PORT;
          validatePort(port);
          return ArrayPrototypePush(newSet, [ipVersion, match[1], port]);
        }
      }

      // addr::port
      const addrSplitMatch = RegExpPrototypeExec(addrSplitRE, serv);

      if (addrSplitMatch) {
        const hostIP = addrSplitMatch[1];
        const port = NumberParseInt(addrSplitMatch[2], 10) || IANA_DNS_PORT;

        ipVersion = isIP(hostIP);

        if (ipVersion !== 0) {
          validatePort(port);
          return ArrayPrototypePush(newSet, [ipVersion, hostIP, port]);
        }
      }

      throw new ERR_INVALID_IP_ADDRESS(serv);
    });

    const orig = ArrayPrototypeMap(this._handle.getServers() || [], (val: [string, number]): ServerEntry => {
      return [isIP(val[0]), val[0], val[1]];
    });
    const errorNumber = this._handle.setServers(newSet);

    if (errorNumber !== 0) {
      // Reset the servers to the old servers.
      this._handle.setServers(orig);
      const err = cares.strerror(errorNumber);
      throw new ERR_DNS_SET_SERVERS_FAILED(err, servers);
    }
  }

  setLocalAddress(ipv4: string, ipv6?: string): void {
    validateStringWithoutNullBytes(ipv4, 'ipv4');

    if (ipv6 !== undefined) {
      validateStringWithoutNullBytes(ipv6, 'ipv6');
    }

    this._handle.setLocalAddress(ipv4, ipv6);
  }
}

let defaultResolver: ResolverBase | undefined;
type ResultOrder = 'verbatim' | 'ipv4first' | 'ipv6first';
let dnsOrder: ResultOrder = 'verbatim';
const validDnsOrders: ResultOrder[] = ['verbatim', 'ipv4first', 'ipv6first'];
const validFamilies = [0, 4, 6];

// Node does this before the program runs; here when `node:dns` is first asked for.
const orderFromCLI = getOptionValue('--dns-result-order') as ResultOrder | '' | undefined;
if (orderFromCLI) {
  validateOneOf(orderFromCLI, '--dns-result-order', validDnsOrders);
  dnsOrder = orderFromCLI;
}

const resolverKeys = [
  'getServers',
  'resolve',
  'resolve4',
  'resolve6',
  'resolveAny',
  'resolveCaa',
  'resolveCname',
  'resolveMx',
  'resolveNaptr',
  'resolveNs',
  'resolvePtr',
  'resolveSoa',
  'resolveSrv',
  'resolveTlsa',
  'resolveTxt',
  'reverse',
];

function getDefaultResolver(): ResolverBase {
  // Only ever made when the user loads a dns module.
  defaultResolver ??= new ResolverBase();
  return defaultResolver;
}

function setDefaultResolver(resolver: ResolverBase): void {
  defaultResolver = resolver;
}

function bindDefaultResolver(target: object, source: object): void {
  const resolver = getDefaultResolver();
  ArrayPrototypeForEach(resolverKeys, (key: string) => {
    ReflectSet(target, key, FunctionPrototypeBind(ReflectGet(source, key) as () => unknown, resolver));
  });
}

function validateHints(hints: number): void {
  if ((hints & ~(cares.AI_ADDRCONFIG | cares.AI_ALL | cares.AI_V4MAPPED)) !== 0) {
    throw new ERR_INVALID_ARG_VALUE('hints', hints);
  }
}

function setDefaultResultOrder(value: ResultOrder): void {
  validateOneOf(value, 'dnsOrder', validDnsOrders);
  dnsOrder = value;
}

function getDefaultResultOrder(): ResultOrder {
  return dnsOrder;
}

/** The methods of a channel a resolver's query methods call. */
type BindingName =
  | 'queryAny' | 'queryA' | 'queryAaaa' | 'queryCaa' | 'queryCname' | 'queryMx' | 'queryNs' | 'queryTlsa'
  | 'queryTxt' | 'querySrv' | 'queryPtr' | 'queryNaptr' | 'querySoa' | 'getHostByAddr';

/** A query method of a resolver: `(name, [options,] callback)`, or without the callback for a promise. */
type QueryMethod<Result> = (this: ResolverBase, name: string, options?: unknown, callback?: unknown) => Result;

interface ResolverMethods<Result> {
  resolveAny: QueryMethod<Result>;
  resolve4: QueryMethod<Result>;
  resolve6: QueryMethod<Result>;
  resolveCaa: QueryMethod<Result>;
  resolveCname: QueryMethod<Result>;
  resolveMx: QueryMethod<Result>;
  resolveNs: QueryMethod<Result>;
  resolveTlsa: QueryMethod<Result>;
  resolveTxt: QueryMethod<Result>;
  resolveSrv: QueryMethod<Result>;
  resolvePtr: QueryMethod<Result>;
  resolveNaptr: QueryMethod<Result>;
  resolveSoa: QueryMethod<Result>;
  reverse: QueryMethod<Result>;
  resolve: (this: ResolverBase, hostname: string, rrtype?: unknown, callback?: unknown) => unknown;
}

function createResolverClass<Result>(resolver: (bindingName: BindingName) => QueryMethod<Result>) {
  const resolveMap: Record<string, QueryMethod<Result> | undefined> = ObjectCreate(null);

  interface Resolver extends ResolverMethods<Result> {}
  class Resolver extends ResolverBase {}

  Resolver.prototype.resolveAny = resolveMap.ANY = resolver('queryAny');
  Resolver.prototype.resolve4 = resolveMap.A = resolver('queryA');
  Resolver.prototype.resolve6 = resolveMap.AAAA = resolver('queryAaaa');
  Resolver.prototype.resolveCaa = resolveMap.CAA = resolver('queryCaa');
  Resolver.prototype.resolveCname = resolveMap.CNAME = resolver('queryCname');
  Resolver.prototype.resolveMx = resolveMap.MX = resolver('queryMx');
  Resolver.prototype.resolveNs = resolveMap.NS = resolver('queryNs');
  Resolver.prototype.resolveTlsa = resolveMap.TLSA = resolver('queryTlsa');
  Resolver.prototype.resolveTxt = resolveMap.TXT = resolver('queryTxt');
  Resolver.prototype.resolveSrv = resolveMap.SRV = resolver('querySrv');
  Resolver.prototype.resolvePtr = resolveMap.PTR = resolver('queryPtr');
  Resolver.prototype.resolveNaptr = resolveMap.NAPTR = resolver('queryNaptr');
  Resolver.prototype.resolveSoa = resolveMap.SOA = resolver('querySoa');
  Resolver.prototype.reverse = resolver('getHostByAddr');

  return {
    resolveMap,
    Resolver,
  };
}

// ERROR CODES
const errorCodes = {
  NODATA: 'ENODATA',
  FORMERR: 'EFORMERR',
  SERVFAIL: 'ESERVFAIL',
  NOTFOUND: 'ENOTFOUND',
  NOTIMP: 'ENOTIMP',
  REFUSED: 'EREFUSED',
  BADQUERY: 'EBADQUERY',
  BADNAME: 'EBADNAME',
  BADFAMILY: 'EBADFAMILY',
  BADRESP: 'EBADRESP',
  CONNREFUSED: 'ECONNREFUSED',
  TIMEOUT: 'ETIMEOUT',
  EOF: 'EOF',
  FILE: 'EFILE',
  NOMEM: 'ENOMEM',
  DESTRUCTION: 'EDESTRUCTION',
  BADSTR: 'EBADSTR',
  BADFLAGS: 'EBADFLAGS',
  NONAME: 'ENONAME',
  BADHINTS: 'EBADHINTS',
  NOTINITIALIZED: 'ENOTINITIALIZED',
  LOADIPHLPAPI: 'ELOADIPHLPAPI',
  ADDRGETNETWORKPARAMS: 'EADDRGETNETWORKPARAMS',
  CANCELLED: 'ECANCELLED',
};

export {
  bindDefaultResolver,
  createResolverClass,
  DNSException,
  errorCodes,
  getDefaultResolver,
  getDefaultResultOrder,
  setDefaultResolver,
  setDefaultResultOrder,
  validateHints,
  validateMaxTimeout,
  validateTimeout,
  validateTries,
  validDnsOrders,
  validFamilies,
  ResolverBase,
};
export type { BindingName, QueryMethod, ResolverOptions, ResultOrder };
