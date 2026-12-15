// Re-export of Node's `_http_server`. The implementation is `internal/http`.
import {
  Server,
  ServerResponse,
  STATUS_CODES,
  kConnectionsCheckingInterval,
} from 'node:internal/http';

const mod = { Server, ServerResponse, STATUS_CODES, kConnectionsCheckingInterval };
export default mod;
export {
  mod as 'module.exports',
  Server,
  ServerResponse,
  STATUS_CODES,
  kConnectionsCheckingInterval,
};
