// Ported from Node.js v26.12.1, lib/tls.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import net, { NetServerClass, NetSocketClass, type SocketOptions } from 'node:net';
import { codes } from 'node:internal/errors';
import { validateObject } from 'node:internal/validators';
import {
  close as hostTlsClose,
  connect as hostTlsConnect,
  read as hostTlsRead,
  rootCertificates as hostRootCertificates,
  shutdown as hostTlsShutdown,
  upgradeClient as hostTlsUpgradeClient,
  upgradeServer as hostTlsUpgradeServer,
  write as hostTlsWrite,
} from 'vela:node/tls';

const {
  ArrayIsArray,
  Error,
  JSONParse,
  Number,
  ObjectAssign,
  ObjectFreeze,
  ReflectConstruct,
  String,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeToLowerCase,
} = primordials;

export const CLIENT_RENEG_LIMIT = 3;
export const CLIENT_RENEG_WINDOW = 600;
export const DEFAULT_CIPHERS = 'TLS_AES_256_GCM_SHA384:TLS_CHACHA20_POLY1305_SHA256:TLS_AES_128_GCM_SHA256';
export const DEFAULT_ECDH_CURVE = 'auto';
export const DEFAULT_MIN_VERSION = 'TLSv1.2';
export const DEFAULT_MAX_VERSION = 'TLSv1.3';
export const rootCertificates: readonly string[] = ObjectFreeze(hostRootCertificates());

export interface SecureContextOptions {
  ca?: unknown;
  cert?: unknown;
  ciphers?: string;
  key?: unknown;
  passphrase?: string;
  pfx?: unknown;
  minVersion?: string;
  maxVersion?: string;
  secureProtocol?: string;
  servername?: string;
  ALPNProtocols?: unknown;
  requestCert?: boolean;
  rejectUnauthorized?: boolean;
}

export class SecureContext {
  context: Record<string, unknown>;

  constructor(options?: SecureContextOptions) {
    this.context = ObjectAssign({}, options ?? {});
  }
}

export function createSecureContext(options?: SecureContextOptions): SecureContext {
  return new SecureContext(options);
}

export interface TLSSocketOptions extends SocketOptions, SecureContextOptions {
  isServer?: boolean;
  server?: NetServerClass;
  secureContext?: SecureContext;
  SNICallback?: unknown;
  host?: string;
  port?: number;
  path?: string;
  socketPath?: string;
  socket?: NetSocketClass;
}

function pemToString(val: unknown): string {
  if (val == null) return '';
  if (typeof val === 'string') return val;
  if (Buffer.isBuffer(val)) return val.toString('utf8');
  if (ArrayBuffer.isView(val)) {
    return Buffer.from(val.buffer, val.byteOffset, val.byteLength).toString('utf8');
  }
  if (ArrayIsArray(val)) {
    const parts: string[] = [];
    for (let i = 0; i < val.length; i++) {
      const s = pemToString(val[i]);
      if (s) parts.push(s);
    }
    return parts.join('\n');
  }
  if (typeof val === 'object' && 'pem' in (val as Record<string, unknown>)) {
    return pemToString((val as Record<string, unknown>).pem);
  }
  return '';
}

function alpnToString(val: unknown): string {
  if (val == null) return '';
  if (typeof val === 'string') return val;
  if (ArrayIsArray(val)) {
    const out: string[] = [];
    for (let i = 0; i < val.length; i++) {
      const item = val[i];
      if (typeof item === 'string') out.push(item);
      else if (Buffer.isBuffer(item)) out.push(item.toString('utf8'));
      else if (ArrayBuffer.isView(item)) {
        out.push(Buffer.from(item.buffer, item.byteOffset, item.byteLength).toString('utf8'));
      }
    }
    return out.join('\n');
  }
  if (Buffer.isBuffer(val) || ArrayBuffer.isView(val)) {
    const buf = Buffer.isBuffer(val)
      ? val
      : Buffer.from(val.buffer, val.byteOffset, val.byteLength);
    // Wire format: length-prefixed protocol names.
    const out: string[] = [];
    let off = 0;
    while (off < buf.length) {
      const len = buf[off++];
      if (len === 0 || off + len > buf.length) break;
      out.push(buf.subarray(off, off + len).toString('utf8'));
      off += len;
    }
    return out.join('\n');
  }
  return '';
}

function buildTlsCfg(opts: TLSSocketOptions): string[] {
  const ctx = (opts.secureContext?.context ?? {}) as SecureContextOptions;
  const servername = typeof opts.servername === 'string'
    ? opts.servername
    : typeof ctx.servername === 'string'
      ? ctx.servername
      : '';
  const caPem = pemToString(opts.ca ?? ctx.ca);
  const certPem = pemToString(opts.cert ?? ctx.cert);
  const keyPem = pemToString(opts.key ?? ctx.key);
  const alpn = alpnToString(opts.ALPNProtocols ?? ctx.ALPNProtocols);
  const envReject = process.env.NODE_TLS_REJECT_UNAUTHORIZED;
  let rejectUnauthorized: boolean;
  if (opts.rejectUnauthorized !== undefined) {
    rejectUnauthorized = Boolean(opts.rejectUnauthorized);
  } else if (ctx.rejectUnauthorized !== undefined) {
    rejectUnauthorized = Boolean(ctx.rejectUnauthorized);
  } else if (opts.isServer) {
    rejectUnauthorized = opts.requestCert ? true : false;
  } else {
    rejectUnauthorized = envReject !== '0';
  }
  const requestCert = Boolean(opts.requestCert ?? ctx.requestCert ?? false);
  const minVersion = String(opts.minVersion ?? ctx.minVersion ?? '');
  const maxVersion = String(opts.maxVersion ?? ctx.maxVersion ?? '');
  const unixPath = String(opts.path ?? opts.socketPath ?? '');
  return [
    servername,
    caPem,
    certPem,
    keyPem,
    alpn,
    rejectUnauthorized ? '1' : '0',
    requestCert ? '1' : '0',
    minVersion,
    maxVersion,
    unixPath,
  ];
}

function makeTlsError(errno: number, code: string, message: string): Error {
  const err = new Error(message || code || 'TLS error') as Error & {
    code?: string;
    errno?: number;
  };
  if (code) err.code = code;
  if (errno !== 0) err.errno = errno;
  return err;
}

interface TlsMeta {
  authorized: boolean;
  authorizationError: string | null;
  protocol: string;
  cipherName: string;
  alpnProtocol: string;
  localAddress: string;
  localFamily: string;
  localPort: number;
  remoteAddress: string;
  remoteFamily: string;
  remotePort: number;
  peerCertificate: Record<string, unknown> | null;
}

class TLSSocket extends NetSocketClass {
  encrypted = true;
  authorized = false;
  authorizationError: string | null = null;
  alpnProtocol: string | false = false;
  servername: string | false = false;

  #tlsId = 0;
  #tlsReading = false;
  #tlsEof = false;
  #tlsClosed = false;
  #isServer = false;
  #tlsServer: NetServerClass | null = null;
  #rawSocket: NetSocketClass | null = null;
  #tlsOptions: TLSSocketOptions;
  #protocol: string | null = null;
  #cipherName = '';
  #peerCert: Record<string, unknown> | null = null;
  #tlsBytesDispatched = 0;
  #tlsPendingWrites: Array<{ data: number[]; callback: (err?: Error | null) => void }> = [];
  #tlsPendingEnd: ((err?: Error | null) => void) | null = null;

  constructor(socket?: NetSocketClass, options?: TLSSocketOptions) {
    const opts = options ?? {};
    super(opts);
    this.#tlsOptions = ObjectAssign({}, opts);
    this.#isServer = Boolean(opts.isServer);
    this.#tlsServer = opts.server ?? null;
    if (this.#tlsServer) {
      this.server = this.#tlsServer;
      this._server = this.#tlsServer;
    }
    if (typeof opts.servername === 'string' && opts.servername.length > 0) {
      this.servername = opts.servername;
    }

    this.on('finish', () => {
      if (this.#tlsEof && !this.destroyed) {
        process.nextTick(() => {
          if (!this.destroyed) this.destroy();
        });
      }
    });

    if (socket !== undefined) {
      this.#rawSocket = socket;
      this.connecting = true;
      const startUpgrade = (): void => {
        const handleId = socket._detachHandle();
        if (handleId === 0) {
          const err = makeTlsError(0, 'ERR_SOCKET_CLOSED', 'underlying socket is not connected');
          this.#onHandshakeError(err);
          return;
        }
        const cfg = buildTlsCfg(this.#tlsOptions);
        const promise = this.#isServer
          ? hostTlsUpgradeServer(handleId, cfg)
          : hostTlsUpgradeClient(handleId, cfg);
        promise.then(
          ([errno, errCode, errMsg, tlsId, metaJson]) => {
            this.#onHandshakeResult(errno, errCode, errMsg, tlsId, metaJson);
          },
          (err: unknown) => {
            this.#onHandshakeError(err instanceof Error ? err : new Error(String(err)));
          },
        );
      };
      if (socket.connecting) {
        socket.once('connect', startUpgrade);
        socket.once('error', (err: Error) => this.#onHandshakeError(err));
      } else {
        startUpgrade();
      }
    }
  }

  get bytesWritten(): number {
    return this.#tlsBytesDispatched + this.writableLength;
  }

  connect(...args: unknown[]): this {
    let opts: TLSSocketOptions = ObjectAssign({}, this.#tlsOptions);
    let cb: (() => void) | undefined;
    if (typeof args[0] === 'number') {
      opts.port = args[0];
      if (typeof args[1] === 'string') {
        opts.host = args[1];
        if (typeof args[2] === 'function') cb = args[2] as () => void;
      } else if (typeof args[1] === 'function') {
        cb = args[1] as () => void;
      }
    } else if (args[0] && typeof args[0] === 'object') {
      opts = ObjectAssign(opts, args[0] as TLSSocketOptions);
      if (typeof args[1] === 'function') cb = args[1] as () => void;
    }
    this.#tlsOptions = opts;
    if (cb) this.once('secureConnect', cb);
    if (opts.timeout !== undefined) {
      this.setTimeout(opts.timeout as number);
    }

    const host = typeof opts.host === 'string' && opts.host.length > 0 ? opts.host : 'localhost';
    const port = Number(opts.port ?? 443);
    if (!opts.servername && !net.isIP(host)) {
      opts.servername = host;
      this.servername = host;
    }

    this.connecting = true;
    const cfg = buildTlsCfg(opts);
    hostTlsConnect(host, port, cfg).then(
      ([errno, errCode, errMsg, tlsId, metaJson]) => {
        this.#onHandshakeResult(errno, errCode, errMsg, tlsId, metaJson);
      },
      (err: unknown) => {
        this.#onHandshakeError(err instanceof Error ? err : new Error(String(err)));
      },
    );
    return this;
  }

  #onHandshakeError(err: Error): void {
    this.connecting = false;
    this.pending = true;
    const writes = this.#tlsPendingWrites;
    this.#tlsPendingWrites = [];
    for (let i = 0; i < writes.length; i++) {
      writes[i].callback(err);
    }
    if (this.#tlsPendingEnd) {
      const endCb = this.#tlsPendingEnd;
      this.#tlsPendingEnd = null;
      endCb(err);
    }
    if (this.#isServer && this.#tlsServer) {
      this.#tlsServer.emit('tlsClientError', err, this);
      this.destroy();
    } else {
      this.destroy(err);
    }
  }

  #onHandshakeResult(
    errno: number,
    errCode: string,
    errMsg: string,
    tlsId: number,
    metaJson: string,
  ): void {
    if (errno !== 0 || errCode !== '' || tlsId === 0) {
      this.#onHandshakeError(makeTlsError(errno, errCode, errMsg));
      return;
    }
    this.#tlsId = tlsId;
    this._handle = { reading: false };
    this.connecting = false;
    this.pending = false;

    if (metaJson) {
      try {
        const meta = JSONParse(metaJson) as TlsMeta;
        this.authorized = Boolean(meta.authorized);
        this.authorizationError = meta.authorizationError ?? null;
        this.#protocol = meta.protocol || null;
        this.#cipherName = meta.cipherName || '';
        this.alpnProtocol = meta.alpnProtocol ? meta.alpnProtocol : false;
        if (meta.localAddress) {
          this.localAddress = meta.localAddress;
          this.localFamily = meta.localFamily;
          this.localPort = meta.localPort;
        }
        if (meta.remoteAddress) {
          this.remoteAddress = meta.remoteAddress;
          this.remoteFamily = meta.remoteFamily;
          this.remotePort = meta.remotePort;
        }
        if (meta.peerCertificate) {
          const cert = ObjectAssign({}, meta.peerCertificate);
          if (typeof cert.rawBase64 === 'string') {
            cert.raw = Buffer.from(cert.rawBase64, 'base64');
            delete cert.rawBase64;
          }
          this.#peerCert = cert;
        }
      } catch {
        // Ignore metadata parse failure.
      }
    }

    this.#flushPendingTlsWrites();

    if (this.#isServer) {
      this.emit('secure');
      if (this.#tlsServer) {
        this.#tlsServer.emit('secureConnection', this);
      }
    } else {
      this.emit('connect');
      this.emit('ready');
      this.emit('secureConnect');
    }

    if (!this.destroyed && !this.#tlsClosed) {
      this.#startTlsReadLoop();
    }
  }

  #flushPendingTlsWrites(): void {
    if (this.#tlsId === 0) return;
    const writes = this.#tlsPendingWrites;
    this.#tlsPendingWrites = [];
    for (let i = 0; i < writes.length; i++) {
      this.#doTlsWrite(writes[i].data, writes[i].callback);
    }
    if (this.#tlsPendingEnd !== null) {
      const cb = this.#tlsPendingEnd;
      this.#tlsPendingEnd = null;
      this.#doTlsShutdown(cb);
    }
  }

  #doTlsWrite(data: number[], callback: (err?: Error | null) => void): void {
    const id = this.#tlsId;
    if (id === 0) {
      callback(makeTlsError(-9, 'ERR_SOCKET_CLOSED', 'socket is closed'));
      return;
    }
    hostTlsWrite(id, data).then(
      ([errno, errMsg]) => {
        if (errno !== 0 || errMsg !== '') {
          callback(makeTlsError(errno, 'EIO', errMsg));
        } else {
          this.#tlsBytesDispatched += data.length;
          callback(null);
        }
      },
      (err: unknown) => callback(err as Error),
    );
  }

  #doTlsShutdown(callback: (err?: Error | null) => void): void {
    const id = this.#tlsId;
    if (id === 0) {
      callback(null);
      return;
    }
    hostTlsShutdown(id).then(
      () => {
        callback(null);
        if (this.#tlsEof || !this.readable) {
          this.#closeTlsHandle();
        }
      },
      () => callback(null),
    );
  }

  #closeTlsHandle(): void {
    if (this.#tlsClosed) return;
    this.#tlsClosed = true;
    this.#tlsReading = false;
    this._handle = null;
    const id = this.#tlsId;
    this.#tlsId = 0;
    if (id !== 0) {
      hostTlsClose(id);
    }
    if (this.#rawSocket && !this.#rawSocket.destroyed) {
      this.#rawSocket.destroy();
    }
  }

  #startTlsReadLoop(): void {
    if (this.#tlsClosed || this.#tlsEof || this.#tlsId === 0) return;
    if (this.#tlsReading) return;
    this.#tlsReading = true;
    if (this._handle) this._handle.reading = true;
    const id = this.#tlsId;
    const step = (): void => {
      if (this.#tlsClosed || this.#tlsEof || this.#tlsId !== id) {
        this.#tlsReading = false;
        return;
      }
      hostTlsRead(id).then(
        ([errno, errMsg, bytes]) => {
          if (this.#tlsClosed || this.#tlsId !== id) {
            this.#tlsReading = false;
            return;
          }
          if (errno !== 0 || errMsg !== '') {
            this.#tlsReading = false;
            this.destroy(makeTlsError(errno, 'ECONNRESET', errMsg));
            return;
          }
          if (bytes.length === 0) {
            this.#tlsEof = true;
            this.#tlsReading = false;
            this.push(null);
            if (this.readableLength === 0) {
              this.read(0);
            }
            return;
          }
          const chunk = Buffer.from(bytes);
          this.bytesRead += chunk.length;
          const keepGoing = this.push(chunk);
          if (keepGoing && !this.#tlsClosed && !this.#tlsEof) {
            step();
          } else {
            this.#tlsReading = false;
          }
        },
        (err: unknown) => {
          this.#tlsReading = false;
          if (!this.#tlsClosed) {
            this.destroy(err instanceof Error ? err : new Error(String(err)));
          }
        },
      );
    };
    step();
  }

  _read(_size?: number): void {
    if (this.#tlsId !== 0) {
      this.#startTlsReadLoop();
    } else {
      // Remember that the consumer asked for data so we start reading once connected.
      this.#tlsReading = false;
    }
  }

  _write(
    chunk: string | Buffer | Uint8Array,
    encoding: BufferEncoding,
    callback: (err?: Error | null) => void,
  ): void {
    let buf: Buffer;
    if (typeof chunk === 'string') {
      buf = Buffer.from(chunk, encoding || 'utf8');
    } else if (Buffer.isBuffer(chunk)) {
      buf = chunk;
    } else {
      buf = Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength);
    }
    const bytes: number[] = [];
    for (let i = 0; i < buf.length; i++) {
      bytes.push(buf[i]);
    }
    if (this.#tlsId === 0) {
      if (this.connecting) {
        this.#tlsPendingWrites.push({ data: bytes, callback });
        return;
      }
      callback(makeTlsError(-9, 'ERR_SOCKET_CLOSED', 'socket is closed'));
      return;
    }
    this.#doTlsWrite(bytes, callback);
  }

  _final(callback: (err?: Error | null) => void): void {
    if (this.#tlsId === 0) {
      if (this.connecting) {
        this.#tlsPendingEnd = callback;
        return;
      }
      callback(null);
      return;
    }
    this.#doTlsShutdown(callback);
  }

  _destroy(err: Error | null, callback: (err?: Error | null) => void): void {
    this.#closeTlsHandle();
    const writes = this.#tlsPendingWrites;
    this.#tlsPendingWrites = [];
    const writeErr = err ?? makeTlsError(-9, 'ERR_SOCKET_CLOSED', 'socket destroyed');
    for (let i = 0; i < writes.length; i++) {
      writes[i].callback(writeErr);
    }
    if (this.#tlsPendingEnd) {
      const endCb = this.#tlsPendingEnd;
      this.#tlsPendingEnd = null;
      endCb(null);
    }
    callback(err);
  }

  getCipher(): { name: string; standardName: string; version: string } {
    const name = this.#cipherName || 'TLS_AES_256_GCM_SHA384';
    const version = this.#protocol || 'TLSv1.3';
    return { name, standardName: name, version };
  }

  getProtocol(): string | null {
    return this.#protocol;
  }

  getPeerCertificate(_detailed?: boolean): Record<string, unknown> {
    if (!this.#peerCert) return {};
    return ObjectAssign({}, this.#peerCert);
  }

  getCertificate(): Record<string, unknown> {
    return {};
  }

  getSession(): Buffer | undefined {
    return undefined;
  }

  getTLSTicket(): Buffer | undefined {
    return undefined;
  }

  getEphemeralKeyInfo(): Record<string, unknown> {
    return {};
  }

  renegotiate(_options: unknown, callback?: (err: Error | null) => void): boolean {
    if (typeof callback === 'function') {
      process.nextTick(callback, new codes.ERR_TLS_RENEGOTIATION_DISABLED());
    }
    return false;
  }

  setMaxSendFragment(_size: number): boolean {
    return true;
  }

  disableRenegotiation(): void {}

  enableTrace(): void {}
}

class Server extends NetServerClass {
  #tlsOptions: TLSSocketOptions;
  #contexts: Array<[string, SecureContextOptions]> = [];
  #ticketKeys: Buffer = Buffer.alloc(48);

  constructor(
    options?: TLSSocketOptions | ((socket: TLSSocket) => void),
    listener?: (socket: TLSSocket) => void,
  ) {
    let opts: TLSSocketOptions = {};
    let cb = listener;
    if (typeof options === 'function') {
      cb = options;
    } else if (options !== undefined) {
      validateObject(options, 'options');
      opts = ObjectAssign({}, options);
    }
    super({ allowHalfOpen: opts.allowHalfOpen, pauseOnConnect: false });
    this.#tlsOptions = opts;

    if (typeof cb === 'function') {
      this.on('secureConnection', cb);
    }

    this.on('connection', (rawSocket: NetSocketClass) => {
      new TLSSocket(rawSocket, ObjectAssign({}, this.#tlsOptions, {
        isServer: true,
        server: this,
      }));
    });
  }

  setSecureContext(options: SecureContextOptions): void {
    this.#tlsOptions = ObjectAssign({}, this.#tlsOptions, options);
  }

  addContext(hostname: string, context: SecureContextOptions): void {
    this.#contexts.push([hostname, context]);
  }

  getTicketKeys(): Buffer {
    return Buffer.from(this.#ticketKeys);
  }

  setTicketKeys(keys: Buffer | Uint8Array): void {
    if (!Buffer.isBuffer(keys) && !ArrayBuffer.isView(keys)) {
      throw new codes.ERR_INVALID_ARG_TYPE('keys', ['Buffer', 'TypedArray', 'DataView'], keys);
    }
    const buf = Buffer.isBuffer(keys)
      ? keys
      : Buffer.from(keys.buffer, keys.byteOffset, keys.byteLength);
    if (buf.length !== 48) {
      throw new codes.ERR_INVALID_ARG_VALUE('keys', keys, 'must be 48 bytes');
    }
    this.#ticketKeys = Buffer.from(buf);
  }
}

export function createServer(
  options?: TLSSocketOptions | ((socket: TLSSocket) => void),
  listener?: (socket: TLSSocket) => void,
): Server {
  return new Server(options, listener);
}

export function connect(
  options: TLSSocketOptions | number,
  hostOrCallback?: string | TLSSocketOptions | (() => void),
  optionsOrCallback?: TLSSocketOptions | (() => void),
  callback?: () => void,
): TLSSocket {
  let opts: TLSSocketOptions;
  let cb: (() => void) | undefined;
  if (typeof options === 'number') {
    opts = { port: options };
    if (typeof hostOrCallback === 'string') {
      opts.host = hostOrCallback;
      if (typeof optionsOrCallback === 'function') {
        cb = optionsOrCallback;
      } else if (optionsOrCallback && typeof optionsOrCallback === 'object') {
        opts = ObjectAssign(opts, optionsOrCallback);
        cb = callback;
      }
    } else if (typeof hostOrCallback === 'function') {
      cb = hostOrCallback;
    } else if (hostOrCallback && typeof hostOrCallback === 'object') {
      opts = ObjectAssign(opts, hostOrCallback);
      if (typeof optionsOrCallback === 'function') cb = optionsOrCallback;
    }
  } else {
    opts = ObjectAssign({}, options ?? {});
    if (typeof hostOrCallback === 'function') {
      cb = hostOrCallback;
    } else if (typeof optionsOrCallback === 'function') {
      cb = optionsOrCallback;
    } else if (typeof callback === 'function') {
      cb = callback;
    }
  }

  if (opts.socket) {
    const sock = new TLSSocket(opts.socket, opts);
    if (typeof cb === 'function') {
      sock.once('secureConnect', cb);
    }
    return sock;
  }

  const sock = new TLSSocket(undefined, opts);
  if (typeof cb === 'function') {
    sock.once('secureConnect', cb);
  }
  sock.connect(opts);
  return sock;
}

export function convertALPNProtocols(
  protocols: unknown,
  out: Record<string, unknown>,
): void {
  if (ArrayIsArray(protocols)) {
    const chunks: Buffer[] = [];
    let total = 0;
    for (let i = 0; i < protocols.length; i++) {
      const p = protocols[i];
      let buf: Buffer;
      if (typeof p === 'string') {
        buf = Buffer.from(p, 'utf8');
      } else if (Buffer.isBuffer(p)) {
        buf = p;
      } else if (ArrayBuffer.isView(p)) {
        buf = Buffer.from(p.buffer, p.byteOffset, p.byteLength);
      } else {
        throw new codes.ERR_INVALID_ARG_TYPE('protocols', ['string', 'Buffer', 'TypedArray'], p);
      }
      if (buf.length === 0 || buf.length > 255) {
        throw new codes.ERR_OUT_OF_RANGE('protocol length', '>= 1 and <= 255', buf.length);
      }
      const entry = Buffer.allocUnsafe(1 + buf.length);
      entry[0] = buf.length;
      buf.copy(entry, 1);
      chunks.push(entry);
      total += entry.length;
    }
    out.ALPNProtocols = Buffer.concat(chunks, total);
  } else if (Buffer.isBuffer(protocols)) {
    out.ALPNProtocols = Buffer.from(protocols);
  } else if (ArrayBuffer.isView(protocols)) {
    out.ALPNProtocols = Buffer.from(
      protocols.buffer,
      protocols.byteOffset,
      protocols.byteLength,
    );
  } else {
    throw new codes.ERR_INVALID_ARG_TYPE(
      'protocols',
      ['Array', 'Buffer', 'TypedArray', 'DataView'],
      protocols,
    );
  }
}

export function getCiphers(): string[] {
  return [
    'tls_aes_256_gcm_sha384',
    'tls_chacha20_poly1305_sha256',
    'tls_aes_128_gcm_sha256',
    'ecdhe-rsa-aes256-gcm-sha384',
    'ecdhe-rsa-aes128-gcm-sha256',
    'ecdhe-ecdsa-aes256-gcm-sha384',
    'ecdhe-ecdsa-aes128-gcm-sha256',
  ];
}

function matchHostname(hostname: string, pattern: string): boolean {
  const host = StringPrototypeToLowerCase(hostname);
  const pat = StringPrototypeToLowerCase(pattern);
  if (host === pat) return true;
  if (pat.startsWith('*.')) {
    const rest = StringPrototypeSlice(pat, 1);
    const dot = host.indexOf('.');
    if (dot > 0 && StringPrototypeSlice(host, dot) === rest) {
      return true;
    }
  }
  return false;
}

export function checkServerIdentity(
  hostname: string,
  cert: Record<string, unknown>,
): Error | undefined {
  if (!cert || typeof cert !== 'object') {
    const err = new Error('Certificate is empty') as Error & { code?: string };
    err.code = 'ERR_TLS_CERT_ALTNAME_INVALID';
    return err;
  }
  const san = typeof cert.subjectaltname === 'string' ? cert.subjectaltname : '';
  const isIp = net.isIP(hostname) !== 0;
  if (san) {
    const entries = StringPrototypeSplit(san, ',');
    for (let i = 0; i < entries.length; i++) {
      const entry = entries[i].trim();
      if (!isIp && entry.startsWith('DNS:')) {
        if (matchHostname(hostname, StringPrototypeSlice(entry, 4).trim())) return undefined;
      } else if (isIp && entry.startsWith('IP Address:')) {
        if (StringPrototypeSlice(entry, 11).trim() === hostname) return undefined;
      }
    }
  } else if (cert.subject && typeof cert.subject === 'object') {
    const cn = (cert.subject as Record<string, unknown>).CN;
    if (typeof cn === 'string' && matchHostname(hostname, cn)) return undefined;
  }
  const err = new Error(
    `Hostname/IP does not match certificate's altnames: Host: ${hostname}`,
  ) as Error & { code?: string; host?: string; cert?: Record<string, unknown> };
  err.code = 'ERR_TLS_CERT_ALTNAME_INVALID';
  err.host = hostname;
  err.cert = cert;
  return err;
}

function CallableServer(
  this: unknown,
  options?: TLSSocketOptions | ((socket: TLSSocket) => void),
  listener?: (socket: TLSSocket) => void,
): Server {
  if (new.target) {
    return ReflectConstruct(Server, [options, listener], new.target) as Server;
  }
  return new Server(options, listener);
}
CallableServer.prototype = Server.prototype;

function CallableTLSSocket(
  this: unknown,
  socket?: NetSocketClass,
  options?: TLSSocketOptions,
): TLSSocket {
  if (new.target) {
    return ReflectConstruct(TLSSocket, [socket, options], new.target) as TLSSocket;
  }
  return new TLSSocket(socket, options);
}
CallableTLSSocket.prototype = TLSSocket.prototype;

const tlsExports = {
  CLIENT_RENEG_LIMIT,
  CLIENT_RENEG_WINDOW,
  DEFAULT_CIPHERS,
  DEFAULT_ECDH_CURVE,
  DEFAULT_MIN_VERSION,
  DEFAULT_MAX_VERSION,
  rootCertificates,
  SecureContext,
  TLSSocket: CallableTLSSocket,
  Server: CallableServer,
  createSecureContext,
  createServer,
  connect,
  convertALPNProtocols,
  getCiphers,
  checkServerIdentity,
};

export {
  CallableServer as Server,
  CallableTLSSocket as TLSSocket,
  Server as TlsServerClass,
  TLSSocket as TLSSocketClass,
  tlsExports as 'module.exports',
};
export default tlsExports;
