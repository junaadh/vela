// Ported from Node.js v26.12.1, lib/http.js (MIT: see crates/vela-node/LICENSE).
// The public module is the re-export. Messages, the agent, and the parser live in
// `internal/http`, which `_http_*` also re-exports under Node's file names.

export {
  Agent,
  HttpAgentClass,
  ClientRequest,
  IncomingMessage,
  METHODS,
  OutgoingMessage,
  Server,
  ServerResponse,
  STATUS_CODES,
  createServer,
  get,
  globalAgent,
  isValidHeaderName,
  isValidHeaderValue,
  maxHeaderSize,
  request,
  validateHeaderName,
  validateHeaderValue,
  _checkIsHttpToken,
  _checkInvalidHeaderChar,
  _connectionListener,
  type AgentOptions,
  type RequestOptions,
  type HttpServerOptions,
} from 'node:internal/http';

import http from 'node:internal/http';

export default http;
export { http as 'module.exports' };
