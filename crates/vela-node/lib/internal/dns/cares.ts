// Ported from Node.js v26.12.1, the `cares_wrap` binding dns.lookup calls
// (src/cares_wrap.cc). The default `getaddrinfo` is the host lookup. Tests
// replace `cares.getaddrinfo` on this same object before `node:dns` loads.

import { lookup as hostLookup } from 'vela:node/dns';

const {
  ArrayPrototypePush,
  String,
} = primordials;

/** Node's `DNS_ORDER_VERBATIM`. */
const DNS_ORDER_VERBATIM = 0;
/** Node's `DNS_ORDER_IPV4_FIRST`. */
const DNS_ORDER_IPV4_FIRST = 1;
/** Node's `DNS_ORDER_IPV6_FIRST`. */
const DNS_ORDER_IPV6_FIRST = 2;

/** The request `dns.lookup` hands to `getaddrinfo`, completed by `oncomplete`. */
interface AddrInfoReq {
  hostname: string;
  callback: (err: Error | null, address?: string | null, family?: number) => void;
  oncomplete: (err: number | null, addresses?: string[]) => void;
}

function sortAddresses(addrs: string[], fams: number[], order: number): string[] {
  if (order === DNS_ORDER_VERBATIM || addrs.length < 2) {
    return addrs;
  }
  const v4: string[] = [];
  const v6: string[] = [];
  for (let i = 0; i < addrs.length; i++) {
    if (fams[i] === 4) ArrayPrototypePush(v4, addrs[i]);
    else ArrayPrototypePush(v6, addrs[i]);
  }
  if (order === DNS_ORDER_IPV4_FIRST) {
    return [...v4, ...v6];
  }
  if (order === DNS_ORDER_IPV6_FIRST) {
    return [...v6, ...v4];
  }
  return addrs;
}

function defaultGetAddrInfo(
  req: AddrInfoReq,
  hostname: string,
  family: number,
  _hints: number,
  order: number,
): number {
  hostLookup(hostname, family).then(
    ([errno, addrs, fams]) => {
      try {
        if (errno !== 0 || addrs.length === 0) {
          req.oncomplete(errno === 0 ? 1 : errno);
          return;
        }
        req.oncomplete(null, sortAddresses(addrs, fams, order));
      } catch (err) {
        process.nextTick(() => {
          throw err;
        });
      }
    },
    (err: unknown) => {
      try {
        req.callback(err instanceof Error ? err : new Error(String(err)));
      } catch (thrown) {
        process.nextTick(() => {
          throw thrown;
        });
      }
    },
  );
  return 0;
}

/** The object `internalBinding('cares_wrap')` returns. One object, so a test can stub it. */
const cares = {
  getaddrinfo: defaultGetAddrInfo,
  AI_ADDRCONFIG: 1024,
  AI_V4MAPPED: 2048,
  AI_ALL: 16,
  DNS_ORDER_VERBATIM,
  DNS_ORDER_IPV4_FIRST,
  DNS_ORDER_IPV6_FIRST,
};

export {
  DNS_ORDER_IPV4_FIRST,
  DNS_ORDER_IPV6_FIRST,
  DNS_ORDER_VERBATIM,
  cares,
};
export { cares as 'module.exports' };
export default cares;
