// Ported from Node.js v26.12.1, lib/internal/dns/callback_resolver.js (MIT: see crates/vela-node/LICENSE).

import { codes, DNSException } from 'node:internal/errors';
import { createResolverClass, type BindingName, type QueryMethod, type ResolverBase } from 'node:internal/dns/utils';
import { hasObserver, startPerf, stopPerf, type PerfContext } from 'node:internal/perf/observe';
import { assignFunctionName } from 'node:internal/util';
import { validateFunction, validateStringWithoutNullBytes } from 'node:internal/validators';
import cares from 'vela:node/cares_wrap';
import type { Refusal } from 'vela:node/refusal';

const { ERR_INVALID_ARG_TYPE, ERR_INVALID_ARG_VALUE } = codes;

const {
  ArrayPrototypeMap,
  FunctionPrototypeCall,
  Symbol,
} = primordials;

const kPerfHooksDnsLookupResolveContext: unique symbol = Symbol('kPerfHooksDnsLookupResolveContext') as typeof kPerfHooksDnsLookupResolveContext;

type QueryReq = InstanceType<typeof cares.QueryReqWrap> & {
  bindingName: string;
  callback: (err: Error | null, result?: unknown) => void;
  hostname: string;
  ttl: boolean;
  [kPerfHooksDnsLookupResolveContext]?: PerfContext;
};

function onresolve(this: QueryReq, err: string | number | Refusal, result?: unknown, ttls?: number[]): void {
  if (ttls && this.ttl) {
    result = ArrayPrototypeMap(result as string[], (address: string, index: number) => ({ address, ttl: ttls[index] }));
  }

  if (err) {
    this.callback(new DNSException(err, this.bindingName, this.hostname));
  } else {
    this.callback(null, result);
    if (this[kPerfHooksDnsLookupResolveContext] && hasObserver('dns')) {
      stopPerf(this, kPerfHooksDnsLookupResolveContext, { detail: { result } });
    }
  }
}

function resolver(bindingName: BindingName): QueryMethod<QueryReq> {
  function query(this: ResolverBase, name: string, /* options, */ callback?: unknown): QueryReq {
    let options: { ttl?: boolean } | undefined;
    if (arguments.length > 2) {
      options = callback as { ttl?: boolean } | undefined;
      callback = arguments[2];
    }

    validateStringWithoutNullBytes(name, 'name');
    validateFunction(callback, 'callback');

    const req = new cares.QueryReqWrap() as QueryReq;
    req.bindingName = bindingName;
    req.callback = callback as QueryReq['callback'];
    req.hostname = name;
    req.oncomplete = onresolve;
    req.ttl = !!(options?.ttl);
    const err = this._handle[bindingName](req, name);
    if (err) throw new DNSException(err, bindingName, name);
    if (hasObserver('dns')) {
      startPerf(req, kPerfHooksDnsLookupResolveContext, {
        type: 'dns',
        name: bindingName,
        detail: {
          host: name,
          ttl: req.ttl,
        },
      });
    }
    return req;
  }
  return assignFunctionName(bindingName, query);
}

// This is the callback-based resolver. There is another similar resolver in
// dns/promises with resolve methods that are based on promises instead.
const { Resolver, resolveMap } = createResolverClass(resolver);
Resolver.prototype.resolve = resolve;

function resolve(this: ResolverBase, hostname: string, rrtype: unknown, callback?: unknown): unknown {
  let method: QueryMethod<QueryReq> | undefined;
  if (typeof rrtype === 'string') {
    method = resolveMap[rrtype];
  } else if (typeof rrtype === 'function') {
    method = resolveMap.A;
    callback = rrtype;
  } else {
    throw new ERR_INVALID_ARG_TYPE('rrtype', 'string', rrtype);
  }

  if (typeof method === 'function') {
    return FunctionPrototypeCall(method, this, hostname, callback);
  }
  throw new ERR_INVALID_ARG_VALUE('rrtype', rrtype);
}

export { Resolver, resolve };
