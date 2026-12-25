// Ported from Node.js v26.12.1, lib/internal/tls/wrap.js and lib/tls.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import { Buffer } from 'node:buffer';
import { createHash } from 'node:crypto';
import EE from 'node:events';
import { appendFile } from 'node:fs';
import net, {
  type ConnectOptions as NetConnectOptions,
  type Server as NetServer,
  type ServerOptions as NetServerOptions,
  type Socket as NetSocket,
  type SocketOptions,
} from 'node:net';
import type { DuplexInstance } from 'node:stream';
import { setImmediate } from 'node:timers';
import assert from 'node:internal/assert';
import { symbols } from 'node:internal/async_hooks';
import { ConnResetException, codes } from 'node:internal/errors';
import JSStreamSocket from 'node:internal/js_stream_socket';
import { kReinitializeHandle } from 'node:internal/net';
import { getAllowUnauthorized, getOptionValue } from 'node:internal/options';
import { kEmptyObject } from 'node:internal/util';
import { debuglog, type DebugLoggerCallback } from 'node:internal/util/debuglog';
import {
  validateBoolean,
  validateBuffer,
  validateFunction,
  validateInt32,
  validateNumber,
  validateObject,
  validateString,
  validateUint32,
} from 'node:internal/validators';
import type { X509Certificate } from 'node:internal/crypto/x509';
import { checkServerIdentity, convertALPNProtocols } from 'node:internal/tls/identity';
import { getCACertificates, setDefaultCACertificates } from 'node:internal/tls/ca';
import { SecureContext, SecureContextClass, bindTls, createSecureContext } from 'node:internal/tls/common';
import { NativeSecureContext } from 'node:internal/tls/native-context';
import { Pipe, constants as PipeConstants } from 'vela:node/pipe_wrap';
import type { StreamHandle } from 'vela:node/stream_wrap';
import { TCP, constants as TCPConstants } from 'vela:node/tcp_wrap';
import { wrap as wrapHandle, type ClientHelloInfo, type TLSWrap } from 'vela:node/tls_wrap';

const {
  ArrayPrototypeForEach,
  ArrayPrototypeIndexOf,
  ArrayPrototypeJoin,
  ArrayPrototypePush,
  FunctionPrototypeCall,
  ObjectAssign,
  ObjectDefineProperty,
  ObjectSetPrototypeOf,
  ReflectApply,
  RegExp,
  RegExpPrototypeExec,
  StringPrototypeReplace,
  StringPrototypeReplaceAll,
  StringPrototypeSlice,
  Symbol,
} = primordials;

const { owner_symbol } = symbols;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_MULTIPLE_CALLBACK,
  ERR_SOCKET_CLOSED,
  ERR_TLS_ALPN_CALLBACK_INVALID_RESULT,
  ERR_TLS_ALPN_CALLBACK_WITH_PROTOCOLS,
  ERR_TLS_DH_PARAM_SIZE,
  ERR_TLS_HANDSHAKE_TIMEOUT,
  ERR_TLS_INVALID_CONTEXT,
  ERR_TLS_INVALID_STATE,
  ERR_TLS_RENEGOTIATION_DISABLED,
  ERR_TLS_REQUIRED_SERVER_NAME,
  ERR_TLS_SESSION_ATTACK,
  ERR_TLS_SNI_FROM_SERVER,
} = codes;

let debug: Parameters<DebugLoggerCallback>[0] = debuglog('tls', (fn) => {
  debug = fn;
});

export const CLIENT_RENEG_LIMIT = 3;
export const CLIENT_RENEG_WINDOW = 600;
export const DEFAULT_CIPHERS = getOptionValue('--tls-cipher-list') as string;
export const DEFAULT_ECDH_CURVE = 'auto';
export const DEFAULT_MIN_VERSION = getOptionValue('--tls-min-v1.0') ? 'TLSv1'
  : getOptionValue('--tls-min-v1.1') ? 'TLSv1.1'
    : getOptionValue('--tls-min-v1.3') && !getOptionValue('--tls-min-v1.2') ? 'TLSv1.3' : 'TLSv1.2';
export const DEFAULT_MAX_VERSION =
  getOptionValue('--tls-max-v1.2') && !getOptionValue('--tls-max-v1.3') ? 'TLSv1.2' : 'TLSv1.3';

const traceTls = getOptionValue('--trace-tls') as boolean;
const tlsKeylog = getOptionValue('--tls-keylog') as string;
const kConnectOptions: unique symbol = Symbol('connect-options') as typeof kConnectOptions;
const kDisableRenegotiation: unique symbol = Symbol('disable-renegotiation') as typeof kDisableRenegotiation;
const kErrorEmitted: unique symbol = Symbol('error-emitted') as typeof kErrorEmitted;
const kHandshakeTimeout: unique symbol = Symbol('handshake-timeout') as typeof kHandshakeTimeout;
const kRes: unique symbol = Symbol('res') as typeof kRes;
const kSecureContext: unique symbol = Symbol('secureContext') as typeof kSecureContext;
const kSNICallback: unique symbol = Symbol('snicallback') as typeof kSNICallback;
const kALPNCallback: unique symbol = Symbol('alpncallback') as typeof kALPNCallback;
const kEnableTrace: unique symbol = Symbol('enableTrace') as typeof kEnableTrace;
const kPskCallback: unique symbol = Symbol('pskcallback') as typeof kPskCallback;
const kPskIdentityHint: unique symbol = Symbol('pskidentityhint') as typeof kPskIdentityHint;
const kPendingSession: unique symbol = Symbol('pendingSession') as typeof kPendingSession;
const kIsVerified: unique symbol = Symbol('verified') as typeof kIsVerified;

type SecureContext = SecureContextClass;

type SNICallbackFn = (
  servername: string,
  cb: (err: Error | null, ctx?: SecureContext | NativeSecureContext | null) => void,
) => void;

type ALPNCallbackFn = (offer: { servername: string | false; protocols: string[] }) => string | undefined;

type CheckServerIdentity = (host: string, cert: Record<string, unknown>) => Error | undefined;

/** An error, as the checks of a peer give it. */
type CodedError = Error & { code?: string };

export interface SecureContextOptions {
  ca?: unknown;
  cert?: unknown;
  ciphers?: string;
  clientCertEngine?: unknown;
  crl?: unknown;
  dhparam?: unknown;
  ecdhCurve?: string;
  honorCipherOrder?: boolean;
  key?: unknown;
  passphrase?: string;
  pfx?: unknown;
  minVersion?: string;
  maxVersion?: string;
  secureProtocol?: string;
  secureOptions?: number;
  servername?: string;
  sessionIdContext?: string;
  sessionTimeout?: number;
  sigalgs?: string;
  ticketKeys?: Buffer;
  privateKeyIdentifier?: unknown;
  privateKeyEngine?: unknown;
  certificateCompression?: unknown;
  ALPNProtocols?: unknown;
  requestCert?: boolean;
  rejectUnauthorized?: boolean;
}

export interface TLSSocketOptions extends SocketOptions, SecureContextOptions {
  isServer?: boolean;
  server?: Server;
  secureContext?: SecureContext;
  credentials?: SecureContext;
  SNICallback?: SNICallbackFn;
  ALPNCallback?: ALPNCallbackFn;
  checkServerIdentity?: CheckServerIdentity;
  enableTrace?: boolean;
  timeout?: number;
  handshakeTimeout?: number;
  host?: string;
  port?: number;
  path?: string;
  /** Whether what it connects to is a pipe. */
  pipe?: boolean;
  pauseOnConnect?: boolean;
  pskCallback?: unknown;
  pskIdentityHint?: unknown;
  requestOCSP?: boolean;
  session?: Buffer | string;
  singleUse?: boolean;
  minDHSize?: number;
  socketPath?: string;
  socket?: NetSocket;
}

/** What `tls.connect` makes of its arguments. */
interface ConnectionOptions extends TLSSocketOptions {
  checkServerIdentity: CheckServerIdentity;
  minDHSize: number;
}

interface ServerOptions extends TLSSocketOptions, Omit<NetServerOptions, keyof TLSSocketOptions> {}

interface TLSSocket extends NetSocket {
  encrypted: true;
  authorized: boolean;
  authorizationError: string | null;
  alpnProtocol: string | false | null;
  servername: string | false | null;
  secureConnecting: boolean;
  ssl: TLSWrap | null;
  handle?: TLSWrap;
  _handle: TLSWrap | null;
  _tlsOptions: TLSSocketOptions;
  _secureEstablished: boolean;
  _securePending: boolean;
  _newSessionPending: boolean;
  _controlReleased: boolean;
  _SNICallback: SNICallbackFn | null;
  _requestCert: boolean;
  _rejectUnauthorized: boolean;
  [kRes]: TLSWrap | null;
  [kSecureContext]: SecureContext | null;
  [kALPNCallback]: ALPNCallbackFn | null;
  [kPendingSession]: Buffer | null;
  [kIsVerified]: boolean;
  [kConnectOptions]?: ConnectionOptions;
  [kDisableRenegotiation]?: boolean;
  [kErrorEmitted]?: boolean;
  _wrapHandle(wrap: NetSocket | null, handle: StreamHandle | null | undefined, prevOwnerWrites: boolean): TLSWrap;
  _init(socket?: DuplexInstance | null, wrap?: NetSocket | null): void;
  _start(): void;
  _finishInit(): void;
  _destroySSL(): void;
  _handleTimeout(): void;
  _emitTLSError(err: Error): void;
  _tlsError(err: Error): Error | null;
  _releaseControl(): boolean;
  disableRenegotiation(): void;
  renegotiate(options: TLSSocketOptions, callback?: (err: Error | null) => void): boolean | undefined;
  exportKeyingMaterial(length: number, label: string, context?: Buffer): Buffer;
  setMaxSendFragment(size: number): boolean;
  setServername(name: string): void;
  setSession(session: Buffer | string): void;
  getSession(): Buffer | null | undefined;
  getPeerCertificate(detailed?: boolean): Record<string, unknown>;
  getCertificate(): Record<string, unknown> | null;
  getPeerX509Certificate(): X509Certificate | undefined;
  getX509Certificate(): X509Certificate | undefined;
  setKeyCert(context: SecureContext | SecureContextOptions): void;
  getCipher: TLSWrap['getCipher'];
  getSharedSigalgs: TLSWrap['getSharedSigalgs'];
  getEphemeralKeyInfo: TLSWrap['getEphemeralKeyInfo'];
  getFinished: TLSWrap['getFinished'];
  getPeerFinished: TLSWrap['getPeerFinished'];
  getProtocol: TLSWrap['getProtocol'];
  getTLSTicket: TLSWrap['getTLSTicket'];
  isSessionReused: TLSWrap['isSessionReused'];
  enableTrace: TLSWrap['enableTrace'];
}

interface TLSSocketConstructor extends Omit<typeof net.Socket, 'prototype'> {
  new (socket?: DuplexInstance | null, options?: TLSSocketOptions): TLSSocket;
  (this: TLSSocket | unknown, socket?: DuplexInstance | null, options?: TLSSocketOptions): TLSSocket | void;
  readonly prototype: TLSSocket;
}

interface Server extends NetServer {
  _contexts: [RegExp, NativeSecureContext][];
  _sharedCreds: SecureContext;
  requestCert: boolean;
  rejectUnauthorized: boolean;
  ALPNCallback?: ALPNCallbackFn;
  ALPNProtocols?: Buffer;
  pfx?: unknown;
  key?: unknown;
  passphrase?: string;
  cert?: unknown;
  clientCertEngine?: unknown;
  ca?: unknown;
  minVersion?: string;
  maxVersion?: string;
  secureProtocol?: string;
  crl?: unknown;
  sigalgs?: string;
  ciphers?: string;
  ecdhCurve?: string;
  dhparam?: unknown;
  honorCipherOrder: boolean;
  secureOptions?: number;
  sessionIdContext: string;
  sessionTimeout?: number;
  ticketKeys?: Buffer;
  privateKeyIdentifier?: unknown;
  privateKeyEngine?: unknown;
  certificateCompression?: unknown;
  [kHandshakeTimeout]: number;
  [kSNICallback]?: SNICallbackFn;
  [kPskCallback]?: unknown;
  [kPskIdentityHint]?: unknown;
  [kEnableTrace]?: boolean;
  setSecureContext(options: SecureContextOptions): void;
  _getServerData(): { ticketKeys: string };
  _setServerData(data: { ticketKeys: string }): void;
  getTicketKeys(): Buffer;
  setTicketKeys(keys: Buffer): void;
  addContext(servername: string, context: SecureContext | SecureContextOptions): void;
}

type SecureListener = (socket: TLSSocket) => void;

interface ServerConstructor extends Omit<typeof net.Server, 'prototype'> {
  new (options?: ServerOptions | SecureListener | null, listener?: SecureListener): Server;
  (this: Server | unknown, options?: ServerOptions | SecureListener | null, listener?: SecureListener): Server | void;
  readonly prototype: Server;
}

const noop = () => {};

function ownerOf(handle: TLSWrap): TLSSocket {
  return handle[owner_symbol] as TLSSocket;
}

const kTLSSessionStatePrefix = Buffer.from('\0nodejs:tls:session:1\0');

function getSessionServerIdentity(options?: TLSSocketOptions): string {
  return options?.servername ||
         options?.host ||
         options?.socket?._host ||
         'localhost';
}

function wrapSessionState(session: Buffer | undefined, options?: TLSSocketOptions): Buffer | undefined {
  if (!Buffer.isBuffer(session) || options?.isServer)
    return session;

  const servername = Buffer.from(getSessionServerIdentity(options), 'utf8');
  const servernameLength = Buffer.allocUnsafe(2);
  servernameLength.writeUInt16BE(servername.length, 0);

  return Buffer.concat([
    kTLSSessionStatePrefix,
    servernameLength,
    servername,
    session,
  ]);
}

function unwrapSessionState(session: unknown): { servername: string; session: Buffer } | undefined {
  if (!Buffer.isBuffer(session) ||
      session.length < kTLSSessionStatePrefix.length + 2 ||
      Buffer.compare(
        session.subarray(0, kTLSSessionStatePrefix.length),
        kTLSSessionStatePrefix,
      ) !== 0) {
    return;
  }

  const start = kTLSSessionStatePrefix.length;
  const servernameLength = session.readUInt16BE(start);
  const servernameStart = start + 2;
  const servernameEnd = servernameStart + servernameLength;
  if (session.length < servernameEnd)
    return;

  return {
    servername: session.toString('utf8', servernameStart, servernameEnd),
    session: session.subarray(servernameEnd),
  };
}

function getSessionForReuse(session: Buffer | string | undefined, options?: TLSSocketOptions): Buffer | undefined {
  if (typeof session === 'string')
    session = Buffer.from(session, 'latin1');

  if (options?.isServer)
    return session;

  const wrappedSession = unwrapSessionState(session);
  if (wrappedSession !== undefined) {
    const servername = getSessionServerIdentity(options);
    if (wrappedSession.servername !== servername) {
      debug('ignore session for %s: authenticated for %s',
            servername, wrappedSession.servername);
      return;
    }

    return wrappedSession.session;
  }

  if (Buffer.isBuffer(session) && options?.rejectUnauthorized !== false) {
    debug('ignore raw session for verified client connection to %s',
          getSessionServerIdentity(options));
    return;
  }

  return session;
}

let tlsTracingWarned = false;

/** The times and the number of a server's handshakes. */
type CountedWrap = TLSWrap & { lastHandshakeTime: number; handshakes: number };

// Server side times how long a handshake is taking to protect against slow
// handshakes being used for DoS.
function onhandshakestart(this: CountedWrap, now: number): void {
  debug('server onhandshakestart');

  const { lastHandshakeTime } = this;
  assert(now >= lastHandshakeTime,
         `now (${now}) < lastHandshakeTime (${lastHandshakeTime})`);

  this.lastHandshakeTime = now;

  // If this is the first handshake we can skip the rest of the checks.
  if (lastHandshakeTime === 0)
    return;

  if ((now - lastHandshakeTime) >= tls.CLIENT_RENEG_WINDOW * 1000)
    this.handshakes = 1;
  else
    this.handshakes++;

  const owner = ownerOf(this);

  assert(owner._tlsOptions.isServer);

  if (this.handshakes > tls.CLIENT_RENEG_LIMIT) {
    owner._emitTLSError(new ERR_TLS_SESSION_ATTACK());
    return;
  }

  if (owner[kDisableRenegotiation])
    owner._emitTLSError(new ERR_TLS_RENEGOTIATION_DISABLED());
}

function onhandshakedone(this: TLSWrap): void {
  debug('server onhandshakedone');

  const owner = ownerOf(this);
  assert(owner._tlsOptions.isServer);

  // `newSession` callback wasn't called yet
  if (owner._newSessionPending) {
    owner._securePending = true;
    return;
  }

  owner._finishInit();
}


function loadSession(this: TLSWrap, hello: ClientHelloInfo): void {
  debug('server onclienthello',
        'sessionid.len', hello.sessionId.length,
        'ticket?', hello.tlsTicket,
  );
  const owner = ownerOf(this);

  let once = false;
  function onSession(err?: Error | null, session?: Buffer | null): unknown {
    debug('server resumeSession callback(err %j, sess? %s)', err, !!session);
    if (once)
      return owner.destroy(new ERR_MULTIPLE_CALLBACK());
    once = true;

    if (err)
      return owner.destroy(err);

    if (owner._handle === null)
      return owner.destroy(new ERR_SOCKET_CLOSED());

    owner._handle.loadSession(session);
    // Session is loaded. Let the handshake continue.
    owner._handle.clientHelloDone();
  }

  if (hello.sessionId.length <= 0 ||
      hello.tlsTicket ||
      (owner.server &&
      !(() => {
        try {
          return owner.server!.emit('resumeSession', hello.sessionId, onSession);
        } catch (err) {
          onSession(err as Error);
          return true;
        }
      })())) {
    // Sessions without identifiers can't be resumed.
    // Sessions with tickets can be resumed directly from the ticket, no server
    // session storage is necessary.
    // Without a call to a resumeSession listener, a session will never be
    // loaded, so let the handshake continue.
    owner._handle!.clientHelloDone();
  }
}


function loadSNI(this: TLSWrap, info: ClientHelloInfo): void {
  const owner = ownerOf(this);
  const servername = info.servername;
  if (!servername || !owner._SNICallback)
    return requestOCSP(owner, info);

  let once = false;
  try {
    owner._SNICallback(servername, (err, context) => {
      if (once)
        return owner.destroy(new ERR_MULTIPLE_CALLBACK());
      once = true;

      if (err)
        return owner.destroy(err);

      if (owner._handle === null)
        return owner.destroy(new ERR_SOCKET_CLOSED());

      // TODO(indutny): eventually disallow raw `SecureContext`
      if (context)
        owner._handle.sni_context = (context as SecureContext).context || context;

      requestOCSP(owner, info);
    });
  } catch (err) {
    owner.destroy(err as Error);
  }
}


function callALPNCallback(this: TLSWrap, protocolsBuffer: Buffer): number | undefined {
  const handle = this;
  const socket = ownerOf(handle);

  try {
    const servername = handle.getServername();

    // Collect all the protocols from the given buffer:
    const protocols: string[] = [];
    let offset = 0;
    while (offset < protocolsBuffer.length) {
      const protocolLen = protocolsBuffer[offset];
      offset += 1;

      const protocol = protocolsBuffer.subarray(offset, offset + protocolLen);
      offset += protocolLen;

      ArrayPrototypePush(protocols, protocol.toString('ascii'));
    }

    const selectedProtocol = socket[kALPNCallback]!({
      servername,
      protocols,
    });

    // Undefined -> all proposed protocols rejected
    if (selectedProtocol === undefined) return undefined;

    const protocolIndex = ArrayPrototypeIndexOf(protocols, selectedProtocol);
    if (protocolIndex === -1) {
      throw new ERR_TLS_ALPN_CALLBACK_INVALID_RESULT(selectedProtocol, protocols);
    }
    let protocolOffset = 0;
    for (let i = 0; i < protocolIndex; i++) {
      protocolOffset += 1 + protocols[i].length;
    }

    return protocolOffset;
  } catch (err) {
    socket.destroy(err as Error);
    return undefined;
  }
}

function requestOCSP(socket: TLSSocket, info: ClientHelloInfo): void {
  if (!info.OCSPRequest || !socket.server)
    return requestOCSPDone(socket);

  const server = socket.server as Server;
  let ctx = socket._handle!.sni_context as SecureContext | NativeSecureContext | undefined;

  if (!ctx) {
    ctx = server._sharedCreds;

    // TLS socket is using a `net.Server` instead of a tls.TLSServer.
    // Some TLS properties like `server._sharedCreds` will not be present
    if (!ctx)
      return requestOCSPDone(socket);
  }

  // TODO(indutny): eventually disallow raw `SecureContext`
  const context = ((ctx as SecureContext).context || ctx) as NativeSecureContext;

  if (server.listenerCount('OCSPRequest') === 0) {
    return requestOCSPDone(socket);
  }

  let once = false;
  const onOCSP = (err?: Error | null, response?: Buffer | null): unknown => {
    debug('server OCSPRequest done', 'handle?', !!socket._handle, 'once?', once,
          'response?', !!response, 'err?', err);
    if (once)
      return socket.destroy(new ERR_MULTIPLE_CALLBACK());
    once = true;

    if (err)
      return socket.destroy(err);

    if (socket._handle === null)
      return socket.destroy(new ERR_SOCKET_CLOSED());

    if (response)
      socket._handle.setOCSPResponse(response);
    requestOCSPDone(socket);
  };

  debug('server oncertcb emit OCSPRequest');
  try {
    server.emit('OCSPRequest',
                context.getCertificate(),
                context.getIssuer(),
                onOCSP);
  } catch (err) {
    socket.destroy(err as Error);
  }
}

function requestOCSPDone(socket: TLSSocket): void {
  debug('server certcb done');
  try {
    socket._handle!.certCbDone();
  } catch (e) {
    debug('server certcb done errored', e);
    socket.destroy(e as Error);
  }
}

function onnewsessionclient(this: TLSWrap, _sessionId: Buffer, session: Buffer): void {
  debug('client emit session');
  const owner = ownerOf(this);
  const wrappedSession = wrapSessionState(session, owner[kConnectOptions]);
  if (owner[kIsVerified]) {
    owner.emit('session', wrappedSession);
  } else {
    owner[kPendingSession] = wrappedSession!;
  }
}

function onnewsession(this: TLSWrap, sessionId: Buffer, session: Buffer): void {
  debug('onnewsession');
  const owner = ownerOf(this);

  // TODO(@sam-github) no server to emit the event on, but handshake won't
  // continue unless newSessionDone() is called, should it be, or is that
  // situation unreachable, or only occurring during shutdown?
  if (!owner.server)
    return;

  let once = false;
  const done = (): void => {
    debug('onnewsession done');
    if (once)
      return;
    once = true;

    if (owner._handle === null) {
      owner.destroy(new ERR_SOCKET_CLOSED());
      return;
    }

    this.newSessionDone();

    owner._newSessionPending = false;
    if (owner._securePending)
      owner._finishInit();
    owner._securePending = false;
  };

  owner._newSessionPending = true;

  let hasEmitted = false;
  try {
    hasEmitted = owner.server.emit('newSession', sessionId, session, done);
  } catch (err) {
    owner.server.emit('error', err);
  }
  if (!hasEmitted)
    done();
}

function onkeylog(this: TLSWrap, line: Buffer): void {
  debug('onkeylog');
  ownerOf(this).emit('keylog', line);
}

function onocspresponse(this: TLSWrap, resp: Buffer | null): void {
  debug('client onocspresponse');
  ownerOf(this).emit('OCSPResponse', resp);
}

function onerror(this: TLSWrap, err: Error): void {
  const owner = ownerOf(this);
  debug('%s onerror %s had? %j',
        (typeof owner._tlsOptions === 'object' && owner._tlsOptions !== null) ?
          owner._tlsOptions.isServer ? 'server' : 'client' :
          'unknown',
        err, owner._hadError);

  if (owner._hadError)
    return;

  owner._hadError = true;

  // Destroy socket if error happened before handshake's finish
  if (!owner._secureEstablished) {
    // When handshake fails control is not yet released,
    // so self._tlsError will return null instead of actual error

    // Set closing the socket after emitting an event since the socket needs to
    // be accessible when the `tlsClientError` event is emitted.
    owner._closeAfterHandlingError = true;
    owner.destroy(err);
  } else if (owner._tlsOptions?.isServer &&
             owner._rejectUnauthorized &&
             RegExpPrototypeExec(/peer did not return a certificate/, err.message) !== null) {
    // Ignore server's authorization errors
    owner.destroy();
  } else {
    // Emit error
    owner._emitTLSError(err);
  }
}

// Used by both client and server TLSSockets to start data flowing from _handle,
// read(0) causes a StreamBase::ReadStart, via Socket._read.
function initRead(tlsSocket: TLSSocket, socket?: DuplexInstance | null): void {
  debug('%s initRead',
        tlsSocket._tlsOptions.isServer ? 'server' : 'client',
        'handle?', !!tlsSocket._handle,
        'buffered?', !!socket && socket.readableLength,
  );
  // If we were destroyed already don't bother reading
  if (!tlsSocket._handle)
    return;

  // Socket already has some buffered data - emulate receiving it
  if (socket?.readableLength) {
    let buf: Buffer | null;
    while ((buf = socket.read() as Buffer | null) !== null)
      tlsSocket._handle?.receive(buf);
  }

  tlsSocket.read(0);
}

/**
 * Provides a wrap of socket stream to do encrypted communication.
 */
const TLSSocket: TLSSocketConstructor = function(
  this: TLSSocket,
  socket?: DuplexInstance | null,
  opts?: TLSSocketOptions,
): TLSSocket | void {
  // Vela: Node's throws without `new`, for `this` is undefined there.
  if (!(this instanceof TLSSocket)) return new TLSSocket(socket, opts);

  const tlsOptions: TLSSocketOptions = { ...opts };
  let enableTrace = tlsOptions.enableTrace;

  if (enableTrace == null) {
    enableTrace = traceTls;

    if (enableTrace && !tlsTracingWarned) {
      tlsTracingWarned = true;
      process.emitWarning('Enabling --trace-tls can expose sensitive data in ' +
                          'the resulting log.');
    }
  } else {
    validateBoolean(enableTrace, 'options.enableTrace');
  }

  if (tlsOptions.ALPNProtocols)
    tls.convertALPNProtocols(tlsOptions.ALPNProtocols, tlsOptions);

  this._tlsOptions = tlsOptions;
  this._secureEstablished = false;
  this._securePending = false;
  this._newSessionPending = false;
  this._controlReleased = false;
  this.secureConnecting = true;
  this._SNICallback = null;
  this[kALPNCallback] = null;
  this.servername = null;
  this.alpnProtocol = null;
  this.authorized = false;
  this.authorizationError = null;
  this[kRes] = null;
  this[kSecureContext] = null;
  this[kIsVerified] = false;
  this[kPendingSession] = null;

  let wrap: NetSocket | null;
  let handle: StreamHandle | null | undefined;
  let wrapHasActiveWriteFromPrevOwner: boolean;

  if (socket) {
    if (socket instanceof net.Socket && socket._handle) {
      // 1. connected socket
      wrap = socket;
    } else {
      // 2. socket has no handle so it is js not c++
      // 3. unconnected sockets are wrapped
      // TLS expects to interact from C++ with a net.Socket that has a C++ stream
      // handle, but a JS stream doesn't have one. Wrap it up to make it look like
      // a socket.
      wrap = new JSStreamSocket(socket);
    }

    handle = wrap._handle;
    wrapHasActiveWriteFromPrevOwner = wrap.writableLength > 0;
  } else {
    // 4. no socket, one will be created with net.Socket().connect
    wrap = null;
    wrapHasActiveWriteFromPrevOwner = false;
  }

  // Just a documented property to make secure sockets
  // distinguishable from regular ones.
  this.encrypted = true;

  FunctionPrototypeCall(net.Socket, this, {
    handle: this._wrapHandle(wrap, handle, wrapHasActiveWriteFromPrevOwner),
    allowHalfOpen: socket ? socket.allowHalfOpen : tlsOptions.allowHalfOpen,
    pauseOnCreate: tlsOptions.pauseOnConnect,
    manualStart: true,
    highWaterMark: tlsOptions.highWaterMark,
    onread: !socket ? tlsOptions.onread : null,
    signal: tlsOptions.signal,
    noDelay: tlsOptions.noDelay,
    keepAlive: tlsOptions.keepAlive,
    keepAliveInitialDelay: tlsOptions.keepAliveInitialDelay,
  });

  // Proxy for API compatibility
  this.ssl = this._handle;  // C++ TLSWrap object

  this.on('error', this._tlsError);

  this._init(socket, wrap);

  if (enableTrace && this._handle)
    this._handle.enableTrace();

  if (wrapHasActiveWriteFromPrevOwner) {
    // `wrap` is a streams.Writable in JS. This empty write will be queued
    // and hence finish after all existing writes, which is the timing
    // we want to start to send any tls data to `wrap`.
    wrap!.write('', (err?: Error | null) => {
      if (err) {
        debug('error got before writing any tls data to the underlying stream');
        this.destroy(err);
        return;
      }

      this._handle!.writesIssuedByPrevListenerDone();
    });
  }

  // Read on next tick so the caller has a chance to setup listeners
  process.nextTick(initRead, this, socket);
} as TLSSocketConstructor;
ObjectSetPrototypeOf(TLSSocket.prototype, net.Socket.prototype);
ObjectSetPrototypeOf(TLSSocket, net.Socket);

// A single-use context is owned by the socket that created it, so its SSL_CTX
// can be released as soon as the socket is gone instead of waiting for the JS
// wrapper to be garbage collected. It is shared by every handle the socket
// goes through, so it must outlive any individual TLSWrap.
function closeSingleUseContext(secureContext: SecureContext | null): void {
  if (secureContext !== null && secureContext.singleUse &&
      secureContext.context !== null) {
    secureContext.context.close();
    secureContext.context = null;
  }
}

TLSSocket.prototype.disableRenegotiation = function disableRenegotiation() {
  this[kDisableRenegotiation] = true;
};

TLSSocket.prototype._wrapHandle = function(wrap, handle, wrapHasActiveWriteFromPrevOwner) {
  const options = this._tlsOptions;
  if (!handle) {
    handle = options.pipe ?
      new Pipe(PipeConstants.SOCKET) :
      new TCP(TCPConstants.SOCKET);
    handle[owner_symbol] = this;
  }

  // Wrap socket's handle
  const context = options.secureContext ||
                  options.credentials ||
                  tls.createSecureContext(options);
  if (!(context.context instanceof NativeSecureContext)) {
    throw new ERR_TLS_INVALID_CONTEXT('context');
  }

  const res = wrapHandle(handle, context.context,
                         !!options.isServer,
                         wrapHasActiveWriteFromPrevOwner);
  res._parentWrap = wrap;  // JS object: net.Socket, JSStreamSocket, ...
  res._secureContext = context;
  this[kSecureContext] = context;
  res.reading = handle.reading;
  this[kRes] = res;
  defineHandleReading(this, handle);

  // Guard against adding multiple listeners, as this method may be called
  // repeatedly on the same socket by reinitializeHandle
  if (this.listenerCount('close', onSocketCloseDestroySSL) === 0) {
    this.on('close', onSocketCloseDestroySSL);
  }

  if (wrap) {
    wrap.on('close', () => this.destroy());
  }

  return res;
};

TLSSocket.prototype[kReinitializeHandle] = function reinitializeHandle(this: TLSSocket, handle: StreamHandle) {
  const originalServername = this.ssl ? this._handle!.getServername() : null;
  const originalSession = this.ssl ? this._handle!.getSession() : null;

  this.handle = this._wrapHandle(null, handle, false);
  this.ssl = this._handle;

  FunctionPrototypeCall(net.Socket.prototype[kReinitializeHandle], this, this.handle);
  this._init();

  if (this._tlsOptions.enableTrace) {
    this._handle!.enableTrace();
  }

  if (originalSession) {
    this.setSession(originalSession);
  }

  if (originalServername) {
    this.setServername(originalServername);
  }
};

// This eliminates a cyclic reference to TLSWrap
// Ref: https://github.com/nodejs/node/commit/f7620fb96d339f704932f9bb9a0dceb9952df2d4
function defineHandleReading(socket: TLSSocket, handle: StreamHandle): void {
  ObjectDefineProperty(handle, 'reading', {
    __proto__: null,
    get: () => {
      return socket[kRes]?.reading;
    },
    set: (value: boolean) => {
      if (socket[kRes]) socket[kRes].reading = value;
    },
  });
}

function onSocketCloseDestroySSL(this: TLSSocket): void {
  // Make sure we are not doing it on OpenSSL's stack
  setImmediate(destroySSL, this);
  this[kRes] = null;
}

function destroySSL(self: TLSSocket): void {
  self._destroySSL();
}

TLSSocket.prototype._destroySSL = function _destroySSL() {
  if (this.ssl) {
    this.ssl.destroySSL();
    this.ssl = null;
  }
  // Release the context here rather than when a handle closes: a socket that
  // swaps handles, as autoSelectFamily retries do, shares one context across
  // the successive TLSWraps and still needs it after the old handle is gone.
  // TLSWrap.close() may already have cleared `ssl` on the way here.
  closeSingleUseContext(this[kSecureContext]);
  this[kSecureContext] = null;
  this[kPendingSession] = null;
  this[kIsVerified] = false;
};

function keylogNewListener(this: TLSSocket, event: string | symbol): void {
  if (event !== 'keylog')
    return;

  // Guard against enableKeylogCallback after destroy
  if (!this._handle) return;
  this._handle.enableKeylogCallback();

  // Remove this listener since it's no longer needed.
  this.removeListener('newListener', keylogNewListener);
}

function newListener(this: TLSSocket, event: string | symbol): void {
  if (event !== 'session')
    return;

  // Guard against enableSessionCallbacks after destroy
  if (!this._handle) return;
  this._handle.enableSessionCallbacks();

  // Remove this listener since it's no longer needed.
  this.removeListener('newListener', newListener);
}

// Constructor guts, arbitrarily factored out.
let warnOnTlsKeylog = true;
let warnOnTlsKeylogError = true;
TLSSocket.prototype._init = function(socket, wrap) {
  const options = this._tlsOptions;
  const ssl = this._handle!;
  this.server = options.server ?? null;

  debug('%s _init',
        options.isServer ? 'server' : 'client',
        'handle?', !!ssl,
  );

  // Clients (!isServer) always request a cert, servers request a client cert
  // only on explicit configuration.
  const requestCert = !!options.requestCert || !options.isServer;
  const rejectUnauthorized = !!options.rejectUnauthorized;

  this._requestCert = requestCert;
  this._rejectUnauthorized = rejectUnauthorized;
  if (requestCert || rejectUnauthorized)
    ssl.setVerifyMode(requestCert, rejectUnauthorized);

  // Only call .onkeylog if there is a keylog listener.
  ssl.onkeylog = onkeylog;

  if (this.listenerCount('newListener', keylogNewListener) === 0) {
    this.on('newListener', keylogNewListener);
  }

  if (options.isServer) {
    const counted = ssl as CountedWrap;
    counted.onhandshakestart = onhandshakestart;
    ssl.onhandshakedone = onhandshakedone;
    ssl.onclienthello = loadSession;
    ssl.oncertcb = loadSNI;
    ssl.onnewsession = onnewsession;
    counted.lastHandshakeTime = 0;
    counted.handshakes = 0;

    if (options.ALPNCallback) {
      validateFunction(options.ALPNCallback, 'options.ALPNCallback');
      this[kALPNCallback] = options.ALPNCallback;
      ssl.ALPNCallback = callALPNCallback;
      ssl.enableALPNCb();
    }

    if (this.server) {
      if (this.server.listenerCount('resumeSession') > 0 ||
          this.server.listenerCount('newSession') > 0) {
        ssl.enableSessionCallbacks();
      }
      if (this.server.listenerCount('OCSPRequest') > 0)
        ssl.enableCertCb();
    }
  } else {
    ssl.onhandshakestart = noop;
    ssl.onhandshakedone = () => {
      debug('client onhandshakedone');
      this._finishInit();
    };
    ssl.onocspresponse = onocspresponse;

    if (options.session)
      ssl.setSession(options.session as Buffer);

    ssl.onnewsession = onnewsessionclient;

    // Only call .onnewsession if there is a session listener.
    if (this.listenerCount('newListener', newListener) === 0) {
      this.on('newListener', newListener);
    }
  }

  if (tlsKeylog) {
    if (warnOnTlsKeylog) {
      warnOnTlsKeylog = false;
      process.emitWarning('Using --tls-keylog makes TLS connections insecure ' +
        'by writing secret key material to file ' + tlsKeylog);
    }
    this.on('keylog', (line: Buffer) => {
      appendFile(tlsKeylog, line, { mode: 0o600 }, (err: unknown) => {
        if (err && warnOnTlsKeylogError) {
          warnOnTlsKeylogError = false;
          process.emitWarning('Failed to write TLS keylog (this warning ' +
            'will not be repeated): ' + err);
        }
      });
    });
  }

  ssl.onerror = onerror;

  // If custom SNICallback was given, or if
  // there're SNI contexts to perform match against -
  // set `.onsniselect` callback.
  if (options.isServer &&
      options.SNICallback &&
      (options.SNICallback !== SNICallback ||
       (options.server && options.server._contexts.length))) {
    validateFunction(options.SNICallback, 'options.SNICallback');
    this._SNICallback = options.SNICallback;
    ssl.enableCertCb();
  }

  if (options.ALPNProtocols)
    ssl.setALPNProtocols(options.ALPNProtocols as Buffer);

  // Vela: `rustls` has no pre-shared keys, so `pskCallback` is never asked.

  // We can only come here via [kWrapConnectedHandle]() call that happens
  // if the connection is established with `autoSelectFamily` set to `true`.
  const connectOptions = this[kConnectOptions];
  if (!options.isServer && connectOptions) {
    if (connectOptions.servername) {
      this.setServername(connectOptions.servername);
    }
  }

  if (options.handshakeTimeout! > 0)
    this.setTimeout(options.handshakeTimeout!, this._handleTimeout);

  if (socket instanceof net.Socket) {
    this._parent = socket;

    // To prevent assertion in afterConnect() and properly kick off readStart
    this.connecting = socket.connecting || !socket._handle;
    socket.once('connect', () => {
      this.connecting = false;
      this.emit('connect');
    });
  }

  // Assume `tls.connect()`
  if (wrap) {
    wrap.on('error', (err: Error) => this._emitTLSError(err));
  } else {
    assert(!socket);
    this.connecting = true;
  }
};

TLSSocket.prototype.renegotiate = function(options, callback) {
  validateObject(options, 'options');
  if (callback !== undefined) {
    validateFunction(callback, 'callback');
  }

  debug('%s renegotiate()',
        this._tlsOptions.isServer ? 'server' : 'client',
        'destroyed?', this.destroyed,
  );

  if (this.destroyed)
    return;

  let requestCert = !!this._requestCert;
  let rejectUnauthorized = !!this._rejectUnauthorized;

  if (options.requestCert !== undefined)
    requestCert = !!options.requestCert;
  if (options.rejectUnauthorized !== undefined)
    rejectUnauthorized = !!options.rejectUnauthorized;

  if (requestCert !== this._requestCert ||
      rejectUnauthorized !== this._rejectUnauthorized) {
    this._handle!.setVerifyMode(requestCert, rejectUnauthorized);
    this._requestCert = requestCert;
    this._rejectUnauthorized = rejectUnauthorized;
  }
  // Ensure that we'll cycle through internal openssl's state
  this.write('');

  try {
    this._handle!.renegotiate();
  } catch (err) {
    if (callback) {
      process.nextTick(callback, err as Error);
    }
    return false;
  }

  // Ensure that we'll cycle through internal openssl's state
  this.write('');

  if (callback) {
    this.once('secure', () => callback(null));
  }

  return true;
};

TLSSocket.prototype.exportKeyingMaterial = function(length, label, context) {
  validateUint32(length, 'length', true);
  validateString(label, 'label');
  if (context !== undefined)
    validateBuffer(context, 'context');

  if (!this._secureEstablished)
    throw new ERR_TLS_INVALID_STATE();

  return this._handle!.exportKeyingMaterial(length, label, context);
};

TLSSocket.prototype.setMaxSendFragment = function setMaxSendFragment(size) {
  validateInt32(size, 'size');
  return this._handle!.setMaxSendFragment(size) === 1;
};

TLSSocket.prototype._handleTimeout = function() {
  this._emitTLSError(new ERR_TLS_HANDSHAKE_TIMEOUT());
};

TLSSocket.prototype._emitTLSError = function(err) {
  const e = this._tlsError(err);
  if (e)
    this.emit('error', e);
};

TLSSocket.prototype._tlsError = function(err) {
  this.emit('_tlsError', err);
  if (this._controlReleased)
    return err;
  return null;
};

TLSSocket.prototype._releaseControl = function() {
  if (this._controlReleased)
    return false;
  this._controlReleased = true;
  this.removeListener('error', this._tlsError);
  return true;
};

TLSSocket.prototype._finishInit = function() {
  // Guard against getting onhandshakedone() after .destroy().
  // * 1.2: If destroy() during onocspresponse(), then write of next handshake
  // record fails, the handshake done info callbacks does not occur, and the
  // socket closes.
  // * 1.3: The OCSP response comes in the same record that finishes handshake,
  // so even after .destroy(), the handshake done info callback occurs
  // immediately after onocspresponse(). Ignore it.
  if (!this._handle)
    return;

  this.alpnProtocol = this._handle.getALPNNegotiatedProtocol();
  // The servername could be set by TLSWrap::SelectSNIContextCallback().
  if (this.servername === null) {
    this.servername = this._handle.getServername();
  }

  debug('%s _finishInit',
        this._tlsOptions.isServer ? 'server' : 'client',
        'handle?', !!this._handle,
        'alpn', this.alpnProtocol,
        'servername', this.servername);

  this._secureEstablished = true;
  if (this._tlsOptions.handshakeTimeout! > 0)
    this.setTimeout(0, this._handleTimeout);
  this.emit('secure');

  // Vela: who listened for 'secure' has looked at the peer, and did not destroy this. Only now
  // does anything of the program pass.
  const { _handle: handle } = this;
  if (handle && !this.destroyed) {
    handle.approve();
    handle.resume();
  }
};

TLSSocket.prototype._start = function() {
  debug('%s _start',
        this._tlsOptions.isServer ? 'server' : 'client',
        'handle?', !!this._handle,
        'connecting?', this.connecting,
        'requestOCSP?', !!this._tlsOptions.requestOCSP,
  );
  if (this.connecting) {
    this.once('connect', this._start);
    return;
  }

  // Socket was destroyed before the connection was established
  if (!this._handle)
    return;

  if (this._tlsOptions.requestOCSP)
    this._handle.requestOCSP();
  this._handle.start();
};

TLSSocket.prototype.setServername = function(name) {
  validateString(name, 'name');

  if (this._tlsOptions.isServer) {
    throw new ERR_TLS_SNI_FROM_SERVER();
  }

  this._handle!.setServername(name);
};

TLSSocket.prototype.setSession = function(session) {
  const reused = getSessionForReuse(session, this[kConnectOptions] || this._tlsOptions);
  if (reused !== undefined)
    this._handle!.setSession(reused);
};

TLSSocket.prototype.getSession = function() {
  if (!this._handle)
    return null;

  return wrapSessionState(
    this._handle.getSession(),
    this[kConnectOptions] || this._tlsOptions,
  );
};

// Vela: the certificates come as Node's `translatePeerCertificate` makes them.
TLSSocket.prototype.getPeerCertificate = function(this: TLSSocket, detailed?: boolean) {
  if (this._handle)
    return this._handle.getPeerCertificate(detailed) || {};

  return null;
} as TLSSocket['getPeerCertificate'];

TLSSocket.prototype.getCertificate = function() {
  // It's not a peer cert, but the formatting is identical.
  if (this._handle)
    return this._handle.getCertificate() || {};

  return null;
};

TLSSocket.prototype.getPeerX509Certificate = function() {
  return this._handle?.getPeerX509Certificate();
};

TLSSocket.prototype.getX509Certificate = function() {
  return this._handle?.getX509Certificate();
};

TLSSocket.prototype.setKeyCert = function(context) {
  if (this._handle) {
    const secureContext = context instanceof SecureContextClass ? context : tls.createSecureContext(context);
    this._handle.setKeyCert(secureContext.context!);
  }
};

const socketMethods = [
  'getCipher',
  'getSharedSigalgs',
  'getEphemeralKeyInfo',
  'getFinished',
  'getPeerFinished',
  'getProtocol',
  'getTLSTicket',
  'isSessionReused',
  'enableTrace',
] as const;

// Proxy TLSSocket handle methods
ArrayPrototypeForEach(socketMethods, (name: typeof socketMethods[number]) => {
  ObjectAssign(TLSSocket.prototype, {
    [name]: function socketMethodProxy(this: TLSSocket, ...args: unknown[]): unknown {
      if (this._handle)
        return ReflectApply(this._handle[name], this._handle, args);
      return null;
    },
  });
});

// TODO: support anonymous (nocert)


function onServerSocketSecure(this: TLSSocket): void {
  if (this._requestCert) {
    const verifyError = this._handle!.verifyError();
    if (verifyError) {
      this.authorizationError = verifyError.code!;

      if (this._rejectUnauthorized)
        this.destroy();
    } else if (!this._handle!.hasPeerCertificate()) {
      // Ncrypto reports X509_V_OK for TLS 1.3 resumption without a peer
      // certificate, as it uses PSKs. Require one to authorize the socket.
      this.authorizationError = 'UNABLE_TO_GET_ISSUER_CERT';

      if (this._rejectUnauthorized)
        this.destroy();
    } else {
      this.authorized = true;
    }
  }

  if (!this.destroyed && this._releaseControl()) {
    debug('server emit secureConnection');
    this.secureConnecting = false;
    this._handle?.approve();
    this._tlsOptions.server!.emit('secureConnection', this);
  }
}

function onSocketTLSError(this: TLSSocket, err: Error): void {
  if (!this._controlReleased && !this[kErrorEmitted]) {
    this[kErrorEmitted] = true;
    debug('server emit tlsClientError:', err);
    this._tlsOptions.server!.emit('tlsClientError', err, this);
  }
}

function onSocketKeylog(this: TLSSocket, line: Buffer): void {
  this._tlsOptions.server!.emit('keylog', line, this);
}

function onSocketClose(this: TLSSocket, err?: boolean): void {
  // Closed because of error - no need to emit it twice
  if (err)
    return;

  // Emit ECONNRESET
  if (!this._controlReleased && !this[kErrorEmitted]) {
    this[kErrorEmitted] = true;
    const connReset = new ConnResetException('socket hang up');
    this._tlsOptions.server!.emit('tlsClientError', connReset, this);
  }
}

function tlsConnectionListener(this: Server, rawSocket: NetSocket): void {
  debug('net.Server.on(connection): new TLSSocket');
  const socket = new TLSSocket(rawSocket, {
    secureContext: this._sharedCreds,
    isServer: true,
    server: this,
    requestCert: this.requestCert,
    rejectUnauthorized: this.rejectUnauthorized,
    handshakeTimeout: this[kHandshakeTimeout],
    ALPNProtocols: this.ALPNProtocols,
    ALPNCallback: this.ALPNCallback,
    SNICallback: this[kSNICallback] || SNICallback,
    enableTrace: this[kEnableTrace],
    pauseOnConnect: this.pauseOnConnect,
    pskCallback: this[kPskCallback],
    pskIdentityHint: this[kPskIdentityHint],
  });

  socket.on('secure', onServerSocketSecure);

  if (this.listenerCount('keylog') > 0)
    socket.on('keylog', onSocketKeylog);

  socket[kErrorEmitted] = false;
  socket.on('close', onSocketClose);
  socket.on('_tlsError', onSocketTLSError);
  socket.on('error', onSocketTLSError);
}

const Server: ServerConstructor = function(
  this: Server,
  options?: ServerOptions | SecureListener | null,
  listener?: SecureListener,
): Server | void {
  if (!(this instanceof Server))
    return new Server(options, listener);

  if (typeof options === 'function') {
    listener = options;
    options = kEmptyObject as ServerOptions;
  } else if (options == null || typeof options === 'object') {
    options ??= kEmptyObject as ServerOptions;
  } else {
    throw new ERR_INVALID_ARG_TYPE('options', 'Object', options);
  }

  this._contexts = [];
  this.requestCert = options.requestCert === true;
  this.rejectUnauthorized = options.rejectUnauthorized !== false;

  this.ALPNCallback = options.ALPNCallback;
  if (this.ALPNCallback && options.ALPNProtocols) {
    throw new ERR_TLS_ALPN_CALLBACK_WITH_PROTOCOLS();
  }

  if (options.sessionTimeout)
    this.sessionTimeout = options.sessionTimeout;

  if (options.ticketKeys)
    this.ticketKeys = options.ticketKeys;

  if (options.ALPNProtocols)
    tls.convertALPNProtocols(options.ALPNProtocols, this);

  this.setSecureContext(options);

  this[kHandshakeTimeout] = options.handshakeTimeout || (120 * 1000);
  this[kSNICallback] = options.SNICallback;
  this[kPskCallback] = options.pskCallback;
  this[kPskIdentityHint] = options.pskIdentityHint;

  validateNumber(this[kHandshakeTimeout], 'options.handshakeTimeout');

  if (this[kSNICallback]) {
    validateFunction(this[kSNICallback], 'options.SNICallback');
  }

  if (this[kPskCallback]) {
    validateFunction(this[kPskCallback], 'options.pskCallback');
  }

  if (this[kPskIdentityHint]) {
    validateString(this[kPskIdentityHint], 'options.pskIdentityHint');
  }

  // constructor call
  FunctionPrototypeCall(net.Server, this, options, tlsConnectionListener);

  if (listener) {
    this.on('secureConnection', listener);
  }

  this[kEnableTrace] = options.enableTrace;
} as ServerConstructor;

ObjectSetPrototypeOf(Server.prototype, net.Server.prototype);
ObjectSetPrototypeOf(Server, net.Server);

function createServer(options?: ServerOptions | SecureListener | null, listener?: SecureListener): Server {
  return new Server(options, listener);
}


Server.prototype.setSecureContext = function(options) {
  validateObject(options, 'options');

  this.pfx = options.pfx || undefined;
  this.key = options.key || undefined;
  this.passphrase = options.passphrase || undefined;
  this.cert = options.cert || undefined;
  this.clientCertEngine = options.clientCertEngine || undefined;
  this.ca = options.ca || undefined;
  this.minVersion = options.minVersion || undefined;
  this.maxVersion = options.maxVersion || undefined;
  this.secureProtocol = options.secureProtocol || undefined;
  this.crl = options.crl || undefined;
  this.sigalgs = options.sigalgs;
  this.ciphers = options.ciphers || undefined;
  this.ecdhCurve = options.ecdhCurve;
  this.dhparam = options.dhparam || undefined;

  if (options.honorCipherOrder !== undefined)
    this.honorCipherOrder = !!options.honorCipherOrder;
  else
    this.honorCipherOrder = true;

  this.secureOptions = options.secureOptions || undefined;

  if (options.sessionIdContext) {
    this.sessionIdContext = options.sessionIdContext;
  } else {
    this.sessionIdContext = StringPrototypeSlice(createHash('sha1')
      .update(ArrayPrototypeJoin(process.argv, ' '))
      .digest('hex') as string, 0, 32);
  }

  if (options.sessionTimeout)
    this.sessionTimeout = options.sessionTimeout;

  if (options.ticketKeys)
    this.ticketKeys = options.ticketKeys;

  this.privateKeyIdentifier = options.privateKeyIdentifier;
  this.privateKeyEngine = options.privateKeyEngine;
  this.certificateCompression = options.certificateCompression;

  this._sharedCreds = tls.createSecureContext({
    pfx: this.pfx,
    key: this.key,
    passphrase: this.passphrase,
    cert: this.cert,
    clientCertEngine: this.clientCertEngine,
    ca: this.ca,
    ciphers: this.ciphers,
    sigalgs: this.sigalgs,
    ecdhCurve: this.ecdhCurve,
    dhparam: this.dhparam,
    minVersion: this.minVersion,
    maxVersion: this.maxVersion,
    secureProtocol: this.secureProtocol,
    secureOptions: this.secureOptions,
    honorCipherOrder: this.honorCipherOrder,
    crl: this.crl,
    sessionIdContext: this.sessionIdContext,
    ticketKeys: this.ticketKeys,
    sessionTimeout: this.sessionTimeout,
    privateKeyIdentifier: this.privateKeyIdentifier,
    privateKeyEngine: this.privateKeyEngine,
    certificateCompression: this.certificateCompression,
  });
};


Server.prototype._getServerData = function() {
  return {
    ticketKeys: this.getTicketKeys().toString('hex'),
  };
};


Server.prototype._setServerData = function(data) {
  this.setTicketKeys(Buffer.from(data.ticketKeys, 'hex'));
};


Server.prototype.getTicketKeys = function getTicketKeys() {
  return this._sharedCreds.context!.getTicketKeys();
};


Server.prototype.setTicketKeys = function setTicketKeys(keys) {
  validateBuffer(keys);
  assert(keys.byteLength === 48,
         'Session ticket keys must be a 48-byte buffer');
  this._sharedCreds.context!.setTicketKeys(keys);
};

// SNI Contexts High-Level API
Server.prototype.addContext = function(servername, context) {
  if (!servername) {
    throw new ERR_TLS_REQUIRED_SERVER_NAME();
  }

  const re = new RegExp(`^${
    StringPrototypeReplaceAll(
      StringPrototypeReplace(servername, /([.^$+?\-\\[\]{}])/g, '\\$1'),
      '*', '[^.]*')
  }$`, 'i');

  const secureContext =
    context instanceof SecureContextClass ? context : tls.createSecureContext(context);
  ArrayPrototypePush(this._contexts, [re, secureContext.context!]);
};

Server.prototype[EE.captureRejectionSymbol] = function(
  this: Server, err: Error, event: string | symbol, ...args: unknown[]) {

  switch (event) {
    case 'secureConnection':
      (args[0] as TLSSocket).destroy(err);
      break;
    default:
      ReflectApply(net.Server.prototype[EE.captureRejectionSymbol]!, this, [err, event, ...args]);
  }
};

function SNICallback(
  this: TLSSocket,
  servername: string,
  callback: (err: Error | null, ctx?: NativeSecureContext) => void,
): void {
  const contexts = (this.server as Server)._contexts;

  for (let i = contexts.length - 1; i >= 0; --i) {
    const elem = contexts[i];
    if (RegExpPrototypeExec(elem[0], servername) !== null) {
      callback(null, elem[1]);
      return;
    }
  }

  callback(null, undefined);
}


// Target API:
//
//  let s = tls.connect({port: 8000, host: "google.com"}, function() {
//    if (!s.authorized) {
//      s.destroy();
//      return;
//    }
//
//    // s.socket;
//
//    s.end("hello world\n");
//  });
//
//
function normalizeConnectArgs(listArgs: unknown[]): [options: TLSSocketOptions, cb?: () => void] {
  const args = net._normalizeArgs<NetConnectOptions>(listArgs);
  const options = args[0] as TLSSocketOptions;
  const cb = args[1] as (() => void) | null;

  // If args[0] was options, then normalize dealt with it.
  // If args[0] is port, or args[0], args[1] is host, port, we need to
  // find the options and merge them in, normalize's options has only
  // the host/port/path args that it knows about, not the tls options.
  // This means that options.host overrides a host arg.
  if (listArgs[1] !== null && typeof listArgs[1] === 'object') {
    ObjectAssign(options, listArgs[1]);
  } else {
    ObjectAssign(options, listArgs[2]);
  }

  return cb ? [options, cb] : [options];
}

function onConnectSecure(this: TLSSocket): void {
  const options = this[kConnectOptions]!;

  // Check the size of DHE parameter above minimum requirement
  // specified in options.
  const ekeyinfo = this.getEphemeralKeyInfo()!;
  if (ekeyinfo.type === 'DH' && ekeyinfo.size! < options.minDHSize) {
    const err = new ERR_TLS_DH_PARAM_SIZE(ekeyinfo.size!);
    debug('client emit:', err);
    this.emit('error', err);
    this.destroy();
    return;
  }

  let verifyError: CodedError | null | undefined = this._handle!.verifyError();

  // Verify that server's identity matches it's certificate's names
  // Unless server has resumed our existing session
  if (!verifyError && !this.isSessionReused()) {
    const cert = this.getPeerCertificate(true);
    verifyError = options.checkServerIdentity(
      getSessionServerIdentity(options),
      cert,
    );
  }

  if (verifyError) {
    this.authorized = false;
    this.authorizationError = verifyError.code || verifyError.message;

    // rejectUnauthorized property can be explicitly defined as `undefined`
    // causing the assignment to default value (`true`) fail. Before assigning
    // it to the tlssock connection options, explicitly check if it is false
    // and update rejectUnauthorized property. The property gets used by
    // TLSSocket connection handler to allow or reject connection if
    // unauthorized.
    // This check is potentially redundant, however it is better to keep it
    // in case the option object gets modified somewhere.
    if (options.rejectUnauthorized !== false) {
      this.destroy(verifyError);
      return;
    }
    debug('client emit secureConnect. rejectUnauthorized: %s, ' +
          'authorizationError: %s', options.rejectUnauthorized,
          this.authorizationError);
  } else {
    this.authorized = true;
    debug('client emit secureConnect. authorized:', this.authorized);
  }
  this.secureConnecting = false;
  this._handle?.approve();
  this.emit('secureConnect');

  this[kIsVerified] = true;
  const session = this[kPendingSession];
  this[kPendingSession] = null;
  if (session)
    this.emit('session', session);

  this.removeListener('end', onConnectEnd);
}

function onConnectEnd(this: TLSSocket): void {
  // NOTE: This logic is shared with _http_client.js
  if (!this._hadError) {
    const options = this[kConnectOptions]!;
    this._hadError = true;
    const error: Error & Pick<NetConnectOptions, 'path' | 'host' | 'port' | 'localAddress'> =
      new ConnResetException('Client network socket disconnected ' +
                             'before secure TLS connection was ' +
                             'established');
    error.path = options.path;
    error.host = options.host;
    error.port = options.port;
    error.localAddress = (options as NetConnectOptions).localAddress;
    this.destroy(error);
  }
}

// Arguments: [port,] [host,] [options,] [cb]
function connect(...args: unknown[]): TLSSocket {
  const { 0: given, 1: cb } = normalizeConnectArgs(args);
  const allowUnauthorized = getAllowUnauthorized();

  const options: ConnectionOptions = {
    rejectUnauthorized: !allowUnauthorized,
    ciphers: tls.DEFAULT_CIPHERS,
    checkServerIdentity: tls.checkServerIdentity,
    minDHSize: 1024,
    ...given,
  };

  if (!options.keepAlive)
    options.singleUse = true;

  validateFunction(options.checkServerIdentity, 'options.checkServerIdentity');
  validateNumber(options.minDHSize, 'options.minDHSize', 1);

  const context = options.secureContext || tls.createSecureContext(options);

  if (options.servername && net.isIP(options.servername)) {
    throw new ERR_INVALID_ARG_VALUE(
      'options.servername',
      options.servername,
      'Setting the TLS ServerName to an IP address is not permitted.',
    );
  }

  options.session = getSessionForReuse(options.session, options);

  const tlssock = new TLSSocket(options.socket, {
    allowHalfOpen: options.allowHalfOpen,
    pipe: !!options.path,
    secureContext: context,
    isServer: false,
    requestCert: true,
    rejectUnauthorized: options.rejectUnauthorized !== false,
    session: options.session,
    ALPNProtocols: options.ALPNProtocols,
    requestOCSP: options.requestOCSP,
    enableTrace: options.enableTrace,
    pskCallback: options.pskCallback,
    highWaterMark: options.highWaterMark,
    onread: options.onread,
    signal: options.signal,
    noDelay: options.noDelay,
    keepAlive: options.keepAlive,
    keepAliveInitialDelay: options.keepAliveInitialDelay,
  });

  // rejectUnauthorized property can be explicitly defined as `undefined`
  // causing the assignment to default value (`true`) fail. Before assigning
  // it to the tlssock connection options, explicitly check if it is false
  // and update rejectUnauthorized property. The property gets used by TLSSocket
  // connection handler to allow or reject connection if unauthorized
  options.rejectUnauthorized = options.rejectUnauthorized !== false;

  tlssock[kConnectOptions] = options;

  if (cb)
    tlssock.once('secureConnect', cb);

  if (options.session)
    tlssock.setSession(options.session);

  if (options.servername)
    tlssock.setServername(options.servername);

  if (!options.socket) {
    // If user provided the socket, it's their responsibility to manage its
    // connectivity. If we created one internally, we connect it.
    if (options.timeout) {
      tlssock.setTimeout(options.timeout);
    }

    tlssock.connect(options, tlssock._start);
  }

  tlssock._releaseControl();

  if (options.socket)
    tlssock._start();

  tlssock.on('secure', onConnectSecure);
  tlssock.prependListener('end', onConnectEnd);

  return tlssock;
}

function getCiphers(): string[] {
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


/** Those that the host has: none. */
function getCertificateCompressionAlgorithms(): string[] {
  return [];
}

// A program can import it by name, so its value is needed now. Read here and not before, to leave
// the thread that loads it its time.
const rootCertificates = getCACertificates('bundled');

const tls = {
  CLIENT_RENEG_LIMIT,
  CLIENT_RENEG_WINDOW,
  DEFAULT_CIPHERS,
  DEFAULT_ECDH_CURVE,
  DEFAULT_MIN_VERSION,
  DEFAULT_MAX_VERSION,
  get rootCertificates(): readonly string[] {
    return rootCertificates;
  },
  SecureContext,
  TLSSocket,
  Server,
  createSecureContext,
  createServer,
  connect,
  convertALPNProtocols,
  getCiphers,
  getCertificateCompressionAlgorithms,
  getCACertificates,
  setDefaultCACertificates,
  checkServerIdentity,
};
ObjectDefineProperty(tls, 'rootCertificates', { __proto__: null, configurable: false });
bindTls(tls);

export {
  checkServerIdentity,
  connect,
  convertALPNProtocols,
  createSecureContext,
  createServer,
  getCACertificates,
  getCertificateCompressionAlgorithms,
  getCiphers,
  rootCertificates,
  setDefaultCACertificates,
  SecureContext,
  Server,
  TLSSocket,
  Server as TlsServerClass,
  TLSSocket as TLSSocketClass,
  tls as 'module.exports',
};
export default tls;
