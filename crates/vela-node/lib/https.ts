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

// Ported from Node.js v26.12.1, lib/https.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import { Buffer } from 'node:buffer';
import tls, {
  TlsServerClass,
  type TLSSocketClass as TLSSocket,
  type TLSSocketOptions,
} from 'node:tls';
import net from 'node:net';
import { kEmptyObject, promisify, once } from 'node:internal/util';
import { codes } from 'node:internal/errors';
import {
  kProxyConfig,
  checkShouldUseProxy,
  kWaitForProxyTunnel,
  getGlobalAgent,
} from 'node:internal/http';
import {
  Agent as HttpAgent,
  type Agent as HttpAgentInstance,
  type AgentCallback,
  type AgentConnectOptions,
  type AgentOptions as HttpAgentOptions,
} from 'node:_http_agent';
import {
  httpServerPreClose,
  Server as HttpServer,
  setupConnectionsTracking,
  storeHTTPOptions,
  _connectionListener,
  type HttpOptions,
  type RequestListener,
} from 'node:_http_server';
import { ClientRequest, type RequestOptions, type ResponseListener } from 'node:_http_client';
import type { HttpSocket } from 'node:_http_common';
import { debuglog, type DebugLoggerCallback } from 'node:internal/util/debuglog';
import { URL, urlToHttpOptions, isURL } from 'node:internal/url';
import { validateObject } from 'node:internal/validators';
import { isIP } from 'node:internal/net';
import assert from 'node:internal/assert';
import { getOptionValue } from 'node:internal/options';

const {
  ArrayIsArray,
  ArrayPrototypeIndexOf,
  ArrayPrototypePush,
  ArrayPrototypeShift,
  ArrayPrototypeSplice,
  ArrayPrototypeUnshift,
  FunctionPrototypeCall,
  JSONStringify,
  NumberParseInt,
  ObjectAssign,
  ObjectSetPrototypeOf,
  ReflectApply,
  ReflectConstruct,
  Symbol,
} = primordials;

const SymbolAsyncDispose: typeof globalThis.Symbol.asyncDispose = primordials.SymbolAsyncDispose;

const { ERR_PROXY_TUNNEL } = codes;

type DebugImpl = Parameters<DebugLoggerCallback>[0];

const kPerRequestCheckServerIdentity: unique symbol =
  Symbol('per-request checkServerIdentity') as typeof kPerRequestCheckServerIdentity;
let perRequestCheckServerIdentityIndex = 0;

type TunnelError = Error & { code?: string; statusCode?: number; proxyTunnelTimeout?: number };

type AfterSocket = (err: TunnelError | null, socket: ProxySocket) => void;

/** What a request or an agent of https takes besides http's. */
interface TlsOptions extends Omit<TLSSocketOptions, 'host' | 'path' | 'port' | 'server'> {
  ALPNCallback?: unknown;
  clientCertEngine?: string;
  crl?: unknown;
  dhparam?: unknown;
  ecdhCurve?: string;
  honorCipherOrder?: boolean;
  privateKeyEngine?: string;
  privateKeyIdentifier?: string;
  secureOptions?: number;
  sessionIdContext?: string;
  sigalgs?: string;
}

interface AgentOptions extends HttpAgentOptions, Omit<TlsOptions, keyof HttpAgentOptions> {
  maxCachedSessions?: number;
}

interface HttpsRequestOptions extends RequestOptions, Omit<TlsOptions, keyof RequestOptions> {
  [kPerRequestCheckServerIdentity]?: number;
}

interface ConnectOptions extends AgentConnectOptions, Omit<TlsOptions, keyof AgentConnectOptions> {
  session?: Buffer;
  [kPerRequestCheckServerIdentity]?: number;
}

/** A socket of an https agent: to the server, or to a proxy. */
type ProxySocket = HttpSocket & {
  [kWaitForProxyTunnel]?: boolean;
  [kPerRequestCheckServerIdentity]?: boolean;
};

interface TunnelConfig {
  __proto__?: null;
  proxyTunnelPayload: string;
  maxHeaderSize: number;
  requestOptions: ConnectOptions | null;
}

interface Agent extends HttpAgentInstance {
  options: AgentOptions;
  maxCachedSessions: number;
  _sessionCache: { map: Record<string, Buffer>; list: string[] };
  getName(options?: ConnectOptions): string;
  _getSession(key: string): Buffer | undefined;
  _cacheSession(key: string, session: Buffer): void;
  _evictSession(key: string): void;
}

interface AgentConstructor extends Omit<typeof HttpAgent, 'prototype'> {
  new (options?: AgentOptions): Agent;
  (this: Agent | unknown, options?: AgentOptions): Agent | void;
  readonly prototype: Agent;
}

type HttpServerInstance = InstanceType<typeof HttpServer>;

interface ServerOptions extends HttpOptions, Omit<TlsOptions, keyof HttpOptions> {}

interface Server extends Omit<TlsServerClass, keyof HttpServerInstance>, HttpServerInstance {}

interface ServerConstructor extends Omit<typeof tls.Server, 'prototype'> {
  new (opts?: ServerOptions | RequestListener | null, requestListener?: RequestListener): Server;
  (this: Server | unknown, opts?: ServerOptions | RequestListener | null, requestListener?: RequestListener): Server;
  readonly prototype: Server;
}

let debug: DebugImpl = debuglog('https', (fn) => {
  debug = fn;
});

const Server: ServerConstructor = function(
  this: unknown,
  opts?: ServerOptions | RequestListener | null,
  requestListener?: RequestListener,
): Server {
  if (new.target === undefined) return new Server(opts, requestListener);

  let ALPNProtocols: string[] | undefined = ['http/1.1'];
  if (typeof opts === 'function') {
    requestListener = opts;
    opts = kEmptyObject;
  } else if (opts == null) {
    opts = kEmptyObject;
  } else {
    validateObject(opts, 'options');
    // Only one of ALPNProtocols and ALPNCallback can be set, so make sure we
    // only set a default ALPNProtocols if the caller has not set either of them
    if (opts.ALPNProtocols || opts.ALPNCallback)
      ALPNProtocols = undefined;
  }

  // Vela: `tls.Server` is a class still, so it makes the server and is not called on it.
  const server = ReflectConstruct(TlsServerClass, [
    {
      noDelay: true,
      ALPNProtocols,
      ...opts,
    },
    _connectionListener,
  ], new.target) as Server;
  FunctionPrototypeCall(storeHTTPOptions, server, opts);

  server.httpAllowHalfOpen = false;

  if (requestListener) {
    server.addListener('request', requestListener);
  }

  server.addListener('tlsClientError', function addListener(this: Server, err: Error, conn: TLSSocket) {
    if (!this.emit('clientError', err, conn))
      conn.destroy(err);
  });

  server.timeout = 0;
  server.maxHeadersCount = null;
  server.on('listening', setupConnectionsTracking);
  return server;
} as ServerConstructor;

ObjectSetPrototypeOf(Server.prototype, tls.Server.prototype);
ObjectSetPrototypeOf(Server, tls.Server);

Server.prototype.closeAllConnections = HttpServer.prototype.closeAllConnections;

Server.prototype.closeIdleConnections = HttpServer.prototype.closeIdleConnections;

Server.prototype.setTimeout = HttpServer.prototype.setTimeout as Server['setTimeout'];

Server.prototype.close = function close(..._args) {
  httpServerPreClose(this);
  ReflectApply(tls.Server.prototype.close, this, arguments);
  return this;
};

Server.prototype[SymbolAsyncDispose] = async function(this: Server) {
  await FunctionPrototypeCall(promisify(this.close), this);
};

/** Creates a new `https.Server` instance. */
function createServer(opts?: ServerOptions | RequestListener | null, requestListener?: RequestListener): Server {
  return new Server(opts, requestListener);
}

// When proxying a HTTPS request, the following needs to be done:
// https://datatracker.ietf.org/doc/html/rfc9110#CONNECT
// 1. Send a CONNECT request to the proxy server.
// 2. Wait for 200 connection established response to establish the tunnel.
// 3. Perform TLS handshake with the endpoint over the socket.
// 4. Tunnel the request using the established connection.
//
// This function computes the tunnel configuration for HTTPS requests.
// The handling of the tunnel connection is done in createConnection.
function getTunnelConfigForProxiedHttps(agent: Agent, reqOptions: ConnectOptions): TunnelConfig | null {
  if (!agent[kProxyConfig]) {
    return null;
  }
  if ((reqOptions.protocol || agent.protocol) !== 'https:') {
    return null;
  }
  const shouldUseProxy = checkShouldUseProxy(agent[kProxyConfig], reqOptions);
  debug(`getTunnelConfigForProxiedHttps should use proxy for ${reqOptions.host}:${reqOptions.port}:`, shouldUseProxy);
  if (!shouldUseProxy) {
    return null;
  }
  const { auth, href } = agent[kProxyConfig];
  // The request is a HTTPS request, assemble the payload for establishing the tunnel.
  const ipType = isIP(reqOptions.host as string);
  // The request target must put IPv6 address in square brackets.
  // Here reqOptions is already processed by urlToHttpOptions so we'll add them back if necessary.
  // See https://www.rfc-editor.org/rfc/rfc3986#section-3.2.2
  const requestHost = ipType === 6 ? `[${reqOptions.host}]` : reqOptions.host;
  const requestPort = reqOptions.port || agent.defaultPort;
  const endpoint = `${requestHost}:${requestPort}`;
  // The ClientRequest constructor should already have validated the host and the port.
  // When the request options come from a string invalid characters would be stripped away,
  // when it's an object ERR_INVALID_CHAR would be thrown. Here we just assert in case
  // agent.createConnection() is called with invalid options.
  assert(!endpoint.includes('\r'));
  assert(!endpoint.includes('\n'));

  let payload = `CONNECT ${endpoint} HTTP/1.1\r\n`;
  // The parseProxyConfigFromEnv() method should have already validated the authorization header
  // value.
  if (auth) {
    payload += `proxy-authorization: ${auth}\r\n`;
  }
  if (agent.keepAlive || agent.maxSockets !== Infinity) {
    payload += 'proxy-connection: keep-alive\r\n';
  }
  payload += `host: ${endpoint}`;
  payload += '\r\n\r\n';

  const result: TunnelConfig = {
    __proto__: null,
    proxyTunnelPayload: payload,
    maxHeaderSize: reqOptions.maxHeaderSize || getOptionValue('--max-http-header-size') as number,
    requestOptions: {  // Options used for the request sent after the tunnel is established.
      __proto__: null,
      servername: reqOptions.servername || ipType ? undefined : reqOptions.host as string,
      ...reqOptions,
    },
  };
  debug(`updated request for HTTPS proxy ${href} with`, result);
  return result;
};

/** Vela: `tls.connect`, whose sockets are typed for TLS alone. */
function connectTLS(options: ConnectOptions, callback?: () => void): ProxySocket {
  return tls.connect(options as object as TLSSocketOptions, callback) as object as ProxySocket;
}

function establishTunnel(
  agent: Agent,
  socket: ProxySocket,
  options: ConnectOptions,
  tunnelConfig: TunnelConfig,
  afterSocket: AfterSocket,
): void {
  const { proxyTunnelPayload, maxHeaderSize } = tunnelConfig;
  // By default, the socket is in paused mode. Read to look for the 200
  // connection established response.
  function read(): void {
    let chunk: Buffer | null;
    while ((chunk = socket.read() as Buffer | null) !== null) {
      if (onProxyData(chunk)) {
        return;
      }
    }
    socket.once('readable', read);
  }

  function cleanup(): void {
    socket.removeListener('end', onProxyEnd);
    socket.removeListener('error', onProxyError);
    socket.removeListener('readable', read);
    socket.setTimeout(0);  // Clear the timeout for the tunnel establishment.
  }

  function onProxyError(err: Error): void {
    debug('onProxyError', err);
    cleanup();
    afterSocket(err, socket);
  }

  // Read the headers from the chunks and check for the status code. If it fails we
  // clean up the socket and return an error. Otherwise we establish the tunnel.
  let buffer: Buffer | undefined;
  function onProxyData(chunk: Buffer): boolean {
    debug('onProxyData', chunk.length);
    buffer = buffer === undefined ? chunk :
      Buffer.concat([buffer, chunk], buffer.length + chunk.length);
    const headerEndIndex = buffer.indexOf('\r\n\r\n');
    const headerLength = headerEndIndex === -1 ?
      buffer.length : headerEndIndex + 4;
    if (headerLength > maxHeaderSize) {
      debug(`Proxy response headers exceed ${maxHeaderSize} bytes, cleaning up`);
      cleanup();
      const err = new ERR_PROXY_TUNNEL(
        `Proxy response headers exceeded ${maxHeaderSize} bytes`);
      afterSocket(err, socket);
      return true;
    }
    if (headerEndIndex === -1) return false;
    const statusLineEndIndex = buffer.indexOf('\r\n');
    const statusLine = buffer.subarray(0, statusLineEndIndex).toString();
    const statusCode = statusLine.split(' ')[1];
    if (statusCode !== '200') {
      debug(`onProxyData receives ${statusCode}, cleaning up`);
      cleanup();
      const targetHost = proxyTunnelPayload.split('\r')[0].split(' ')[1];
      const message = `Failed to establish tunnel to ${targetHost} via ${agent[kProxyConfig]!.href}: ${statusLine}`;
      const err: TunnelError = new ERR_PROXY_TUNNEL(message);
      err.statusCode = NumberParseInt(statusCode);
      afterSocket(err, socket);
    } else {
      // https://datatracker.ietf.org/doc/html/rfc9110#CONNECT
      // RFC 9110 says that it can be 2xx but in the real world, proxy clients generally only
      // accepts 200.
      // Proxy servers are not supposed to send anything after the headers - the payload must be
      // be empty. So after this point we will proceed with the tunnel e.g. starting TLS handshake.
      debug('onProxyData receives 200, establishing tunnel');
      cleanup();

      // Reuse the tunneled socket to perform the TLS handshake with the endpoint,
      // then send the request.
      const requestOptions = tunnelConfig.requestOptions!;
      tunnelConfig.requestOptions = null;
      requestOptions.socket = socket;
      let tunneldSocket: ProxySocket;
      const onTLSHandshakeError = (err: Error): void => {
        debug('Propagate error event from tunneled socket to tunnel socket');
        afterSocket(err, tunneldSocket);
      };
      // tls.connect() validates options synchronously, and here it runs after
      // https.request() has returned, so a throw would be uncaught.
      try {
        tunneldSocket = connectTLS(requestOptions, () => {
          debug('TLS handshake over tunnel succeeded');
          tunneldSocket.removeListener('error', onTLSHandshakeError);
          afterSocket(null, tunneldSocket);
        });
      } catch (err) {
        debug('tls.connect() over tunnel threw', err);
        socket.destroy();
        afterSocket(err as Error, socket);
        return true;
      }
      if (requestOptions[kPerRequestCheckServerIdentity])
        tunneldSocket[kPerRequestCheckServerIdentity] = true;
      tunneldSocket.on('free', () => {
        debug('Propagate free event from tunneled socket to tunnel socket');
        socket.emit('free');
      });
      tunneldSocket.on('error', onTLSHandshakeError);
    }
    return true;
  }

  function onProxyEnd(): void {
    cleanup();
    const err = new ERR_PROXY_TUNNEL('Connection to establish proxy tunnel ended unexpectedly');
    afterSocket(err, socket);
  }

  const proxyTunnelTimeout = tunnelConfig.requestOptions!.timeout;
  debug('proxyTunnelTimeout', proxyTunnelTimeout, options.timeout);
  // It may be worth a separate timeout error/event.
  // But it also makes sense to treat the tunnel establishment timeout as
  // a normal timeout for the request.
  function onProxyTimeout(): void {
    debug('onProxyTimeout', proxyTunnelTimeout);
    cleanup();
    const err: TunnelError = new ERR_PROXY_TUNNEL(`Connection to establish proxy tunnel timed out after ${proxyTunnelTimeout}ms`);
    err.proxyTunnelTimeout = proxyTunnelTimeout;
    afterSocket(err, socket);
  }

  if (proxyTunnelTimeout && proxyTunnelTimeout > 0) {
    debug('proxy tunnel setTimeout', proxyTunnelTimeout);
    socket.setTimeout(proxyTunnelTimeout, onProxyTimeout);
  }

  socket.on('error', onProxyError);
  socket.on('end', onProxyEnd);
  socket.write(proxyTunnelPayload);

  read();
}

// HTTPS agents.
// See ProxyConfig in internal/http.js for how the connection should be handled
// when the agent is configured to use a proxy server.
function createConnection(this: Agent, ...args: unknown[]): ProxySocket {
  // XXX: This signature (port, host, options) is different from all the other
  // createConnection() methods.
  let options: ConnectOptions;
  let cb: AgentCallback | undefined;
  if (args[0] !== null && typeof args[0] === 'object') {
    options = args[0];
  } else if (args[1] !== null && typeof args[1] === 'object') {
    options = { ...args[1] };
  } else if (args[2] === null || typeof args[2] !== 'object') {
    options = {};
  } else {
    options = { ...args[2] };
  }
  if (typeof args[0] === 'number') {
    options.port = args[0];
  }
  if (typeof args[1] === 'string') {
    options.host = args[1];
  }
  if (typeof args[args.length - 1] === 'function') {
    cb = args[args.length - 1] as AgentCallback;
  }

  debug('createConnection', options);

  const reuseSession = options._agentKey &&
                       !options[kPerRequestCheckServerIdentity];
  if (reuseSession) {
    const session = this._getSession(options._agentKey!);
    if (session) {
      debug('reuse session for %j', options._agentKey);
      options = {
        session,
        ...options,
      };
    }
  }

  let socket: ProxySocket;
  const tunnelConfig = getTunnelConfigForProxiedHttps(this, options);
  debug(`https createConnection should use proxy for ${options.host}:${options.port}:`, tunnelConfig);

  if (!tunnelConfig) {
    socket = connectTLS(options);
  } else {
    const connectOptions = {
      ...this[kProxyConfig]!.proxyConnectionOptions,
    };
    debug('Create proxy socket', connectOptions);
    const onError = (err: Error): void => {
      cleanupAndPropagate(err, socket);
    };
    const proxyTunnelTimeout = tunnelConfig.requestOptions!.timeout;
    const onTimeout = (): void => {
      const err: TunnelError = new ERR_PROXY_TUNNEL(`Connection to establish proxy tunnel timed out after ${proxyTunnelTimeout}ms`);
      err.proxyTunnelTimeout = proxyTunnelTimeout;
      cleanupAndPropagate(err, socket);
    };
    const cleanupAndPropagate: AfterSocket = once((err: TunnelError | null, currentSocket: ProxySocket) => {
      debug('cleanupAndPropagate', err);
      socket.removeListener('error', onError);
      socket.removeListener('timeout', onTimeout);
      // An error occurred during tunnel establishment, in that case just destroy the socket.
      // and propagate the error to the callback.

      // When the error comes from unexpected status code, the stream is still in good shape,
      // in that case let req.onSocket handle the destruction instead.
      if (err && err.code === 'ERR_PROXY_TUNNEL' && !err.statusCode) {
        socket.destroy();
      }
      // This error should go to:
      // -> oncreate in Agent.prototype.createSocket
      // -> closure in Agent.prototype.addRequest or Agent.prototype.removeSocket
      if (cb) {
        cb(err, currentSocket);
      }
    });
    const onProxyConnection = (): void => {
      socket.removeListener('error', onError);
      establishTunnel(this, socket, options, tunnelConfig, cleanupAndPropagate);
    };
    if (this[kProxyConfig]!.protocol === 'http:') {
      socket = net.connect(connectOptions, onProxyConnection) as ProxySocket;
    } else {
      socket = connectTLS(connectOptions, onProxyConnection);
    }

    socket.on('error', onError);
    if (proxyTunnelTimeout) {
      socket.setTimeout(proxyTunnelTimeout, onTimeout);
    }
    socket[kWaitForProxyTunnel] = true;
  }

  if (options[kPerRequestCheckServerIdentity])
    socket[kPerRequestCheckServerIdentity] = true;

  if (reuseSession) {
    // Cache new session for reuse
    socket.on('session', (session: Buffer) => {
      this._cacheSession(options._agentKey!, session);
    });

    // Evict session on error
    socket.once('close', (err: unknown) => {
      if (err)
        this._evictSession(options._agentKey!);
    });
  }

  return socket;
}

/** Creates a new `HttpAgent` instance. */
const Agent: AgentConstructor = function(this: Agent, given?: AgentOptions): Agent | void {
  if (!(this instanceof Agent))
    return new Agent(given);

  const options: AgentOptions = { __proto__: null, ...given };
  options.defaultPort ??= 443;
  options.protocol ??= 'https:';
  FunctionPrototypeCall(HttpAgent, this, options);

  this.maxCachedSessions = this.options.maxCachedSessions!;
  if (this.maxCachedSessions === undefined)
    this.maxCachedSessions = 100;

  this._sessionCache = {
    map: {},
    list: [],
  };
} as AgentConstructor;
ObjectSetPrototypeOf(Agent.prototype, HttpAgent.prototype);
ObjectSetPrototypeOf(Agent, HttpAgent);
Agent.prototype.createConnection = createConnection;
Agent.prototype.keepSocketAlive = function keepSocketAlive(socket: ProxySocket) {
  if (socket[kPerRequestCheckServerIdentity])
    return false;

  return FunctionPrototypeCall(HttpAgent.prototype.keepSocketAlive, this, socket);
};

function getPfxAgentKey(pfx: unknown, passphrase: string | undefined): unknown {
  if (!ArrayIsArray(pfx))
    return pfx;

  let key = '';
  for (let i = 0; i < pfx.length; i++) {
    const value = pfx[i];
    const raw = value?.buf || value;
    const pass = value?.passphrase || passphrase;
    key += `:${raw}:${pass}`;
  }
  return key;
}

/** Gets a unique name for a set of options. */
Agent.prototype.getName = function getName(options = kEmptyObject) {
  let name = FunctionPrototypeCall(HttpAgent.prototype.getName, this, options);

  name += ':';
  if (options.ca)
    name += options.ca;

  name += ':';
  if (options.cert)
    name += options.cert;

  name += ':';
  if (options.clientCertEngine)
    name += options.clientCertEngine;

  name += ':';
  if (options.ciphers)
    name += options.ciphers;

  name += ':';
  if (options.key)
    name += options.key;

  name += ':';
  if (options.pfx)
    name += getPfxAgentKey(options.pfx, options.passphrase);

  name += ':';
  if (options.rejectUnauthorized !== undefined)
    name += options.rejectUnauthorized;

  name += ':';
  if (options.servername && options.servername !== options.host)
    name += options.servername;

  name += ':';
  if (options.minVersion)
    name += options.minVersion;

  name += ':';
  if (options.maxVersion)
    name += options.maxVersion;

  name += ':';
  if (options.secureProtocol)
    name += options.secureProtocol;

  name += ':';
  if (options.crl)
    name += options.crl;

  name += ':';
  if (options.honorCipherOrder !== undefined)
    name += options.honorCipherOrder;

  name += ':';
  if (options.ecdhCurve)
    name += options.ecdhCurve;

  name += ':';
  if (options.dhparam)
    name += options.dhparam;

  name += ':';
  if (options.secureOptions !== undefined)
    name += options.secureOptions;

  name += ':';
  if (options.sessionIdContext)
    name += options.sessionIdContext;

  name += ':';
  if (options.sigalgs)
    name += JSONStringify(options.sigalgs);

  name += ':';
  if (options.privateKeyIdentifier)
    name += options.privateKeyIdentifier;

  name += ':';
  if (options.privateKeyEngine)
    name += options.privateKeyEngine;

  if (options[kPerRequestCheckServerIdentity])
    name += `:${options[kPerRequestCheckServerIdentity]}`;

  return name;
};

Agent.prototype._getSession = function _getSession(key) {
  return this._sessionCache.map[key];
};

Agent.prototype._cacheSession = function _cacheSession(key, session) {
  // Cache is disabled
  if (this.maxCachedSessions === 0)
    return;

  // Fast case - update existing entry
  if (this._sessionCache.map[key]) {
    this._sessionCache.map[key] = session;
    return;
  }

  // Put new entry
  if (this._sessionCache.list.length >= this.maxCachedSessions) {
    const oldKey = ArrayPrototypeShift(this._sessionCache.list) as string;
    debug('evicting %j', oldKey);
    delete this._sessionCache.map[oldKey];
  }

  ArrayPrototypePush(this._sessionCache.list, key);
  this._sessionCache.map[key] = session;
};

Agent.prototype._evictSession = function _evictSession(key) {
  const index = ArrayPrototypeIndexOf(this._sessionCache.list, key);
  if (index === -1)
    return;

  ArrayPrototypeSplice(this._sessionCache.list, index, 1);
  delete this._sessionCache.map[key];
};

function hasAgentCheckServerIdentity(options: HttpsRequestOptions): boolean {
  let { agent } = options;
  if (agent === false)
    return false;

  if (agent === null || agent === undefined) {
    if (typeof options.createConnection === 'function')
      return false;
    agent = https.globalAgent;
  }

  return (agent as Partial<Agent>)?.options?.checkServerIdentity !== undefined;
}

/** Makes a request to a secure web server. */
function request(
  input: string | URL | HttpsRequestOptions,
  options?: HttpsRequestOptions | ResponseListener | null,
  cb?: ResponseListener,
): ClientRequest;
function request(...args: unknown[]): ClientRequest {
  let options: HttpsRequestOptions = {};

  if (typeof args[0] === 'string') {
    const urlStr = ArrayPrototypeShift(args) as string;
    options = urlToHttpOptions(new URL(urlStr));
  } else if (isURL(args[0])) {
    options = urlToHttpOptions(ArrayPrototypeShift(args) as URL);
  }

  if (args[0] && typeof args[0] !== 'function') {
    ObjectAssign(options, ArrayPrototypeShift(args) as HttpsRequestOptions);
  }

  if (options.checkServerIdentity !== undefined &&
      options.checkServerIdentity !== tls.checkServerIdentity &&
      !hasAgentCheckServerIdentity(options)) {
    options[kPerRequestCheckServerIdentity] =
      ++perRequestCheckServerIdentityIndex;
  }

  options._defaultAgent = https.globalAgent;
  ArrayPrototypeUnshift(args, options);

  return ReflectConstruct(ClientRequest, args) as ClientRequest;
}

/** Makes a GET request to a secure web server. */
function get(
  input: string | URL | HttpsRequestOptions,
  options?: HttpsRequestOptions | ResponseListener | null,
  cb?: ResponseListener,
): ClientRequest {
  const req = request(input, options, cb);
  req.end();
  return req;
}

const globalAgent = getGlobalAgent(getOptionValue('--use-env-proxy') ? process.env : undefined, Agent);

const https = {
  Agent,
  globalAgent,
  Server,
  createServer,
  get,
  request,
};

export default https;
export { https as 'module.exports' };
export { Agent, globalAgent, Server, createServer, get, request };
export type { AgentOptions, HttpsRequestOptions as RequestOptions, ServerOptions };
