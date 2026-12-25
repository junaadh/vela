// Ported from Node.js v26.12.1, src/crypto/crypto_tls.cc (MIT: see crates/vela-node/LICENSE).
// `internalBinding('tls_wrap')`: a stream handle that encrypts what goes through another. The
// host's session (src/tls_session.rs) has the TLS, and this moves the bytes.

import { Buffer } from 'node:buffer';
import {
  destroyNativeResource,
  enterNativeScope,
  leaveNativeScope,
  newNativeResource,
  symbols,
} from 'node:internal/async_hooks';
import { NativeSecureContext } from 'node:internal/tls/native-context';
import { UV_EBADF, UV_ECANCELED, UV_EOF, UV_EPROTO } from 'node:internal/uv';
import { randomBytes } from 'node:crypto';
import { X509Certificate } from 'node:internal/crypto/x509';
import type { SecureContextClass } from 'node:internal/tls/common';
import type { Socket as NetSocket } from 'node:net';
import type { Pipe, PipeConnectWrap } from 'vela:node/pipe_wrap';
import {
  StreamBase,
  streamBaseState,
  type ShutdownWrap,
  type SocketName,
  type StreamHandle,
  type WriteWrap,
} from 'vela:node/stream_wrap';
import type { TCP, TCPConnectWrap } from 'vela:node/tcp_wrap';
import type { Refusal } from 'vela:node/refusal';
import {
  approve,
  closeNotify,
  closeSession,
  exportKeyingMaterial,
  failure,
  feed,
  feedRead,
  hello,
  localCertificate,
  logKeys,
  negotiated,
  next,
  openClient,
  openServer,
  peerCertificates,
  proceed,
  setMaxSendFragment,
  sharedSigalgs,
  takeKeylog,
  takeOcsp,
  takeOutput,
  takeTicket,
  verifyPeer,
  write,
} from 'vela:node/tls';

const {
  ArrayPrototypePush,
  DateNow,
  Error,
  Int32Array,
  ReflectApply,
  SafeFinalizationRegistry,
  TypeError,
  Uint8Array,
} = primordials;

// What `next` tells of (`Event` in src/tls_session.rs).
const kNone = 0;
const kHello = 1;
const kHandshaken = 2;
const kData = 3;
const kEnd = 4;
const kFailed = 5;
const kTicket = 6;
const kKeylog = 7;
const kOcsp = 8;

// The flags of `proceed`.
const kRequestCert = 1;
const kNeedCert = 2;
const kKeepSessions = 4;

const { runJobs, setNativeImmediate } = internalBinding('vela_loop');

const kReadBytesOrError = 0;

const { owner_symbol } = symbols;

const nothing = new Uint8Array(0);

// Where `next` leaves the event and whether there is output.
const told = new Int32Array(2);

const sessions = new SafeFinalizationRegistry<number>(closeSession);

/** An error of OpenSSL's, as Node decorates it. */
interface SslError extends Error {
  code?: string;
  library?: string;
  reason?: string;
}

/** What a server is told of a client's hello. */
interface ClientHelloInfo {
  sessionId: Buffer;
  tlsTicket: boolean;
  servername: string;
  OCSPRequest: boolean;
}

interface CipherInfo {
  name: string;
  standardName: string;
  version: string;
}

interface EphemeralKeyInfo {
  type?: string;
  name?: string;
  size?: number;
}

/** A stream under another: a socket's handle, or one of JavaScript's. */
type ParentHandle = StreamHandle & {
  consume(parser: ((bytes: Uint8Array | undefined) => void) | undefined): void;
};

function sslError(code: string, reason: string, message: string): SslError {
  const error: SslError = new Error(message);
  error.library = 'SSL routines';
  error.reason = reason;
  error.code = code;
  return error;
}

function buffer(bytes: Uint8Array): Buffer {
  return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

/** The certificates as one, each with the one that signed it. */
function certificateChain(chain: string[]): X509Certificate | undefined {
  let issuer: X509Certificate | undefined;
  for (let i = chain.length - 1; i >= 0; i--) {
    issuer = new X509Certificate(Buffer.from(chain[i], 'base64'), issuer);
  }
  return issuer;
}

class TLSWrap extends StreamBase {
  // What Node's JavaScript sets on it.
  declare _parentWrap: NetSocket | null;
  declare _secureContext: SecureContextClass;
  declare sni_context?: unknown;
  declare onhandshakestart?: (now: number) => void;
  declare onhandshakedone?: () => void;
  declare onclienthello?: (hello: ClientHelloInfo) => void;
  declare oncertcb?: (info: ClientHelloInfo) => void;
  declare onnewsession?: (id: Buffer, session: Buffer) => void;
  declare onkeylog?: (line: Buffer) => void;
  declare onocspresponse?: (response: Buffer | null) => void;
  declare onerror?: (error: Error) => void;
  /** Gives where the chosen protocol is in the client's list, or nothing to refuse them all. */
  declare ALPNCallback?: (protocols: Buffer) => number | undefined;

  readonly _parent: ParentHandle;
  #context: NativeSecureContext;
  /** What `setKeyCert` gave: only its certificates count. */
  #keyCert: NativeSecureContext | undefined;
  #isServer: boolean;
  /** The host's session; 0 before a client's begins, and after the end. */
  #id = 0;
  #destroyed = false;
  /** Whether the event loop called, with no JavaScript below. */
  #fromLoop = false;
  #made = newNativeResource(this, 'TLSWRAP');
  /** The `onread` that the parent had. */
  #parentOnread: ParentHandle['onread'];

  #requestCert = false;
  #rejectUnauthorized = false;
  #servername = '';
  #alpn: Uint8Array = nothing;
  #session: Buffer | undefined;
  #loaded: Uint8Array = nothing;
  #ocsp: Uint8Array = nothing;
  #hello: ClientHelloInfo | undefined;
  #offered: Uint8Array = nothing;
  #tellsSessions = false;
  #tellsKeys = false;
  #wantsOCSP = false;
  #asksForCert = false;
  #usesALPNCallback = false;

  #established = false;
  #awaitingNewSession = false;
  #prevOwnerWrites: boolean;
  #eof = false;
  #shutdown = false;
  /** Within a callback that OpenSSL makes in the middle of its work: what it asks for waits. */
  #inLibrary = 0;
  #pendingShutdown: ShutdownWrap | null = null;
  #inWrite = false;
  /** How often the state has to be looked at, as Node's `cycle_depth_`. */
  #cycles = 0;
  /** Whether the session may have encrypted bytes. */
  #hasOutput = false;
  /** Encrypted bytes not sent yet. */
  #output: Uint8Array = nothing;
  #writing = false;
  /** How much of it is on its way. */
  #sending = 0;
  /** What the program wrote before it could be encrypted. */
  #pending: Uint8Array | null = null;
  #currentWrite: WriteWrap | null = null;
  /** Those that came while there was one. Node's streams wait for the first, a session of HTTP/2 does not. */
  #otherWrites: WriteWrap[] | null = null;
  #emptyWrite: WriteWrap | null = null;
  #writeScheduled = false;

  constructor(parent: StreamHandle, context: NativeSecureContext, isServer: boolean, prevOwnerWrites: boolean) {
    super();
    this._parent = parent as ParentHandle;
    this.#context = context;
    this.#isServer = isServer;
    this.#prevOwnerWrites = prevOwnerWrites;
    // `new TLSWrap()` makes one that is good for nothing.
    if (parent === undefined) return;
    this.#parentOnread = parent.onread;
    parent.onread = this.#onParentRead;
    this._parent.consume(this.#consume);
    if (isServer) this.#opened(openServer());
  }

  #opened(id: number): void {
    this.#id = id;
    this.#hasOutput = true;
    sessions.register(this, id, this);
    if (this.#tellsKeys) logKeys(id);
  }

  // What happens to the parent.

  #consume = (bytes: Uint8Array | undefined): void => {
    if (this.#eof || this.#destroyed) return;
    if (this.#id === 0) this.#begin();
    if (bytes !== undefined) {
      feed(this.#id, bytes);
      this.#cycle();
      return;
    }
    feedRead(this.#id);
    this.#fromLoop = true;
    try {
      this.#cycle();
    } finally {
      this.#fromLoop = false;
    }
  };

  #onParentRead = (_bytes: ArrayBuffer | undefined): void => {
    // Everything after `close_notify` is ignored.
    if (this.#eof || this.#destroyed) return;
    const status = streamBaseState[kReadBytesOrError];
    if (status >= 0) return;
    // The error comes after all data was read.
    this.#clearOut();
    if (this.#eof || this.#destroyed) return;
    if (status === UV_EOF) this.#eof = true;
    this.#call(() => this.emitEnd(status));
  };

  /** Bytes that were read before this was there. */
  receive(bytes: Uint8Array): void {
    this.#consume(bytes);
  }

  /**
   * Calls back into JavaScript, as Node's `MakeCallback`: with no JavaScript below, the ticks and
   * microtasks run after it.
   */
  #call(run: () => void): void {
    const fromLoop = this.#fromLoop;
    this.#fromLoop = false;
    enterNativeScope(this.#made, this);
    let failed = true;
    try {
      run();
      failed = false;
    } finally {
      leaveNativeScope(failed);
    }
    if (!fromLoop) return;
    runJobs();
    this.#fromLoop = true;
  }

  /** As `#call`, for what OpenSSL calls back in the middle of its work. */
  #callFromLibrary(run: () => void): void {
    this.#inLibrary++;
    try {
      this.#call(run);
    } finally {
      this.#inLibrary--;
    }
  }

  // The session.

  /** A client's session, and its hello. */
  #begin(): void {
    let opened: [number, string, string, string];
    try {
      opened = openClient(this.#context.hostContext(), this.#servername, this.#alpn, this.#session ?? nothing);
    } catch (error) {
      this.#eof = true;
      this.#call(() => this.onerror?.(error as Error));
      return;
    }
    const { 0: id, 1: code, 2: reason, 3: message } = opened;
    if (id === 0) {
      this.#eof = true;
      this.#call(() => this.onerror?.(sslError(code, reason, message)));
      return;
    }
    this.#opened(id);
  }

  start(): void {
    if (this.#id === 0 && !this.#destroyed) this.#begin();
    this.#cycle();
  }

  /** Does everything there is to do, also what comes up on the way. */
  #cycle(): void {
    if (++this.#cycles > 1) return;
    let done = false;
    try {
      for (; this.#cycles > 0; this.#cycles--) {
        this.#clearIn();
        this.#clearOut();
        this.#clearIn();
        this.#flushShutdown();
        this.#encOut();
      }
      done = true;
    } finally {
      if (!done) {
        // A callback threw: the program may go on, and so does the connection.
        this.#cycles = 0;
        setNativeImmediate(() => this.#cycle());
      }
    }
  }

  #clearIn(): void {
    const pending = this.#pending;
    if (pending === null || this.#id === 0) return;
    if (this.#encrypt(pending)) this.#pending = null;
  }

  /** False when the session takes nothing yet. */
  #encrypt(bytes: Uint8Array): boolean {
    this.#hasOutput = true;
    return write(this.#id, bytes);
  }

  /** Goes through what the session has to tell. */
  #clearOut(): void {
    while (!this.#eof && this.#id !== 0) {
      const id = this.#id;
      const bytes = next(id, told);
      this.#hasOutput = told[1] !== 0;
      switch (told[0]) {
        case kNone:
          return;
        case kHello:
          this.#onHello();
          break;
        case kHandshaken:
          this.#established = true;
          this.#callFromLibrary(() => this.onhandshakedone?.());
          break;
        case kData:
          this.#call(() => this.emitRead(bytes!));
          break;
        case kEnd:
          this.#eof = true;
          this.#call(() => this.emitEnd(UV_EOF));
          return;
        case kFailed: {
          // The stream itself goes on to its own end.
          const { 0: code, 1: reason, 2: message } = failure(id);
          // An alert is sent before the end.
          this.#encOut();
          this.#call(() => this.onerror?.(sslError(code, reason, message)));
          return;
        }
        case kTicket: {
          // A resumed session of TLS 1.2 stays the one it was.
          const isKept = this.#isServer || this.getProtocol() !== 'TLSv1.2' || !this.isSessionReused();
          const { 0: sessionId, 1: session } = takeTicket(id, isKept);
          if (!isKept) break;
          if (!this.#isServer) this.#session = buffer(session);
          if (!this.#tellsSessions) break;
          if (this.#isServer) this.#awaitingNewSession = true;
          this.#callFromLibrary(() => this.onnewsession?.(buffer(sessionId), buffer(session)));
          break;
        }
        case kKeylog: {
          const lines = takeKeylog(id);
          for (let i = 0; i < lines.length; i++) {
            const line = Buffer.from(lines[i], 'latin1');
            this.#callFromLibrary(() => this.onkeylog?.(line));
          }
          break;
        }
        case kOcsp: {
          const response = takeOcsp(id);
          if (!this.#wantsOCSP) break;
          this.#callFromLibrary(() => this.onocspresponse?.(response.length === 0 ? null : buffer(response)));
          break;
        }
      }
    }
  }

  // A server's answer to the hello.

  #onHello(): void {
    const { 0: servername, 1: alpn, 2: sessionId, 3: tlsTicket, 4: OCSPRequest } = hello(this.#id);
    this.#servername = servername;
    this.#offered = alpn;
    const info = this.#hello = { sessionId: buffer(sessionId), tlsTicket, servername, OCSPRequest };
    this.#callFromLibrary(() => this.onhandshakestart?.(DateNow()));
    if (this.#destroyed) return;
    if (this.#tellsSessions && this.onclienthello !== undefined) {
      this.#callFromLibrary(() => this.onclienthello?.(info));
    }
    else this.clientHelloDone();
  }

  clientHelloDone(): void {
    const info = this.#hello;
    if (info === undefined || this.#destroyed) return;
    const owner = this[owner_symbol] as { servername: string | null } | null;
    if (owner !== null && info.servername !== '') owner.servername = info.servername;
    if (this.#asksForCert) this.#callFromLibrary(() => this.oncertcb?.(info));
    else this.certCbDone();
  }

  /** The certificate is chosen: the last thing asked is the protocol. */
  certCbDone(): void {
    if (this.#hello === undefined || this.#destroyed) return;
    this.#hello = undefined;
    const given = this.sni_context;
    let identity = this.#context;
    if (typeof given === 'object' && given !== null) {
      if (!(given instanceof NativeSecureContext)) {
        this.#call(() => this.onerror?.(new TypeError('Invalid SNI context')));
        return;
      }
      identity = given;
    }
    let alpn = this.#alpn;
    if (this.#usesALPNCallback && this.#offered.length > 0) {
      const offered = this.#offered;
      let at: number | undefined;
      this.#callFromLibrary(() => {
        at = this.ALPNCallback?.(buffer(offered));
      });
      if (this.#destroyed) return;
      // With a protocol no client can offer, the answer is the alert that there is none.
      alpn = at === undefined ? Buffer.from('\x01\x00', 'latin1') : offered.subarray(at, at + 1 + offered[at]);
    }
    let contexts: [number, number, number];
    try {
      const chosen = identity.hostContext();
      contexts = [this.#context.hostContext(), chosen, this.#keyCert?.hostContext() ?? chosen];
    } catch (error) {
      this.#call(() => this.onerror?.(error as Error));
      return;
    }
    const flags = (this.#requestCert ? kRequestCert : 0) |
      (this.#requestCert && this.#rejectUnauthorized ? kNeedCert : 0) |
      (this.#tellsSessions ? kKeepSessions : 0);
    this.#hasOutput = true;
    proceed(this.#id, contexts, flags, alpn, this.#ocsp, this.#loaded);
    this.#cycle();
  }

  loadSession(session: unknown): void {
    if (Buffer.isBuffer(session)) this.#loaded = session;
  }

  setOCSPResponse(response: Uint8Array): void {
    this.#ocsp = response;
  }

  newSessionDone(): void {
    this.#awaitingNewSession = false;
    this.#cycle();
  }

  /**
   * Vela: the peer is who it should be, or the program does not mind. Nothing of the program is
   * sent or read before.
   */
  approve(): void {
    if (this.#id !== 0) approve(this.#id);
  }

  /** Goes on after `approve`. */
  resume(): void {
    this.#cycle();
  }

  // Bytes for the parent.

  #encOut(): void {
    if (this.#writing || this.#awaitingNewSession || this.#prevOwnerWrites) return;
    if (this.#established && this.#currentWrite !== null) this.#writeScheduled = true;
    if (this.#id === 0) return;
    const output = this.#takeOutput();
    if (output.length === 0) {
      if (this.#pending !== null) return;
      if (this.#inWrite) setNativeImmediate(() => this.#invokeQueued(0));
      else this.#invokeQueued(0);
      return;
    }
    this.#output = nothing;
    this.#sending = output.length;
    this.#writing = true;
    const written = this._parent.writeBuffer(null, output);
    if (typeof written === 'number') {
      if (written !== 0) {
        // It is over: what a callback writes now fails as well, and does not wait for it.
        this.#writing = false;
        this.#sending = 0;
        this.#invokeQueued(written);
        return;
      }
      setNativeImmediate(() => this.#afterWrite(0));
      return;
    }
    this.#follow(written, (status) => this.#afterWrite(status));
  }

  #takeOutput(): Uint8Array {
    if (this.#hasOutput && this.#output.length === 0 && this.#id !== 0) {
      this.#hasOutput = false;
      this.#output = takeOutput(this.#id);
    }
    return this.#output;
  }

  #follow(req: WriteWrap, done: (status: number) => void): void {
    if (req.writeStatus !== null) {
      const status = req.writeStatus;
      setNativeImmediate(() => done(status));
      return;
    }
    req.oncomplete = (status) => done(status);
  }

  #afterWrite(given: number): void {
    const status = this.#id === 0 ? UV_ECANCELED : given;
    this.#writing = false;
    this.#sending = 0;
    if (status !== 0) {
      // Handled by the shutdown.
      if (this.#shutdown) return;
      this.#invokeQueued(status);
      return;
    }
    this.#clearIn();
    this.#encOut();
  }

  #invokeQueued(status: number): void {
    if (!this.#writeScheduled) return;
    this.#writeScheduled = false;
    const req = this.#currentWrite;
    const others = this.#otherWrites;
    this.#currentWrite = null;
    this.#otherWrites = null;
    req?.finish(status);
    if (others === null) return;
    for (let i = 0; i < others.length; i++) others[i].finish(status);
  }

  #queue(req: WriteWrap): void {
    if (this.#currentWrite === null) this.#currentWrite = req;
    else ArrayPrototypePush(this.#otherWrites ??= [], req);
  }

  /** Keeps a copy of `bytes`, for the program may use its buffer again. */
  #keep(bytes: Uint8Array): void {
    this.#pending = this.#pending === null ? new Uint8Array(bytes) : Buffer.concat([this.#pending, bytes]);
  }

  protected override get takesOne(): boolean {
    return true;
  }

  doWrite(req: WriteWrap, buffers: Uint8Array[]): number {
    if (this.#destroyed) {
      req.error = 'Write after DestroySSL';
      return UV_EPROTO;
    }
    const bytes = buffers.length === 1 ? buffers[0] : Buffer.concat(buffers);
    if (this.#inLibrary > 0) {
      this.#queue(req);
      if (bytes.length > 0) this.#keep(bytes);
      setNativeImmediate(() => this.#cycle());
      return 0;
    }
    // A client that writes begins its handshake with that.
    if (this.#id === 0 && !this.#isServer && !this.#eof) {
      this.#begin();
      if (this.#destroyed) return UV_EPROTO;
    }
    if (bytes.length === 0) {
      this.#clearOut();
      if (this.#destroyed) return UV_EPROTO;
      if (this.writeQueueSize === 0) {
        this.#emptyWrite = req;
        const done = (status: number): void => {
          this.#emptyWrite = null;
          req.finish(status);
        };
        const written = this._parent.writeBuffer(null, bytes);
        if (typeof written === 'number') setNativeImmediate(() => done(0));
        else this.#follow(written, done);
        return 0;
      }
      this.#queue(req);
      this.#encOut();
      return 0;
    }
    if (this.#pending !== null || this.#id === 0 || !this.#encrypt(bytes)) {
      if (this.#established && failure(this.#id)[0] !== '') return UV_EPROTO;
      this.#keep(bytes);
    }
    this.#queue(req);
    this.#inWrite = true;
    this.#encOut();
    this.#inWrite = false;
    return 0;
  }

  doShutdown(req: ShutdownWrap): number {
    return this._parent.shutdown(req);
  }

  /** The request is the parent's: it begins there. */
  shutdown(req: ShutdownWrap): number {
    if (this.#inLibrary > 0) {
      this.#pendingShutdown = req;
      this.#shutdown = true;
      setNativeImmediate(() => this.#cycle());
      return 0;
    }
    if (this.#id !== 0) {
      this.#hasOutput = true;
      closeNotify(this.#id);
    }
    this.#shutdown = true;
    this.#encOut();
    return this.doShutdown(req);
  }

  /** Ends what a callback in the middle of the handshake asked to end. */
  #flushShutdown(): void {
    const req = this.#pendingShutdown;
    if (req === null || this.#id === 0 || !this.#established || this.#awaitingNewSession) return;
    this.#pendingShutdown = null;
    const status = this.shutdown(req);
    if (status !== 0) req.finish(status, this);
  }

  /** Encrypted bytes that are not gone yet. */
  override get writeQueueSize(): number {
    return this.#takeOutput().length + this.#sending;
  }

  writesIssuedByPrevListenerDone(): void {
    this.#prevOwnerWrites = false;
    this.#encOut();
  }

  readStart(): number {
    return this._parent.readStart();
  }

  readStop(): number {
    return this._parent.readStop();
  }

  close(callback?: () => void): void {
    const owner = this[owner_symbol] as { ssl: TLSWrap | null } | null;
    let ssl: TLSWrap | null = null;
    if (owner !== null) {
      ssl = owner.ssl;
      owner.ssl = null;
    }
    const done = (): void => {
      ssl?.destroySSL();
      callback?.();
    };
    const wrapped = this._parentWrap;
    if (wrapped) {
      if (wrapped._handle === null) {
        // The socket's handle was already closed.
        done();
        return;
      }
      if (wrapped._handle === this._parent) {
        wrapped.once('close', done);
        wrapped.destroy();
        return;
      }
    }
    this._parent.close(done);
  }

  destroySSL(): void {
    if (this.#destroyed) return;
    this.#destroyed = true;
    const id = this.#id;
    this.#id = 0;
    if (id !== 0) {
      sessions.unregister(this);
      closeSession(id);
    }
    this.#writeScheduled = true;
    this.#invokeQueued(UV_ECANCELED);
    const shutdown = this.#pendingShutdown;
    this.#pendingShutdown = null;
    shutdown?.finish(UV_ECANCELED, this);
    this._parent.consume(undefined);
    if (this._parent.onread === this.#onParentRead) this._parent.onread = this.#parentOnread;
    destroyNativeResource(this.#made);
  }

  // What Node's JavaScript sets.

  setVerifyMode(requestCert: boolean, rejectUnauthorized: boolean): void {
    this.#requestCert = requestCert;
    this.#rejectUnauthorized = rejectUnauthorized;
  }

  enableSessionCallbacks(): void {
    this.#tellsSessions = true;
  }

  enableKeylogCallback(): void {
    this.#tellsKeys = true;
    if (this.#id !== 0) logKeys(this.#id);
  }

  enableCertCb(): void {
    this.#asksForCert = true;
  }

  enableALPNCb(): void {
    this.#usesALPNCallback = true;
  }

  enableTrace(): void {}

  requestOCSP(): void {
    this.#wantsOCSP = true;
  }

  setServername(name: string): void {
    this.#servername = name;
  }

  getServername(): string | false {
    return this.#servername === '' ? false : this.#servername;
  }

  setALPNProtocols(protocols: Uint8Array): void {
    this.#alpn = protocols;
  }

  setSession(session: Buffer): void {
    this.#session = session;
  }

  /** Before the server has given one that can be resumed, there is one that cannot. */
  getSession(): Buffer | undefined {
    if (this.#established) this.#session ??= randomBytes(32);
    return this.#session;
  }

  /** Whose certificate a server gives, from now on. */
  setKeyCert(context: NativeSecureContext): void {
    this.#keyCert = context;
  }

  setMaxSendFragment(size: number): number {
    if (size < 512 || size > 16384) return 0;
    if (this.#id === 0) return 0;
    setMaxSendFragment(this.#id, size);
    return 1;
  }

  // What came out of the handshake.

  #negotiated(at: number): string {
    return this.#id === 0 ? '' : negotiated(this.#id)[at] ?? '';
  }

  getALPNNegotiatedProtocol(): string | false {
    return this.#negotiated(3) || false;
  }

  getProtocol(): string | null {
    return this.#negotiated(0) || null;
  }

  getCipher(): CipherInfo | undefined {
    const { 0: version, 1: name, 2: standardName } = this.#id === 0 ? [] : negotiated(this.#id);
    return name ? { name, standardName, version } : undefined;
  }

  /** Only a client knows. */
  getEphemeralKeyInfo(): EphemeralKeyInfo | null {
    if (this.#isServer) return null;
    switch (this.#negotiated(4)) {
      case 'X25519':
        return { type: 'ECDH', name: 'X25519', size: 253 };
      case 'secp256r1':
        return { type: 'ECDH', name: 'prime256v1', size: 256 };
      case 'secp384r1':
        return { type: 'ECDH', name: 'secp384r1', size: 384 };
      default:
        return {};
    }
  }

  isSessionReused(): boolean {
    return this.#negotiated(5) !== '';
  }

  getSharedSigalgs(): string[] {
    return this.#id === 0 ? [] : sharedSigalgs(this.#id);
  }

  // `rustls` does not give these.
  getFinished(): undefined {}
  getPeerFinished(): undefined {}
  getTLSTicket(): undefined {}

  verifyError(): SslError | null {
    const { 0: code, 1: message } = verifyPeer(this.#id);
    if (code === '') return null;
    const error: SslError = new Error(message);
    error.code = code;
    return error;
  }

  hasPeerCertificate(): boolean {
    return this.#id !== 0 && peerCertificates(this.#id, false).length > 0;
  }

  getPeerCertificate(detailed?: boolean): Record<string, unknown> | undefined {
    if (this.#id === 0) return undefined;
    const chain = peerCertificates(this.#id, detailed === true);
    if (chain.length === 0) return undefined;
    let certificate: Record<string, unknown> | undefined;
    for (let i = detailed ? chain.length - 1 : 0; i >= 0; i--) {
      const x509 = new X509Certificate(Buffer.from(chain[i], 'base64'));
      const issuer = certificate;
      certificate = x509.toLegacyObject();
      if (!detailed) break;
      // One that signed itself is its own issuer.
      if (issuer !== undefined) certificate.issuerCertificate = issuer;
      else if (x509.checkIssued(x509)) certificate.issuerCertificate = certificate;
    }
    return certificate;
  }

  getPeerX509Certificate(): X509Certificate | undefined {
    return this.#id === 0 ? undefined : certificateChain(peerCertificates(this.#id, false));
  }

  getCertificate(): Record<string, unknown> | undefined {
    return this.getX509Certificate()?.toLegacyObject();
  }

  getX509Certificate(): X509Certificate | undefined {
    const certificate = this.#id === 0 ? '' : localCertificate(this.#id);
    return certificate === '' ? undefined : new X509Certificate(Buffer.from(certificate, 'base64'));
  }

  exportKeyingMaterial(length: number, label: string, context?: Uint8Array): Buffer {
    return buffer(exportKeyingMaterial(this.#id, length, label, context));
  }

  /** `rustls` has no renegotiation, and TLS 1.3 has none for anyone. */
  renegotiate(): void {
    if (this.getProtocol() === 'TLSv1.3') {
      throw sslError('ERR_SSL_WRONG_SSL_VERSION', 'wrong ssl version', 'error:0A00010A:SSL routines::wrong ssl version');
    }
    throw sslError('ERR_SSL_NO_RENEGOTIATION', 'no renegotiation', 'error:0A000153:SSL routines::no renegotiation');
  }

  getAsyncId(): number {
    return this.#made.asyncId;
  }

  getProviderType(): string {
    return 'TLSWRAP';
  }

  asyncReset(resource?: object): void {
    destroyNativeResource(this.#made);
    this.#made = newNativeResource(resource ?? this, 'TLSWRAP');
  }

  // What the parent does (`proxiedMethods`).

  get fd(): number {
    return this._parent.fd;
  }

  ref(): void {
    this._parent.ref?.();
  }

  unref(): void {
    this._parent.unref?.();
  }

  hasRef(): boolean {
    return this._parent.hasRef?.() ?? false;
  }

  hasPendingRead(): boolean {
    return this._parent.hasPendingRead?.() ?? false;
  }

  connect(req: TCPConnectWrap | PipeConnectWrap, address: string, port: number): number | Refusal {
    const parent = this._parent as object as TCP | Pipe;
    return typeof parent.connect !== 'function' ? UV_EBADF : ReflectApply(parent.connect, parent, [req, address, port]);
  }

  connect6(req: TCPConnectWrap, address: string, port: number): number | Refusal {
    return this.connect(req, address, port);
  }

  bind(address: string, port: number, flags?: number): number {
    const parent = this._parent as object as TCP;
    return typeof parent.bind !== 'function' ? UV_EBADF : parent.bind(address, port, flags);
  }

  bind6(address: string, port: number, flags?: number): number {
    return this.bind(address, port, flags);
  }

  getsockname(out: SocketName): number {
    return this._parent.getsockname?.(out) ?? UV_EBADF;
  }

  getpeername(out: SocketName): number {
    return this._parent.getpeername?.(out) ?? UV_EBADF;
  }

  setNoDelay(enable: boolean): number {
    return this._parent.setNoDelay?.(enable) ?? 0;
  }

  setKeepAlive(enable: boolean, initialDelay?: number, interval?: number, count?: number): number {
    return this._parent.setKeepAlive?.(enable, initialDelay, interval, count) ?? 0;
  }

  setTypeOfService(value: number): number {
    return this._parent.setTypeOfService?.(value) ?? UV_EBADF;
  }

  getTypeOfService(): number {
    return this._parent.getTypeOfService?.() ?? UV_EBADF;
  }
}

function wrap(
  parent: StreamHandle, context: NativeSecureContext, isServer: boolean, prevOwnerWrites: boolean,
): TLSWrap {
  return new TLSWrap(parent, context, isServer, prevOwnerWrites);
}

const tlsWrap = { TLSWrap, wrap, HAVE_SSL_TRACE: false };

export { TLSWrap, wrap, tlsWrap as 'module.exports', type ClientHelloInfo };
export default tlsWrap;
