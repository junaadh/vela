// Ported from Node.js v26.12.1, lib/tls.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import net, { Server as NetServer, Socket as NetSocket, type SocketOptions } from 'node:net';
import { symbols } from 'node:internal/async_hooks';
import { codes } from 'node:internal/errors';
import { getAllowUnauthorized, getOptionValue } from 'node:internal/options';
import { validateArray, validateFunction, validateNumber, validateObject, validateString } from 'node:internal/validators';
import { isArrayBufferView } from 'node:internal/util/types';
import { X509Certificate, normalizeLegacyCert } from 'node:internal/crypto/x509';
import { kReinitializeHandle } from 'node:internal/net';
import { checkServerIdentity, convertALPNProtocols } from 'node:internal/tls/identity';
import { getCACertificates, rootCertificates, setDefaultCACertificates } from 'node:internal/tls/ca';
import { SecureContext, SecureContextClass, bindTls, createSecureContext } from 'node:internal/tls/common';
import type { ContextOptions } from 'node:internal/tls/secure-context';
import { Pipe, constants as PipeConstants, type PipeConnectWrap } from 'vela:node/pipe_wrap';
import {
  LibuvStreamWrap,
  StreamBase,
  type ShutdownWrap,
  type SocketName,
  type StreamHandle,
  type WriteWrap,
} from 'vela:node/stream_wrap';
import { TCP, constants as TCPConstants, type TCPConnectWrap } from 'vela:node/tcp_wrap';
import { UV_EBADF, UV_ECANCELED, UV_ENOTCONN, UV_EOF, UV_EPIPE } from 'node:internal/uv';
import { KeepAlive } from 'vela:node/keepalive';
import {
  abortAcceptor as hostTlsAbortAcceptor,
  abortHandshake as hostTlsAbortHandshake,
  acceptHello as hostTlsAcceptHello,
  close as hostTlsClose,
  finishServer as hostTlsFinishServer,
  read as hostTlsRead,
  shutdown as hostTlsShutdown,
  upgradeClient as hostTlsUpgradeClient,
  write as hostTlsWrite,
} from 'vela:node/tls';

const {
  ArrayIsArray,
  ArrayPrototypePush,
  Error,
  JSONParse,
  Number,
  ObjectAssign,
  ObjectFreeze,
  ObjectSetPrototypeOf,
  ReflectConstruct,
  SafeSet,
  RegExp,
  String,
  StringPrototypeSplit,
} = primordials;

export const CLIENT_RENEG_LIMIT = 3;
export const CLIENT_RENEG_WINDOW = 600;
export const DEFAULT_CIPHERS = getOptionValue('--tls-cipher-list') as string;
export const DEFAULT_ECDH_CURVE = 'auto';
export const DEFAULT_MIN_VERSION = getOptionValue('--tls-min-v1.0') ? 'TLSv1'
  : getOptionValue('--tls-min-v1.1') ? 'TLSv1.1'
    : getOptionValue('--tls-min-v1.3') && !getOptionValue('--tls-min-v1.2') ? 'TLSv1.3' : 'TLSv1.2';
export const DEFAULT_MAX_VERSION =
  getOptionValue('--tls-max-v1.2') && !getOptionValue('--tls-max-v1.3') ? 'TLSv1.2' : 'TLSv1.3';

const {
  ERR_INVALID_ARG_VALUE,
} = codes;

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

type SecureContext = SecureContextClass;

type SNICallbackFn = (
  servername: string,
  cb: (err: Error | null, ctx?: SecureContext | null) => void,
) => void;

export interface TLSSocketOptions extends SocketOptions, SecureContextOptions {
  isServer?: boolean;
  server?: Server;
  secureContext?: SecureContext;
  SNICallback?: SNICallbackFn;
  checkServerIdentity?: (host: string, cert: Record<string, unknown>) => Error | undefined;
  timeout?: number;
  handshakeTimeout?: number;
  host?: string;
  port?: number;
  path?: string;
  socketPath?: string;
  socket?: NetSocket;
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

/** What the host's handshake takes. `context` is the socket's own, or the one SNI chose. */
function buildTlsCfg(opts: TLSSocketOptions, context: SecureContext): string[] {
  const { certPem, keyPem } = context.context.credentials();
  const [minVersion, maxVersion] = context.context.versions();
  const servername = typeof opts.servername === 'string' ? opts.servername : '';
  const alpn = alpnToString(opts.ALPNProtocols);
  let rejectUnauthorized: boolean;
  if (opts.rejectUnauthorized !== undefined) {
    rejectUnauthorized = Boolean(opts.rejectUnauthorized);
  } else if (opts.isServer) {
    rejectUnauthorized = opts.requestCert ? true : false;
  } else {
    rejectUnauthorized = !getAllowUnauthorized();
  }
  return [
    servername,
    context.context.caPem(),
    certPem,
    keyPem,
    alpn,
    rejectUnauthorized ? '1' : '0',
    opts.requestCert ? '1' : '0',
    minVersion,
    maxVersion,
    String(opts.path ?? opts.socketPath ?? ''),
    context.context.cipherNames(),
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

/**
 * Extract SNI hostname from a raw TLS ClientHello record (used when a TLSSocket wraps
 * an in-memory Duplex stream rather than a native TCP socket).
 */
function parseClientHelloSNI(buf: Buffer): string | null | undefined {
  // Need at least 5-byte TLS record header
  if (buf.length < 5) return undefined;
  if (buf[0] !== 0x16) return null; // Not a Handshake record
  const recLen = (buf[3] << 8) | buf[4];
  if (buf.length < 5 + recLen) return undefined; // Incomplete record
  let pos = 5;
  const end = 5 + recLen;
  if (pos + 4 > end || buf[pos] !== 0x01) return null; // Not ClientHello
  const hsLen = (buf[pos + 1] << 16) | (buf[pos + 2] << 8) | buf[pos + 3];
  pos += 4;
  const hsEnd = Math.min(end, pos + hsLen);
  // Skip legacy_version (2) + random (32)
  pos += 34;
  if (pos >= hsEnd) return null;
  // Skip session_id
  const sidLen = buf[pos++];
  pos += sidLen;
  if (pos + 2 > hsEnd) return null;
  // Skip cipher_suites
  const csLen = (buf[pos] << 8) | buf[pos + 1];
  pos += 2 + csLen;
  if (pos >= hsEnd) return null;
  // Skip compression_methods
  const cmLen = buf[pos++];
  pos += cmLen;
  if (pos + 2 > hsEnd) return null;
  // Extensions
  const extTotal = (buf[pos] << 8) | buf[pos + 1];
  pos += 2;
  const extEnd = Math.min(hsEnd, pos + extTotal);
  while (pos + 4 <= extEnd) {
    const extType = (buf[pos] << 8) | buf[pos + 1];
    const extLen = (buf[pos + 2] << 8) | buf[pos + 3];
    pos += 4;
    if (pos + extLen > extEnd) break;
    if (extType === 0x0000 && extLen >= 5) {
      // server_name extension
      let spos = pos + 2; // skip server_name_list length
      const send = pos + extLen;
      while (spos + 3 <= send) {
        const nameType = buf[spos++];
        const nameLen = (buf[spos] << 8) | buf[spos + 1];
        spos += 2;
        if (spos + nameLen > send) break;
        if (nameType === 0x00) {
          return buf.subarray(spos, spos + nameLen).toString('utf8');
        }
        spos += nameLen;
      }
    }
    pos += extLen;
  }
  return null;
}

interface TlsMeta {
  authorized: boolean;
  authorizationError: string | null;
  protocol: string;
  cipherName: string;
  standardCipherName?: string;
  alpnProtocol: string;
  servername?: string;
  peerCertificate: Record<string, unknown> | null;
  peerCertificatesBase64?: string[];
  localCertificate?: Record<string, unknown> | null;
  localCertificateBase64?: string | null;
}

const { owner_symbol } = symbols;

/**
 * The handle of a `TLSSocket`: Node's `TLSWrap`, over the handle of the connection. Until the
 * handshake is over what is written waits; then the host has the connection, by the id it
 * gave, and encrypts what goes through it.
 */
class TLSWrap extends StreamBase {
  /** The connection: `net.Socket` binds and connects it through this handle. */
  #parent: TCP | Pipe | null;
  /** The socket that was wrapped, which owns `#parent`. */
  #parentWrap: NetSocket | null;
  #id = 0;
  #given = 0;
  #handshaking = false;
  #closed = false;
  #pulling = false;
  #ended = false;
  #writes: { req: WriteWrap; bytes: Uint8Array }[] = [];
  #shutdown: ShutdownWrap | null = null;
  #sockname: SocketName | null = null;
  #peername: SocketName | null = null;
  keep = new KeepAlive();

  constructor(parent: TCP | Pipe | null, parentWrap: NetSocket | null) {
    super();
    this.#parent = parent;
    this.#parentWrap = parentWrap;
  }

  /** Takes the connection from under the handle that made it, for the host: its id, or 0. */
  take(): number {
    const parent = this.#parent;
    if (parent === null) return 0;
    if (parent instanceof TCP) {
      parent.getsockname(this.#sockname = {});
      parent.getpeername(this.#peername = {});
    }
    parent.readStop();
    this.#given = LibuvStreamWrap.giveAway(parent);
    this.#handshaking = true;
    return this.#given;
  }

  /** The handshake is over, and the host has the connection as `id`. */
  established(id: number): void {
    this.#handshaking = false;
    if (this.#closed) {
      hostTlsClose(id);
      return;
    }
    this.#id = id;
    const writes = this.#writes;
    this.#writes = [];
    for (let i = 0; i < writes.length; i++) this.#send(writes[i].req, writes[i].bytes);
    if (this.#shutdown !== null) this.#finish(this.#shutdown);
    if (this.reading) this.#pull();
  }

  /** There will be no connection. */
  failed(): void {
    this.#handshaking = false;
  }

  readStart(): number {
    this.reading = true;
    this.#pull();
    return 0;
  }

  readStop(): number {
    this.reading = false;
    return 0;
  }

  /** Reads until it is told to stop. */
  #pull(): void {
    const id = this.#id;
    if (this.#pulling || this.#ended || id === 0) return;
    this.#pulling = true;
    this.keep.track(hostTlsRead(id)).then(
      ([errno, message, bytes]) => {
        this.#pulling = false;
        if (this.#closed) return;
        if (errno !== 0 || message !== '') {
          this.#ended = true;
          this.emitEnd(errno !== 0 ? errno : UV_EPIPE);
        } else if (bytes.length === 0) {
          this.#ended = true;
          this.emitEnd(UV_EOF);
        } else {
          this.emitRead(bytes);
          if (this.reading) this.#pull();
        }
      },
      () => {
        this.#pulling = false;
        this.#ended = true;
        if (!this.#closed) this.emitEnd(UV_EPIPE);
      },
    );
  }

  doWrite(req: WriteWrap, buffers: Uint8Array[]): number {
    if (this.#closed) return UV_EBADF;
    const bytes = buffers.length === 1 ? buffers[0] : Buffer.concat(buffers);
    if (this.#id === 0) ArrayPrototypePush(this.#writes, { req, bytes });
    else this.#send(req, bytes);
    return 0;
  }

  #send(req: WriteWrap, bytes: Uint8Array): void {
    this.keep.track(hostTlsWrite(this.#id, bytes)).then(
      ([errno, message]) => {
        if (message !== '') req.error = message;
        req.finish(this.#closed ? UV_ECANCELED : errno !== 0 ? errno : message !== '' ? UV_EPIPE : 0);
      },
      () => req.finish(UV_EPIPE),
    );
  }

  doShutdown(req: ShutdownWrap): number {
    if (this.#closed) return UV_ENOTCONN;
    if (this.#id === 0) this.#shutdown = req;
    else this.#finish(req);
    return 0;
  }

  #finish(req: ShutdownWrap): void {
    this.#shutdown = null;
    this.keep.track(hostTlsShutdown(this.#id)).then(() => req.finish(0, this), () => req.finish(0, this));
  }

  close(callback?: () => void): void {
    if (this.#closed) return;
    this.#closed = true;
    this.reading = false;
    this.keep.unref();
    if (this.#id !== 0) hostTlsClose(this.#id);
    else if (this.#handshaking) hostTlsAbortHandshake(this.#given);
    this.#id = 0;
    const done = (): void => {
      const writes = this.#writes;
      this.#writes = [];
      for (let i = 0; i < writes.length; i++) writes[i].req.finish(UV_ECANCELED);
      const shutdown = this.#shutdown;
      this.#shutdown = null;
      shutdown?.finish(UV_ECANCELED, this);
      callback?.();
    };
    const parentWrap = this.#parentWrap;
    if (parentWrap !== null) {
      if (parentWrap._handle === null || parentWrap._handle !== this.#parent) {
        // The wrapped socket is closed already, or is a stream without a handle.
        process.nextTick(done);
        if (!parentWrap.destroyed) parentWrap.destroy();
        return;
      }
      parentWrap.once('close', done);
      parentWrap.destroy();
      return;
    }
    if (this.#parent === null) process.nextTick(done);
    else this.#parent.close(done);
  }

  ref(): void {
    this.keep.ref();
    this.#parent?.ref();
  }

  unref(): void {
    this.keep.unref();
    this.#parent?.unref();
  }

  getAsyncId(): number {
    return this.#parent === null ? -1 : this.#parent.getAsyncId();
  }

  // What Node passes on to the parent (`proxiedMethods`).

  connect(req: TCPConnectWrap | PipeConnectWrap, address: string, port: number): number {
    const parent = this.#parent;
    if (parent === null) return UV_EBADF;
    parent[owner_symbol] = this[owner_symbol];
    return parent instanceof TCP ? parent.connect(req, address, port) : parent.connect(req, address);
  }

  connect6(req: TCPConnectWrap, address: string, port: number): number {
    return this.connect(req, address, port);
  }

  bind(address: string, port: number, flags?: number): number {
    return this.#parent instanceof TCP ? this.#parent.bind(address, port, flags) : UV_EBADF;
  }

  bind6(address: string, port: number, flags?: number): number {
    return this.bind(address, port, flags);
  }

  getsockname(out: SocketName): number {
    if (this.#sockname !== null) {
      ObjectAssign(out, this.#sockname);
      return 0;
    }
    return this.#parent instanceof TCP ? this.#parent.getsockname(out) : UV_EBADF;
  }

  getpeername(out: SocketName): number {
    if (this.#peername !== null) {
      ObjectAssign(out, this.#peername);
      return 0;
    }
    return this.#parent instanceof TCP ? this.#parent.getpeername(out) : UV_EBADF;
  }

  setNoDelay(enable: boolean): number {
    return this.#parent instanceof TCP ? this.#parent.setNoDelay(enable) : 0;
  }

  setKeepAlive(enable: boolean, initialDelay?: number, interval?: number, count?: number): number {
    return this.#parent instanceof TCP ? this.#parent.setKeepAlive(enable, initialDelay, interval, count) : 0;
  }
}

function defaultSNICallback(
  this: TLSSocket,
  servername: string,
  callback: (err: Error | null, ctx?: SecureContext | null) => void,
): void {
  const srv = this.server as Server | undefined;
  const contexts = srv?._contexts ?? [];
  for (let i = contexts.length - 1; i >= 0; --i) {
    const elem = contexts[i];
    if (elem[0].test(servername)) {
      callback(null, elem[1]);
      return;
    }
  }
  callback(null, undefined);
}

class TLSSocket extends NetSocket {
  encrypted = true;
  authorized = false;
  authorizationError: string | null = null;
  alpnProtocol: string | false = false;
  servername: string | false = false;
  _secureEstablished = false;
  secureConnecting = true;

  #wrap: TLSWrap;
  #isServer = false;
  /** The stream this one is over, when it did not connect itself. */
  #wrapped: NetSocket | null = null;
  #tlsServer: Server | null = null;
  #tlsOptions: TLSSocketOptions;
  #sniCallback: SNICallbackFn | null = null;
  #context: SecureContext | null = null;
  #protocol: string | null = null;
  #cipherName = '';
  #standardCipherName = '';
  #peerCert: Record<string, unknown> | null = null;
  #peerCertChainB64: string[] = [];
  #localCert: Record<string, unknown> | null = null;
  #localCertB64: string | null = null;

  constructor(socket?: NetSocket, options?: TLSSocketOptions) {
    const opts = options ?? {};
    if (opts.SNICallback !== undefined) {
      validateFunction(opts.SNICallback, 'options.SNICallback');
    }
    // As Node's `_wrapHandle`: the handle of the socket that is wrapped, or a new one to connect.
    const parent = socket === undefined ?
      (opts.path ? new Pipe(PipeConstants.SOCKET) : new TCP(TCPConstants.SOCKET)) :
      socket._handle instanceof TCP || socket._handle instanceof Pipe ? socket._handle : null;
    const wrap = new TLSWrap(parent, socket ?? null);
    super({ ...opts, handle: wrap, manualStart: true });
    this.#wrap = wrap;
    this.#wrapped = socket ?? null;
    this.#tlsOptions = ObjectAssign({}, opts);
    this.#isServer = Boolean(opts.isServer);
    this.#tlsServer = opts.server ?? null;
    if (this.#tlsServer) {
      this.server = this.#tlsServer;
    }
    if (typeof opts.servername === 'string' && opts.servername.length > 0) {
      this.servername = opts.servername;
    }
    if (opts.handshakeTimeout !== undefined && opts.handshakeTimeout > 0) {
      this.setTimeout(opts.handshakeTimeout, this._handleTimeout);
    }

    // As Node's `_wrapHandle`: what makes no sense is thrown here.
    if (this.#isServer || socket !== undefined) {
      this.#context = opts.secureContext ?? createSecureContext(opts);
    }

    if (this.#isServer) {
      if (opts.SNICallback) {
        this.#sniCallback = opts.SNICallback;
      } else if (this.#tlsServer && this.#tlsServer._contexts.length > 0) {
        this.#sniCallback = defaultSNICallback;
      }
    }

    if (socket !== undefined) {
      // Destroying the socket this wraps (HTTP upgrade, `server.on('connection')`)
      // has to take the TLS socket with it.
      socket.once('close', () => {
        this.destroy();
      });
      if (socket.connecting) {
        this.connecting = true;
        socket.once('connect', () => {
          this.connecting = false;
          this.emit('connect');
          this._start();
        });
        socket.once('error', (err: Error) => this.#onHandshakeError(err));
      } else {
        this._start();
      }
    }
    // Read on next tick so the caller has a chance to setup listeners
    process.nextTick(() => {
      if (!this.connecting && !this.destroyed) this.read(0);
    });
  }

  #secureContext(): SecureContext {
    this.#context ??= this.#tlsOptions.secureContext ?? createSecureContext(this.#tlsOptions);
    return this.#context;
  }

  /** Begins the handshake, on the connection that is there. */
  _start(): void {
    if (this.destroyed) return;
    const wrap = this.#wrap;
    const id = wrap.take();
    if (id === 0) {
      // Non-native Duplex stream (e.g. stream.duplexPair() with SNICallback)
      if (this.#isServer && this.#sniCallback && this.#wrapped !== null) {
        this.#sniffDuplexClientHello(this.#wrapped);
        return;
      }
      this.#onHandshakeError(makeTlsError(0, 'ERR_SOCKET_CLOSED', 'underlying socket is not connected'));
      return;
    }
    if (this.#isServer) {
      this.#startServerUpgrade(id);
      return;
    }
    wrap.keep.track(hostTlsUpgradeClient(id, buildTlsCfg(this.#tlsOptions, this.#secureContext()))).then(
      ([errno, errCode, errMsg, tlsId, metaJson]) => {
        this.#onHandshakeResult(errno, errCode, errMsg, tlsId, metaJson);
      },
      (err: unknown) => {
        this.#onHandshakeError(err instanceof Error ? err : new Error(String(err)));
      },
    );
  }

  [kReinitializeHandle](handle: StreamHandle): void {
    const wrap = new TLSWrap(handle as TCP, null);
    this.#wrap = wrap;
    super[kReinitializeHandle](wrap);
  }

  #sniffDuplexClientHello(duplex: NetSocket): void {
    const chunks: Buffer[] = [];
    let handled = false;
    const onData = (chunk: Buffer | string): void => {
      if (handled) return;
      chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk));
      const all = Buffer.concat(chunks);
      const sni = parseClientHelloSNI(all);
      if (sni === undefined) return; // Need more bytes
      handled = true;
      duplex.removeListener('data', onData);
      if (sni) {
        this.servername = sni;
        const cb = this.#sniCallback;
        if (cb) {
          try {
            cb.call(this, sni, (err) => {
              if (err) {
                this.#onHandshakeError(err);
              }
            });
          } catch (err) {
            this.#onHandshakeError(err instanceof Error ? err : new Error(String(err)));
          }
        }
      }
    };
    duplex.on('data', onData);
  }

  #startServerUpgrade(handleId: number): void {
    this.#wrap.keep.track(hostTlsAcceptHello(handleId)).then(
      ([errno, errCode, errMsg, acceptorId, servername]) => {
        if (errno !== 0 || errCode !== '' || acceptorId === 0) {
          this.#onHandshakeError(makeTlsError(errno, errCode, errMsg));
          return;
        }
        if (servername) {
          this.servername = servername;
        }
        const cb = this.#sniCallback;
        if (cb && servername) {
          let once = false;
          const finishWithContext = (err: Error | null, ctx?: SecureContext | null): void => {
            if (once) {
              this.#onHandshakeError(new codes.ERR_MULTIPLE_CALLBACK());
              return;
            }
            once = true;
            if (err) {
              hostTlsAbortAcceptor(acceptorId);
              this.#onHandshakeError(err);
              return;
            }
            let sniCtx: SecureContext | null = null;
            if (ctx != null) {
              if (!(ctx instanceof SecureContextClass)) {
                hostTlsAbortAcceptor(acceptorId);
                this.#onHandshakeError(new Error('Invalid SNI context'));
                return;
              }
              sniCtx = ctx;
            }
            let cfg: string[];
            try {
              cfg = buildTlsCfg(this.#tlsOptions, sniCtx ?? this.#secureContext());
            } catch (cfgErr) {
              hostTlsAbortAcceptor(acceptorId);
              this.#onHandshakeError(cfgErr instanceof Error ? cfgErr : new Error(String(cfgErr)));
              return;
            }
            this.#wrap.keep.track(hostTlsFinishServer(acceptorId, cfg)).then(
              ([e2, c2, m2, tlsId, metaJson]) => {
                this.#onHandshakeResult(e2, c2, m2, tlsId, metaJson);
              },
              (e: unknown) => {
                this.#onHandshakeError(e instanceof Error ? e : new Error(String(e)));
              },
            );
          };
          try {
            cb.call(this, servername, finishWithContext);
          } catch (err) {
            hostTlsAbortAcceptor(acceptorId);
            this.#onHandshakeError(err instanceof Error ? err : new Error(String(err)));
          }
          return;
        }

        let cfg: string[];
        try {
          cfg = buildTlsCfg(this.#tlsOptions, this.#secureContext());
        } catch (cfgErr) {
          hostTlsAbortAcceptor(acceptorId);
          this.#onHandshakeError(cfgErr instanceof Error ? cfgErr : new Error(String(cfgErr)));
          return;
        }
        this.#wrap.keep.track(hostTlsFinishServer(acceptorId, cfg)).then(
          ([e2, c2, m2, tlsId, metaJson]) => {
            this.#onHandshakeResult(e2, c2, m2, tlsId, metaJson);
          },
          (e: unknown) => {
            this.#onHandshakeError(e instanceof Error ? e : new Error(String(e)));
          },
        );
      },
      (err: unknown) => {
        this.#onHandshakeError(err instanceof Error ? err : new Error(String(err)));
      },
    );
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
    if (opts.servername === undefined && !net.isIP(host)) {
      opts.servername = host;
      this.servername = host;
    }

    const signal = opts.signal;
    if (this.destroyed || (signal !== undefined && signal.aborted)) {
      return this;
    }

    // Throws for credentials that make no sense before it connects.
    this.#context = opts.secureContext ?? createSecureContext(opts);
    this.once('connect', this._start);
    return super.connect({ ...opts, host: opts.path ? undefined : host, port: opts.path ? undefined : port });
  }

  _handleTimeout(): void {
    this.#fail(new codes.ERR_TLS_HANDSHAKE_TIMEOUT());
  }

  #onHandshakeError(err: Error): void {
    this.#wrap.failed();
    this.#fail(err);
  }

  /** Destroying the socket ends a handshake that still goes on. */
  #fail(err: Error): void {
    if (this.destroyed) return;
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
    if (this.destroyed) {
      this.#wrap.failed();
      if (tlsId !== 0) hostTlsClose(tlsId);
      return;
    }
    if (errno !== 0 || errCode !== '' || tlsId === 0) {
      this.#onHandshakeError(makeTlsError(errno, errCode, errMsg));
      return;
    }
    if (metaJson) {
      try {
        const meta = JSONParse(metaJson) as TlsMeta;
        this.authorized = Boolean(meta.authorized);
        this.authorizationError = meta.authorizationError ?? null;
        this.#protocol = meta.protocol || null;
        this.#cipherName = meta.cipherName || '';
        this.#standardCipherName = meta.standardCipherName || meta.cipherName || '';
        this.alpnProtocol = meta.alpnProtocol ? meta.alpnProtocol : false;
        if (meta.servername) {
          this.servername = meta.servername;
        }
        if (meta.peerCertificate) {
          this.#peerCert = normalizeLegacyCert(meta.peerCertificate);
        }
        if (ArrayIsArray(meta.peerCertificatesBase64)) {
          this.#peerCertChainB64 = meta.peerCertificatesBase64;
        }
        if (meta.localCertificate) {
          this.#localCert = normalizeLegacyCert(meta.localCertificate);
        }
        if (typeof meta.localCertificateBase64 === 'string') {
          this.#localCertB64 = meta.localCertificateBase64;
        }
      } catch {
        // Ignore metadata parse failure.
      }
    }

    if (!this.#isServer && this.authorized && this.#peerCert) {
      const checkHost =
        typeof this.#tlsOptions.servername === 'string'
          ? this.#tlsOptions.servername
          : typeof this.#tlsOptions.host === 'string' && this.#tlsOptions.host.length > 0
            ? this.#tlsOptions.host
            : '';
      if (checkHost) {
        const checker =
          typeof this.#tlsOptions.checkServerIdentity === 'function'
            ? this.#tlsOptions.checkServerIdentity
            : checkServerIdentity;
        let verifyErr: Error | undefined;
        try {
          const res = checker(checkHost, this.getPeerCertificate(true));
          if (res) verifyErr = res instanceof Error ? res : new Error(String(res));
        } catch (err) {
          verifyErr = err instanceof Error ? err : new Error(String(err));
        }
        if (verifyErr) {
          this.authorized = false;
          this.authorizationError =
            (verifyErr as Error & { code?: string }).code || verifyErr.message;
          if (this.#tlsOptions.rejectUnauthorized ?? !getAllowUnauthorized()) {
            hostTlsClose(tlsId);
            this.#onHandshakeError(verifyErr);
            return;
          }
        }
      }
    }

    this.#wrap.established(tlsId);
    this._secureEstablished = true;
    this.secureConnecting = false;
    const { handshakeTimeout } = this.#tlsOptions;
    if (handshakeTimeout !== undefined && handshakeTimeout > 0) this.setTimeout(0, this._handleTimeout);

    if (this.#isServer) {
      this.emit('secure');
      if (this.#tlsServer) {
        this.#tlsServer.emit('secureConnection', this);
      }
    } else {
      this.emit('secure');
      this.emit('secureConnect');
    }
  }

  getCipher(): { name: string; standardName: string; version: string } {
    const name = this.#cipherName || 'TLS_AES_256_GCM_SHA384';
    const standardName = this.#standardCipherName || name;
    const version = this.#protocol || 'TLSv1.3';
    return { name, standardName, version };
  }

  getProtocol(): string | null {
    return this.#protocol;
  }

  getPeerCertificate(detailed?: boolean): Record<string, unknown> {
    if (!this.#peerCert) return {};
    if (detailed && this.#peerCertChainB64.length > 0) {
      const x509 = this.getPeerX509Certificate();
      if (x509) {
        const legacy = x509.toLegacyObject();
        // Self-signed single cert points issuerCertificate to itself (Node convention)
        let leaf = legacy;
        while (leaf.issuerCertificate && typeof leaf.issuerCertificate === 'object') {
          leaf = leaf.issuerCertificate as Record<string, unknown>;
        }
        if (leaf.issuerCertificate === undefined) {
          leaf.issuerCertificate = leaf;
        }
        return legacy;
      }
    }
    return ObjectAssign({}, this.#peerCert);
  }

  getPeerX509Certificate(): X509Certificate | undefined {
    const chain = this.#peerCertChainB64;
    if (chain.length === 0) return undefined;
    let issuer: X509Certificate | undefined = undefined;
    for (let i = chain.length - 1; i >= 0; i--) {
      issuer = new X509Certificate(Buffer.from(chain[i], 'base64'), issuer);
    }
    return issuer;
  }

  getCertificate(): Record<string, unknown> {
    if (!this.#localCert) return {};
    return ObjectAssign({}, this.#localCert);
  }

  getX509Certificate(): X509Certificate | undefined {
    if (!this.#localCertB64) return undefined;
    return new X509Certificate(Buffer.from(this.#localCertB64, 'base64'));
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

class Server extends NetServer {
  #tlsOptions: TLSSocketOptions;
  declare _sharedCreds: SecureContext;
  _contexts: Array<[RegExp, SecureContext]> = [];
  declare ALPNProtocols?: Buffer;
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
    opts.handshakeTimeout ||= 120 * 1000;
    validateNumber(opts.handshakeTimeout, 'options.handshakeTimeout');
    if (opts.SNICallback !== undefined) {
      validateFunction(opts.SNICallback, 'options.SNICallback');
    }
    super({ allowHalfOpen: opts.allowHalfOpen, pauseOnConnect: false });
    this.#tlsOptions = opts;
    this.setSecureContext(opts);
    if (opts.ALPNProtocols) convertALPNProtocols(opts.ALPNProtocols, this);

    if (typeof cb === 'function') {
      this.on('secureConnection', cb);
    }

    this.on('connection', (rawSocket: NetSocket) => {
      const socket = new TLSSocket(
        rawSocket,
        ObjectAssign({}, this.#tlsOptions, {
          isServer: true,
          server: this,
          secureContext: this._sharedCreds,
        }),
      );
      // The server was told as `tlsClientError`: an error of a client is not one of the program.
      socket.on('error', () => {});
    });
  }

  setSecureContext(options: SecureContextOptions): void {
    validateObject(options, 'options');
    const given: ContextOptions = { ...options };
    const set = (name: string) => given[name] || undefined;
    this._sharedCreds = createSecureContext({
      pfx: set('pfx'),
      key: set('key'),
      passphrase: set('passphrase'),
      cert: set('cert'),
      clientCertEngine: set('clientCertEngine'),
      ca: set('ca'),
      ciphers: set('ciphers'),
      sigalgs: given.sigalgs,
      ecdhCurve: given.ecdhCurve,
      dhparam: set('dhparam'),
      minVersion: set('minVersion'),
      maxVersion: set('maxVersion'),
      secureProtocol: set('secureProtocol'),
      secureOptions: set('secureOptions'),
      honorCipherOrder: given.honorCipherOrder !== undefined ? !!given.honorCipherOrder : true,
      crl: set('crl'),
      sessionIdContext: set('sessionIdContext'),
      ticketKeys: set('ticketKeys'),
      sessionTimeout: set('sessionTimeout'),
      privateKeyIdentifier: given.privateKeyIdentifier,
      privateKeyEngine: given.privateKeyEngine,
      certificateCompression: given.certificateCompression,
    });
    if (given.ticketKeys) this.#ticketKeys = Buffer.from(given.ticketKeys as Uint8Array);
  }

  addContext(hostname: string, context: SecureContext | SecureContextOptions): void {
    if (!hostname) {
      throw new codes.ERR_TLS_REQUIRED_SERVER_NAME();
    }
    const escaped = String(hostname)
      .replace(/([.^$+?\-\\[\]{}])/g, '\\$1')
      .replaceAll('*', '[^.]*');
    const re = new RegExp(`^${escaped}$`, 'i');
    const sc = context instanceof SecureContextClass ? context : createSecureContext(context);
    this._contexts.push([re, sc]);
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

  const given = { checkServerIdentity, minDHSize: 1024, ...opts } as Record<string, unknown>;
  validateFunction(given.checkServerIdentity, 'options.checkServerIdentity');
  validateNumber(given.minDHSize, 'options.minDHSize', 1);
  opts.secureContext ||= createSecureContext(opts);
  if (opts.servername && net.isIP(opts.servername)) {
    throw new ERR_INVALID_ARG_VALUE(
      'options.servername', opts.servername, 'Setting the TLS ServerName to an IP address is not permitted.');
  }
  if (opts.ALPNProtocols) convertALPNProtocols(opts.ALPNProtocols, opts);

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
  socket?: NetSocket,
  options?: TLSSocketOptions,
): TLSSocket {
  if (new.target) {
    return ReflectConstruct(TLSSocket, [socket, options], new.target) as TLSSocket;
  }
  return new TLSSocket(socket, options);
}
CallableTLSSocket.prototype = TLSSocket.prototype;
// `tls.TLSSocket` is a subclass of `net.Socket`, including `Object.getPrototypeOf`.
ObjectSetPrototypeOf(CallableTLSSocket, NetSocket);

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
  getCACertificates,
  setDefaultCACertificates,
  checkServerIdentity,
};

export {
  checkServerIdentity,
  convertALPNProtocols,
  createSecureContext,
  getCACertificates,
  rootCertificates,
  setDefaultCACertificates,
  SecureContext,
  CallableServer as Server,
  CallableTLSSocket as TLSSocket,
  Server as TlsServerClass,
  TLSSocket as TLSSocketClass,
  tlsExports as 'module.exports',
};
bindTls(tlsExports);

export default tlsExports;
