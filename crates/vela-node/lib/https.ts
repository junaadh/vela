// Ported from Node.js v26.12.1, lib/https.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import http, {
  HttpAgentClass,
  ClientRequest,
  _connectionListener,
  type AgentOptions,
  type IncomingMessage,
  type RequestOptions,
  type ServerResponse,
} from 'node:http';
import tls, { TlsServerClass, type TLSSocketClass as TLSSocket, type TLSSocketOptions } from 'node:tls';
import { URL } from 'node:url';
import { validateFunction, validateNumber, validateObject } from 'node:internal/validators';

const {
  ObjectAssign,
  ReflectConstruct,
  SafeSet,
} = primordials;

function stringifyKey(val: unknown): string {
  if (val == null) return '';
  if (typeof val === 'string') return val;
  if (ArrayBuffer.isView(val)) {
    return Buffer.from(val.buffer, val.byteOffset, val.byteLength).toString('base64');
  }
  if (Array.isArray(val)) return val.map(stringifyKey).join(',');
  if (typeof val === 'object') {
    const obj = val as Record<string, unknown>;
    const parts: string[] = [];
    if (obj.buf !== undefined) parts.push(`buf:${stringifyKey(obj.buf)}`);
    if (obj.pem !== undefined) parts.push(`pem:${stringifyKey(obj.pem)}`);
    if (obj.passphrase !== undefined) parts.push(`pass:${String(obj.passphrase)}`);
    if (parts.length > 0) return `{${parts.join(';')}}`;
  }
  return String(val);
}

class Agent extends HttpAgentClass {
  defaultPort = 443;
  protocol = 'https:';
  maxCachedSessions: number;
  _sessionCache: { map: Record<string, Buffer>; list: string[] };

  constructor(options?: AgentOptions & TLSSocketOptions & { maxCachedSessions?: number }) {
    super(ObjectAssign({ defaultPort: 443, protocol: 'https:' }, options ?? {}));
    this.maxCachedSessions = options?.maxCachedSessions ?? 100;
    this._sessionCache = { map: {}, list: [] };
  }

  getName(options: Record<string, unknown> = {}): string {
    let name = super.getName(options);
    name += ':';
    if (options.ca) name += stringifyKey(options.ca);
    name += ':';
    if (options.cert) name += stringifyKey(options.cert);
    name += ':';
    if (options.clientCertEngine) name += options.clientCertEngine;
    name += ':';
    if (options.ciphers) name += options.ciphers;
    name += ':';
    if (options.key) name += stringifyKey(options.key);
    name += ':';
    if (options.pfx) name += stringifyKey(options.pfx);
    name += ':';
    if (options.rejectUnauthorized !== undefined) name += options.rejectUnauthorized;
    name += ':';
    if (options.servername && options.servername !== options.host) name += options.servername;
    name += ':';
    if (options.minVersion) name += options.minVersion;
    name += ':';
    if (options.maxVersion) name += options.maxVersion;
    name += ':';
    if (options.secureProtocol) name += options.secureProtocol;
    name += ':';
    if (options.crl) name += stringifyKey(options.crl);
    name += ':';
    if (options.honorCipherOrder !== undefined) name += options.honorCipherOrder;
    name += ':';
    if (options.ecdhCurve) name += options.ecdhCurve;
    name += ':';
    if (options.dhparam) name += options.dhparam;
    name += ':';
    if (options.secureOptions) name += options.secureOptions;
    name += ':';
    if (options.sessionIdContext) name += options.sessionIdContext;
    name += ':';
    if (options.sigalgs) name += options.sigalgs;
    name += ':';
    if (options.privateKeyIdentifier) name += options.privateKeyIdentifier;
    name += ':';
    if (options.privateKeyEngine) name += options.privateKeyEngine;
    return name;
  }

  _createRawSocket(options: Record<string, unknown>): TLSSocket {
    const opts = ObjectAssign({}, this.options, options) as Record<string, unknown>;
    // HTTP options.path is the request URL path (e.g. '/'), NOT a Unix socket path.
    delete opts.path;
    if (opts.socketPath) {
      opts.path = opts.socketPath;
    } else if (opts.port === undefined) {
      opts.port = 443;
    }
    return tls.connect(opts as TLSSocketOptions);
  }
}

function CallableAgent(
  this: unknown,
  options?: AgentOptions & TLSSocketOptions,
): Agent {
  if (new.target) {
    return ReflectConstruct(Agent, [options], new.target) as Agent;
  }
  return new Agent(options);
}
CallableAgent.prototype = Agent.prototype;

export const globalAgent = new Agent({ keepAlive: true, scheduling: 'lifo', timeout: 5000 });

type RequestListener = (req: IncomingMessage, res: ServerResponse) => void;

class Server extends TlsServerClass {
  timeout = 0;
  keepAliveTimeout = 5000;
  keepAliveTimeoutBuffer = 1000;
  headersTimeout = 60000;
  requestTimeout = 300000;
  maxHeadersCount: number | null = null;
  maxRequestsPerSocket = 0;
  IncomingMessage?: unknown;
  ServerResponse?: unknown;
  #activeSockets: Set<TLSSocket> = new SafeSet();
  #idleSockets: Set<TLSSocket> = new SafeSet();
  #closingHttp = false;

  constructor(
    opts?: TLSSocketOptions | RequestListener,
    requestListener?: RequestListener,
  ) {
    let options: TLSSocketOptions = {};
    let listener = requestListener;
    if (typeof opts === 'function') {
      listener = opts;
    } else if (opts !== undefined) {
      validateObject(opts, 'options');
      options = ObjectAssign({}, opts);
    }
    super(options);

    const optRecord = options as Record<string, unknown>;
    if (typeof optRecord.IncomingMessage === 'function') {
      this.IncomingMessage = optRecord.IncomingMessage;
    }
    if (typeof optRecord.ServerResponse === 'function') {
      this.ServerResponse = optRecord.ServerResponse;
    }
    if (optRecord.keepAliveTimeout !== undefined) {
      validateNumber(optRecord.keepAliveTimeout, 'options.keepAliveTimeout');
      this.keepAliveTimeout = optRecord.keepAliveTimeout as number;
    }
    if (optRecord.keepAliveTimeoutBuffer !== undefined) {
      validateNumber(optRecord.keepAliveTimeoutBuffer, 'options.keepAliveTimeoutBuffer');
      this.keepAliveTimeoutBuffer = optRecord.keepAliveTimeoutBuffer as number;
    }
    if (optRecord.headersTimeout !== undefined) {
      validateNumber(optRecord.headersTimeout, 'options.headersTimeout');
      this.headersTimeout = optRecord.headersTimeout as number;
    }
    if (optRecord.requestTimeout !== undefined) {
      validateNumber(optRecord.requestTimeout, 'options.requestTimeout');
      this.requestTimeout = optRecord.requestTimeout as number;
    }

    if (typeof listener === 'function') {
      this.on('request', listener);
    }

    this.on('secureConnection', (socket: TLSSocket) => {
      _connectionListener(this, socket, this.#activeSockets, this.#idleSockets);
    });
  }

  setTimeout(msecs?: number | (() => void), callback?: () => void): this {
    if (typeof msecs === 'function') {
      this.on('timeout', msecs);
    } else {
      this.timeout = msecs ?? 0;
      if (callback) {
        validateFunction(callback, 'callback');
        this.on('timeout', callback);
      }
    }
    return this;
  }

  closeAllConnections(): void {
    this.#activeSockets.forEach((sock) => {
      sock.destroy();
    });
    this.#activeSockets.clear();
    this.#idleSockets.clear();
  }

  closeIdleConnections(): void {
    this.#idleSockets.forEach((sock) => {
      sock.destroy();
    });
    this.#idleSockets.clear();
  }

  close(cb?: (err?: Error) => void): this {
    this.#closingHttp = true;
    super.close(cb);
    this.closeIdleConnections();
    return this;
  }

  _dropSocketIfClosing(socket: TLSSocket): void {
    if (!this.#closingHttp || socket.destroyed) return;
    if (typeof socket.destroySoon === 'function') {
      socket.destroySoon();
    } else {
      socket.end();
    }
  }
}

function CallableServer(
  this: unknown,
  opts?: TLSSocketOptions | RequestListener,
  requestListener?: RequestListener,
): Server {
  if (new.target) {
    return ReflectConstruct(Server, [opts, requestListener], new.target) as Server;
  }
  return new Server(opts, requestListener);
}
CallableServer.prototype = Server.prototype;

export function createServer(
  opts?: TLSSocketOptions | RequestListener,
  requestListener?: RequestListener,
): Server {
  return new Server(opts, requestListener);
}

function normalizeHttpsArgs(
  input: string | URL | (RequestOptions & TLSSocketOptions),
  options?: (RequestOptions & TLSSocketOptions) | ((res: IncomingMessage) => void),
  cb?: (res: IncomingMessage) => void,
): [RequestOptions & TLSSocketOptions, ((res: IncomingMessage) => void) | undefined] {
  let opts: RequestOptions & TLSSocketOptions;
  let callback = cb;
  if (typeof input === 'string' || input instanceof URL) {
    const u = typeof input === 'string' ? new URL(input) : input;
    opts = {
      protocol: u.protocol || 'https:',
      hostname: u.hostname,
      port: u.port ? Number(u.port) : 443,
      path: `${u.pathname}${u.search}`,
    };
    if (typeof options === 'function') {
      callback = options;
    } else if (options) {
      opts = ObjectAssign(opts, options);
    }
  } else {
    opts = ObjectAssign({ protocol: 'https:', defaultPort: 443 }, input ?? {});
    if (typeof options === 'function') {
      callback = options;
    }
  }
  if (opts.defaultPort === undefined) {
    opts.defaultPort = 443;
  }
  if (opts.protocol === undefined) {
    opts.protocol = 'https:';
  }
  if (opts.agent === undefined && opts.createConnection === undefined) {
    opts.agent = globalAgent;
  } else if (opts.agent === false && opts.createConnection === undefined) {
    opts.createConnection = (connectOpts: Record<string, unknown>) => {
      const tlsOpts = ObjectAssign({}, opts, connectOpts) as Record<string, unknown>;
      delete tlsOpts.path;
      if (tlsOpts.socketPath) tlsOpts.path = tlsOpts.socketPath;
      return tls.connect(tlsOpts as TLSSocketOptions);
    };
  }
  return [opts, callback];
}

export function request(
  input: string | URL | (RequestOptions & TLSSocketOptions),
  options?: (RequestOptions & TLSSocketOptions) | ((res: IncomingMessage) => void),
  cb?: (res: IncomingMessage) => void,
): ClientRequest {
  const [opts, callback] = normalizeHttpsArgs(input, options, cb);
  return http.request(opts, callback);
}

export function get(
  input: string | URL | (RequestOptions & TLSSocketOptions),
  options?: (RequestOptions & TLSSocketOptions) | ((res: IncomingMessage) => void),
  cb?: (res: IncomingMessage) => void,
): ClientRequest {
  const req = request(input, options, cb);
  req.end();
  return req;
}

const httpsExports = {
  Agent: CallableAgent,
  globalAgent,
  Server: CallableServer,
  createServer,
  request,
  get,
};

export {
  CallableAgent as Agent,
  CallableServer as Server,
  httpsExports as 'module.exports',
};
export default httpsExports;
