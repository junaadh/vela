// Ported from Node.js v26.12.1, lib/tls.js (MIT: see crates/vela-node/LICENSE).
// The public module is the re-export. Sockets and the rustls binding live in
// `internal/tls/wrap`.

export {
  CLIENT_RENEG_LIMIT,
  CLIENT_RENEG_WINDOW,
  DEFAULT_CIPHERS,
  DEFAULT_ECDH_CURVE,
  DEFAULT_MIN_VERSION,
  DEFAULT_MAX_VERSION,
  rootCertificates,
  SecureContext,
  TLSSocket,
  Server,
  TlsServerClass,
  TLSSocketClass,
  createSecureContext,
  createServer,
  connect,
  convertALPNProtocols,
  getCiphers,
  getCertificateCompressionAlgorithms,
  getCACertificates,
  setDefaultCACertificates,
  checkServerIdentity,
  type SecureContextOptions,
  type TLSSocketOptions,
} from 'node:internal/tls/wrap';
import tls from 'node:internal/tls/wrap';

export default tls;
export { tls as 'module.exports' };
