// Copyright Joyent, Inc. and other Node contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.

// Ported from Node.js v26.12.1, lib/_http_agent.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import net, { type Socket, type ConnectOptions } from 'node:net';
import EventEmitter, { type EventEmitter as EventEmitterInstance } from 'node:events';
import { debuglog, type DebugLoggerCallback } from 'node:internal/util/debuglog';
import {
  parseProxyConfigFromEnv,
  kProxyConfig,
  checkShouldUseProxy,
  kWaitForProxyTunnel,
  getGlobalAgent,
  type ProxyConfig,
  type ProxyEnv,
} from 'node:internal/http';
import { AsyncResource } from 'node:async_hooks';
import { symbols } from 'node:internal/async_hooks';
import { getLazy, kEmptyObject, once } from 'node:internal/util';
import { onStreamRead } from 'node:internal/stream_base_commons';
import { kReadBytesOrError, streamBaseState, type StreamHandle } from 'vela:node/stream_wrap';
import { validateNumber, validateOneOf, validateString } from 'node:internal/validators';
import assert from 'node:internal/assert';
import { getOptionValue } from 'node:internal/options';
import type { HttpSocket } from 'node:_http_common';
import type { ClientRequest, RequestOptions } from 'node:_http_client';

const {
  NumberIsFinite,
  NumberParseInt,
  ObjectKeys,
  ObjectSetPrototypeOf,
  ObjectValues,
  Symbol,
} = primordials;

const async_id_symbol: typeof symbols.async_id_symbol = symbols.async_id_symbol;
const owner_symbol: typeof symbols.owner_symbol = symbols.owner_symbol;

type DebugImpl = Parameters<DebugLoggerCallback>[0];

type ProxyError = Error & { code?: string; proxyTunnelTimeout?: number };

type AgentCallback = (err: Error | null, socket?: HttpSocket) => void;

/** Sockets, or requests, by the agent's name for where they go. */
interface ByName<T> {
  [name: string]: T[];
}

interface AgentOptions extends Omit<ConnectOptions, 'path'> {
  __proto__?: null;
  path?: string | null;
  defaultPort?: number;
  protocol?: string;
  keepAliveMsecs?: number;
  maxSockets?: number;
  maxTotalSockets?: number;
  maxFreeSockets?: number;
  scheduling?: 'lifo' | 'fifo';
  agentKeepAliveTimeoutBuffer?: number;
  proxyEnv?: ProxyEnv;
}

/** Where the agent connects, and how. */
interface AgentConnectOptions extends RequestOptions {
  _agentKey?: string;
  encoding?: null;
}

/** What a request needs of its agent: a program may bring its own. */
interface AgentLike {
  addRequest(req: ClientRequest, options: RequestOptions): void;
  defaultPort?: number;
  protocol?: string;
  keepAlive?: boolean;
  maxSockets?: number;
  options?: AgentOptions;
  [kProxyConfig]?: ProxyConfig | null;
}

interface Agent extends EventEmitterInstance {
  options: AgentOptions;
  defaultPort: number;
  protocol: string;
  requests: ByName<ClientRequest>;
  sockets: ByName<HttpSocket>;
  freeSockets: ByName<HttpSocket>;
  keepAliveMsecs: number;
  keepAlive: boolean;
  maxSockets: number;
  maxFreeSockets: number;
  scheduling: 'lifo' | 'fifo';
  maxTotalSockets: number;
  totalSocketCount: number;
  agentKeepAliveTimeoutBuffer: number;
  [kProxyConfig]?: ProxyConfig | null;
  [kOnKeylog]?: (this: HttpSocket, keylog: unknown) => void;
  createConnection(options: AgentConnectOptions, callback?: AgentCallback): HttpSocket | null | undefined;
  getName(options?: AgentConnectOptions): string;
  addRequest(
    req: ClientRequest,
    options: RequestOptions | string,
    port?: number/* legacy */,
    localAddress?: string/* legacy */,
  ): void;
  createSocket(req: ClientRequest, options: RequestOptions, cb: AgentCallback): void;
  removeSocket(s: HttpSocket, options: AgentConnectOptions): void;
  keepSocketAlive(socket: HttpSocket): boolean;
  reuseSocket(socket: HttpSocket, req: ClientRequest): void;
  destroy(): void;
}

interface AgentConstructor extends Omit<typeof EventEmitter, 'prototype'> {
  new (options?: AgentOptions): Agent;
  (this: Agent | unknown, options?: AgentOptions): Agent | void;
  readonly prototype: Agent;
  defaultMaxSockets: number;
}

const kOnKeylog: unique symbol = Symbol('onkeylog') as typeof kOnKeylog;
const kRequestOptions: unique symbol = Symbol('requestOptions') as typeof kRequestOptions;
const kRequestAsyncResource: unique symbol = Symbol('requestAsyncResource') as typeof kRequestAsyncResource;
const kFreeSocketDataGuard: unique symbol = Symbol('freeSocketDataGuard') as typeof kFreeSocketDataGuard;

let debug: DebugImpl = debuglog('http', (fn) => {
  debug = fn;
});

// New Agent code.

// The largest departure from the previous implementation is that
// an Agent instance holds connections for a variable number of host:ports.
// Surprisingly, this is still API compatible as far as third parties are
// concerned. The only code that really notices the difference is the
// request object.

// Another departure is that all code related to HTTP parsing is in
// ClientRequest.onSocket(). The Agent is now *strictly*
// concerned with managing a connection pool.

/** A socket in the pool. */
type GuardedSocket = HttpSocket & { [kFreeSocketDataGuard]?: (() => void) | null };

/** A socket to a proxy, which carries requests once it is a tunnel. */
type TunnelSocket = HttpSocket & { [kWaitForProxyTunnel]?: boolean };

class ReusedHandle {
  type: string;
  handle: StreamHandle;

  constructor(type: string, handle: StreamHandle) {
    this.type = type;
    this.handle = handle;
  }
}

function freeSocketErrorListener(this: HttpSocket, err: Error): void {
  const socket = this;
  debug('SOCKET ERROR on FREE socket:', err.message, err.stack);
  socket.destroy();
  socket.emit('agentRemove');
}

// Guard against unsolicited data arriving while a socket is idle in the
// freeSockets pool.  When the HTTPParser is detached the data would sit
// in the TCP buffer and be silently consumed as the response for the
// *next* request that reuses the socket (response-queue poisoning).
// See: https://hackerone.com/reports/3582376
function freeSocketOnReadGuard(this: StreamHandle): undefined {
  const nread = streamBaseState[kReadBytesOrError];
  if (nread === 0) return;

  debug('READ on FREE socket - destroying poisoned socket');
  (this[owner_symbol] as Socket).destroy();
}

function installFreeSocketDataGuard(socket: GuardedSocket): void {
  if (socket.readableLength > 0) {
    debug('BUFFERED DATA on FREE socket - destroying poisoned socket');
    socket.destroy();
    return;
  }

  if (socket.connecting) {
    socket[kFreeSocketDataGuard] = function onConnect() {
      socket[kFreeSocketDataGuard] = null;
      installFreeSocketDataGuard(socket);
    };
    socket.once('connect', socket[kFreeSocketDataGuard]!);
    return;
  }

  const handle = socket._handle;
  if (handle) {
    handle.onread = freeSocketOnReadGuard;
    if (!handle.reading) {
      handle.reading = true;
      const err = handle.readStart();
      if (err) socket.destroy();
    }
  }
}

// The data guard only runs when the event loop polls for I/O. Data that
// reached the OS socket buffer after the last poll has not been seen by it
// yet, so check for it directly before handing an idle socket to a request.
function hasPendingRead(socket: HttpSocket): boolean {
  // A socket that is still connecting has nothing to read yet, and a pending
  // connect error must be reported to the request rather than swallowed here.
  if (socket.connecting) return false;
  const handle = socket._handle;
  return typeof handle?.hasPendingRead === 'function' &&
    handle.hasPendingRead() === true;
}

function removeFreeSocketDataGuard(socket: GuardedSocket): void {
  if (socket[kFreeSocketDataGuard]) {
    socket.removeListener('connect', socket[kFreeSocketDataGuard]);
    socket[kFreeSocketDataGuard] = null;
  }

  const handle = socket._handle;
  if (handle?.onread === freeSocketOnReadGuard) {
    handle.onread = onStreamRead;
  }
}

const Agent: AgentConstructor = function(this: Agent, options?: AgentOptions): Agent | void {
  if (!(this instanceof Agent))
    return new Agent(options);

  EventEmitter.call(this);

  this.options = { __proto__: null, ...options };

  this.defaultPort = this.options.defaultPort || 80;
  this.protocol = this.options.protocol || 'http:';

  if (this.options.noDelay === undefined)
    this.options.noDelay = true;

  // Don't confuse net and make it think that we're connecting to a pipe
  this.options.path = null;
  this.requests = { __proto__: null } as object as ByName<ClientRequest>;
  this.sockets = { __proto__: null } as object as ByName<HttpSocket>;
  this.freeSockets = { __proto__: null } as object as ByName<HttpSocket>;
  this.keepAliveMsecs = this.options.keepAliveMsecs || 1000;
  this.keepAlive = this.options.keepAlive || false;
  this.maxSockets = this.options.maxSockets || Agent.defaultMaxSockets;
  this.maxFreeSockets = this.options.maxFreeSockets || 256;
  this.scheduling = this.options.scheduling || 'lifo';
  this.maxTotalSockets = this.options.maxTotalSockets!;
  this.totalSocketCount = 0;

  this.agentKeepAliveTimeoutBuffer =
    typeof this.options.agentKeepAliveTimeoutBuffer === 'number' &&
    this.options.agentKeepAliveTimeoutBuffer >= 0 &&
    NumberIsFinite(this.options.agentKeepAliveTimeoutBuffer) ?
      this.options.agentKeepAliveTimeoutBuffer :
      1000;

  const proxyEnv = this.options.proxyEnv;
  if (typeof proxyEnv === 'object' && proxyEnv !== null) {
    this[kProxyConfig] = parseProxyConfigFromEnv(proxyEnv, this.protocol, this.keepAlive);
    debug(`new ${this.protocol} agent with proxy config`, this[kProxyConfig]);
  }

  validateOneOf(this.scheduling, 'scheduling', ['fifo', 'lifo']);

  if (this.maxTotalSockets !== undefined) {
    validateNumber(this.maxTotalSockets, 'maxTotalSockets', 1);
  } else {
    this.maxTotalSockets = Infinity;
  }

  this.on('free', (socket: HttpSocket, options: AgentConnectOptions) => {
    const name = this.getName(options);
    debug('agent.on(free)', name);

    // TODO(ronag): socket.destroy(err) might have been called
    // before coming here and have an 'error' scheduled. In the
    // case of socket.destroy() below this 'error' has no handler
    // and could cause unhandled exception.

    if (!socket.writable) {
      socket.destroy();
      return;
    }

    const requests = this.requests[name];
    if (requests?.length) {
      if (hasPendingRead(socket)) {
        // onClose() will create a new socket for the pending request.
        debug('PENDING DATA on released socket - destroying');
        socket.destroy();
        return;
      }
      const req = requests.shift() as ClientRequest;
      const reqAsyncRes = req[kRequestAsyncResource];
      if (reqAsyncRes) {
        // Run request within the original async context.
        reqAsyncRes.runInAsyncScope(() => {
          asyncResetHandle(socket);
          setRequestSocket(this, req, socket);
        });
        req[kRequestAsyncResource] = null;
      } else {
        setRequestSocket(this, req, socket);
      }
      if (requests.length === 0) {
        delete this.requests[name];
      }
      return;
    }

    // If there are no pending requests, then put it in
    // the freeSockets pool, but only if we're allowed to do so.
    const req = socket._httpMessage;
    if (!req || !req.shouldKeepAlive || !this.keepAlive) {
      socket.destroy();
      return;
    }

    const freeSockets = this.freeSockets[name] || [];
    const freeLen = freeSockets.length;
    let count = freeLen;
    if (this.sockets[name])
      count += this.sockets[name].length;

    if (this.totalSocketCount > this.maxTotalSockets ||
        count > this.maxSockets ||
        freeLen >= this.maxFreeSockets ||
        !this.keepSocketAlive(socket)) {
      socket.destroy();
      return;
    }

    this.freeSockets[name] = freeSockets;
    socket[async_id_symbol] = -1;
    socket._httpMessage = null;
    this.removeSocket(socket, options);

    socket.once('error', freeSocketErrorListener);
    installFreeSocketDataGuard(socket);
    freeSockets.push(socket);
  });

  // Don't emit keylog events unless there is a listener for them.
  this.on('newListener', maybeEnableKeylog);
} as AgentConstructor;
ObjectSetPrototypeOf(Agent.prototype, EventEmitter.prototype);
ObjectSetPrototypeOf(Agent, EventEmitter);

function maybeEnableKeylog(this: Agent, eventName: string | symbol): void {
  if (eventName === 'keylog') {
    this.removeListener('newListener', maybeEnableKeylog);
    // Future sockets will listen on keylog at creation.
    const agent = this;
    this[kOnKeylog] = function onkeylog(this: HttpSocket, keylog: unknown) {
      agent.emit('keylog', keylog, this);
    };
    // Existing sockets will start listening on keylog now. Both maps hold
    // arrays of sockets keyed by name, so each bucket has to be walked.
    const sets = [this.freeSockets, this.sockets];
    for (let s = 0; s < sets.length; s++) {
      const buckets = ObjectValues(sets[s]);
      for (let b = 0; b < buckets.length; b++) {
        const sockets = buckets[b];
        for (let n = 0; n < sockets.length; n++) {
          sockets[n].on('keylog', this[kOnKeylog]!);
        }
      }
    }
  }
}

const lazyTLS = getLazy(() => require('node:tls') as typeof import('node:tls'));

Agent.defaultMaxSockets = Infinity;

// See ProxyConfig in internal/http.js for how the connection should be handled
// when the agent is configured to use a proxy server.
Agent.prototype.createConnection = function createConnection(...args) {
  const normalized = net._normalizeArgs(args);
  const options = normalized[0] as AgentConnectOptions;
  const cb = normalized[1];

  // Check if this specific request should bypass the proxy
  const shouldUseProxy = checkShouldUseProxy(this[kProxyConfig], options);
  debug(`http createConnection should use proxy for ${options.host}:${options.port}:`, shouldUseProxy);
  if (!shouldUseProxy) {  // Forward to net.createConnection if no proxying is needed.
    return net.createConnection(...args) as HttpSocket;
  }

  // Create a copy of the shared proxy connection options and connect
  // to the proxy server instead of the endpoint. For Agent.prototype.createConnection
  // which is used by the http agent, this is enough
  const connectOptions = {
    ...this[kProxyConfig]!.proxyConnectionOptions,
  };
  const proxyProtocol = this[kProxyConfig]!.protocol;
  if (proxyProtocol === 'http:') {
    return net.connect(connectOptions, cb) as HttpSocket;
  } else if (proxyProtocol === 'https:') {
    return lazyTLS().connect(connectOptions, cb ?? undefined) as Socket as HttpSocket;
  }
  // This should be unreachable because proxy config should be null for other protocols.
  assert.fail(`Unexpected proxy protocol ${proxyProtocol}`);

};

// Get the key for a given set of request options
Agent.prototype.getName = function getName(options = kEmptyObject) {
  let name = options.host || 'localhost';

  name += ':';
  if (options.port)
    name += options.port;

  name += ':';
  if (options.localAddress)
    name += options.localAddress;

  // Pacify parallel/test-http-agent-getname by only appending
  // the ':' when options.family is set.
  if (options.family === 4 || options.family === 6)
    name += `:${options.family}`;

  if (options.socketPath)
    name += `:${options.socketPath}`;

  return name;
};

function handleSocketAfterProxy(err: ProxyError, req: ClientRequest): void {
  if (err.code === 'ERR_PROXY_TUNNEL') {
    if (err.proxyTunnelTimeout) {
      req.emit('timeout');  // Propagate the timeout from the tunnel to the request.
    }
    req.emit('error', err);
  }
}

Agent.prototype.addRequest = function addRequest(req, given, port/* legacy */,
                                                 localAddress/* legacy */) {
  // Legacy API: addRequest(req, host, port, localAddress)
  if (typeof given === 'string') {
    given = {
      __proto__: null,
      host: given,
      port,
      localAddress,
    };
  }

  // Here the agent options will override per-request options.
  const options = { __proto__: null, ...given, ...this.options } as AgentConnectOptions;
  if (options.socketPath)
    options.path = options.socketPath;

  normalizeServerName(options, req);

  const name = this.getName(options);
  this.sockets[name] ||= [];

  const freeSockets = this.freeSockets[name];
  let socket: HttpSocket | undefined;
  if (freeSockets) {
    while (freeSockets.length && freeSockets[0].destroyed) {
      freeSockets.shift();
    }
    socket = this.scheduling === 'fifo' ?
      freeSockets.shift() :
      freeSockets.pop();
    while (socket && hasPendingRead(socket)) {
      debug('PENDING DATA on FREE socket - destroying poisoned socket');
      socket.destroy();
      socket = this.scheduling === 'fifo' ?
        freeSockets.shift() :
        freeSockets.pop();
    }
    if (!freeSockets.length)
      delete this.freeSockets[name];
  }

  const freeLen = freeSockets ? freeSockets.length : 0;
  const sockLen = freeLen + this.sockets[name].length;

  // Reusing a socket from the pool.
  // If the caller specified a highWaterMark that differs from the pooled
  // socket's writableHighWaterMark, sync the socket's HWM so that
  // backpressure semantics match what the caller requested.
  if (socket && options.highWaterMark != null &&
      socket.writableHighWaterMark !== options.highWaterMark) {
    debug('sync reused socket HWM (socket=%d, request=%d)',
          socket.writableHighWaterMark, options.highWaterMark);
    socket._writableState.highWaterMark = options.highWaterMark;
  }

  if (socket) {
    asyncResetHandle(socket);
    this.reuseSocket(socket, req);
    setRequestSocket(this, req, socket);
    this.sockets[name].push(socket);
  } else if (sockLen < this.maxSockets &&
             this.totalSocketCount < this.maxTotalSockets) {
    // If we are under maxSockets create a new one.
    this.createSocket(req, options, (err, socket) => {
      if (err) {
        handleSocketAfterProxy(err, req);
        debug('call onSocket', sockLen, freeLen);
        req.onSocket(socket, err);
        return;
      }

      setRequestSocket(this, req, socket!);
    });
  } else {
    debug('wait for socket');
    // We are over limit so we'll add it to the queue.
    this.requests[name] ||= [];

    // Used to create sockets for pending requests from different origin
    req[kRequestOptions] = options;
    // Used to capture the original async context.
    req[kRequestAsyncResource] = new AsyncResource('QueuedRequest');

    this.requests[name].push(req);
  }
};

Agent.prototype.createSocket = function createSocket(req, given, cb) {
  // Here the agent options will override per-request options.
  const options = { __proto__: null, ...given, ...this.options } as AgentConnectOptions;
  if (options.socketPath)
    options.path = options.socketPath;

  normalizeServerName(options, req);

  // Make sure per-request timeout is respected.
  const timeout = req.timeout || this.options.timeout || undefined;
  if (timeout) {
    options.timeout = timeout;
  }

  const name = this.getName(options);
  options._agentKey = name;

  debug('createConnection', name);
  options.encoding = null;

  const oncreate: AgentCallback = once((err: Error | null, given?: HttpSocket) => {
    if (err)
      return cb(err);
    const s = given!;
    this.sockets[name] ||= [];
    this.sockets[name].push(s);
    this.totalSocketCount++;
    debug('sockets', name, this.sockets[name].length, this.totalSocketCount);
    installListeners(this, s, options);
    cb(null, s);
  });
  // When keepAlive is true, pass the related options to createConnection
  if (this.keepAlive) {
    options.keepAlive = this.keepAlive;
    options.keepAliveInitialDelay = this.keepAliveMsecs;
  }

  const newSocket = this.createConnection(options, oncreate);
  // In the case where we are proxying through a tunnel for HTTPS, only add
  // the socket to the pool and install/invoke the listeners after
  // the tunnel is successfully established, so that actual operations
  // on the socket all go through the tunnel. Errors emitted during
  // tunnel establishment will be handled in the createConnection method
  // in lib/https.js.
  if (newSocket && !(newSocket as TunnelSocket)[kWaitForProxyTunnel])
    oncreate(null, newSocket);
};

function normalizeServerName(options: AgentConnectOptions, req: ClientRequest): void {
  if (!options.servername && options.servername !== '')
    options.servername = calculateServerName(options, req);
}

function calculateServerName(options: AgentConnectOptions, req: ClientRequest): string {
  let servername = options.host as string;
  const hostHeader = req.getHeader('host');
  if (hostHeader) {
    validateString(hostHeader, 'options.headers.host');

    // abc => abc
    // abc:123 => abc
    // [::1] => ::1
    // [::1]:123 => ::1
    if (hostHeader[0] === '[') {
      const index = hostHeader.indexOf(']');
      if (index === -1) {
        // Leading '[', but no ']'. Need to do something...
        servername = hostHeader;
      } else {
        servername = hostHeader.substring(1, index);
      }
    } else {
      servername = hostHeader.split(':', 1)[0];
    }
  }
  // Don't implicitly set invalid (IP) servernames.
  if (net.isIP(servername))
    servername = '';
  return servername;
}

function installListeners(agent: Agent, s: HttpSocket, options: AgentConnectOptions): void {
  function onFree(): void {
    debug('CLIENT socket onFree');
    agent.emit('free', s, options);
  }
  s.on('free', onFree);

  function onClose(): void {
    debug('CLIENT socket onClose');
    // This is the only place where sockets get removed from the Agent.
    // If you want to remove a socket from the pool, just close it.
    // All socket errors end in a close event anyway.
    agent.totalSocketCount--;
    agent.removeSocket(s, options);
  }
  s.on('close', onClose);

  function onTimeout(): unknown {
    debug('CLIENT socket onTimeout');

    // Destroy if in free list.
    // TODO(ronag): Always destroy, even if not in free list.
    const sockets = agent.freeSockets;
    if (ObjectKeys(sockets).some((name) => sockets[name].includes(s))) {
      return s.destroy();
    }
  }
  s.on('timeout', onTimeout);

  function onRemove(): void {
    // We need this function for cases like HTTP 'upgrade'
    // (defined by WebSockets) where we need to remove a socket from the
    // pool because it'll be locked up indefinitely
    debug('CLIENT socket onRemove');
    agent.totalSocketCount--;
    agent.removeSocket(s, options);
    s.removeListener('close', onClose);
    s.removeListener('free', onFree);
    s.removeListener('timeout', onTimeout);
    s.removeListener('agentRemove', onRemove);
  }
  s.on('agentRemove', onRemove);

  if (agent[kOnKeylog]) {
    s.on('keylog', agent[kOnKeylog]!);
  }
}

Agent.prototype.removeSocket = function removeSocket(s, options) {
  const name = this.getName(options);
  debug('removeSocket', name, 'writable:', s.writable);
  const sets = [this.sockets];

  // If the socket was destroyed, remove it from the free buffers too.
  if (!s.writable)
    sets.push(this.freeSockets);

  for (let sk = 0; sk < sets.length; sk++) {
    const sockets = sets[sk];

    if (sockets[name]) {
      const index = sockets[name].indexOf(s);
      if (index !== -1) {
        sockets[name].splice(index, 1);
        // Don't leak
        if (sockets[name].length === 0)
          delete sockets[name];
      }
    }
  }

  let req: ClientRequest | undefined;
  if (this.requests[name]?.length) {
    debug('removeSocket, have a request, make a socket');
    req = this.requests[name][0];
  } else {
    // TODO(rickyes): this logic will not be FIFO across origins.
    // There might be older requests in a different origin, but
    // if the origin which releases the socket has pending requests
    // that will be prioritized.
    const keys = ObjectKeys(this.requests);
    for (let i = 0; i < keys.length; i++) {
      const prop = keys[i];
      // Check whether this specific origin is already at maxSockets
      if (this.sockets[prop]?.length) break;
      debug('removeSocket, have a request with different origin,' +
        ' make a socket');
      req = this.requests[prop][0];
      options = req[kRequestOptions]! as AgentConnectOptions;
      break;
    }
  }

  if (req && options) {
    // Vela: a constant for the function below, as TypeScript needs it.
    const pending = req;
    pending[kRequestOptions] = undefined;
    // If we have pending requests and a socket gets closed make a new one
    this.createSocket(pending, options, (err, socket) => {
      if (err) {
        handleSocketAfterProxy(err, pending);
        pending.onSocket(null, err);
        return;
      }

      socket!.emit('free');
    });
  }

};

Agent.prototype.keepSocketAlive = function keepSocketAlive(socket) {
  socket.setKeepAlive(true, this.keepAliveMsecs);
  socket.unref();

  let agentTimeout = this.options.timeout || 0;
  let canKeepSocketAlive = true;

  const req = socket._httpMessage as ClientRequest | null | undefined;
  if (req?.res) {
    const keepAliveHint = req.res.headers['keep-alive'] as string | undefined;

    if (keepAliveHint) {
      const hint = /^timeout=(\d+)/.exec(keepAliveHint)?.[1];

      if (hint) {
        // Let the timer expire before the announced timeout to reduce
        // the likelihood of ECONNRESET errors
        let serverHintTimeout = (NumberParseInt(hint) * 1000) - this.agentKeepAliveTimeoutBuffer;
        serverHintTimeout = serverHintTimeout > 0 ? serverHintTimeout : 0;
        if (serverHintTimeout === 0) {
          // Cannot safely reuse the socket because the server timeout is
          // too short
          canKeepSocketAlive = false;
        } else if (serverHintTimeout < agentTimeout) {
          agentTimeout = serverHintTimeout;
        }
      }
    }
  }

  if (socket.timeout !== agentTimeout) {
    socket.setTimeout(agentTimeout);
  }

  return canKeepSocketAlive;
};

Agent.prototype.reuseSocket = function reuseSocket(socket, req) {
  debug('have free socket');
  socket.removeListener('error', freeSocketErrorListener);
  removeFreeSocketDataGuard(socket);
  req.reusedSocket = true;
  socket.ref();
};

Agent.prototype.destroy = function destroy() {
  const sets = [this.freeSockets, this.sockets];
  for (let s = 0; s < sets.length; s++) {
    const set = sets[s];
    const keys = ObjectKeys(set);
    for (let v = 0; v < keys.length; v++) {
      const setName = set[keys[v]];
      for (let n = 0; n < setName.length; n++) {
        setName[n].destroy();
      }
    }
  }
};

function setRequestSocket(agent: Agent, req: ClientRequest, socket: HttpSocket): void {
  req.onSocket(socket);
  const agentTimeout = agent.options.timeout || 0;
  if (req.timeout === undefined || req.timeout === agentTimeout) {
    return;
  }
  socket.setTimeout(req.timeout);
}

function asyncResetHandle(socket: HttpSocket): void {
  // Guard against an uninitialized or user supplied Socket.
  const handle = socket._handle;
  if (handle && typeof handle.asyncReset === 'function') {
    // Assign the handle a new asyncId and run any destroy()/init() hooks.
    handle.asyncReset(new ReusedHandle(handle.getProviderType!(), handle));
    socket[async_id_symbol] = handle.getAsyncId!();
  }
}

// Vela: `http.globalAgent` is this module's, and can be set.
const agents = {
  Agent,
  globalAgent: getGlobalAgent(getOptionValue('--use-env-proxy') ? process.env : undefined, Agent),
};

export default agents;
export { agents as 'module.exports' };
export { Agent, kRequestAsyncResource, kRequestOptions };
export type { AgentCallback, AgentConnectOptions, AgentConstructor, AgentLike, AgentOptions };
