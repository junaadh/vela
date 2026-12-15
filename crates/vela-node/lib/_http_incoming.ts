// Re-export of Node's `_http_incoming`. The implementation is `internal/http`.
import { IncomingMessage } from 'node:internal/http';

const mod = { IncomingMessage };
export default mod;
export { mod as 'module.exports', IncomingMessage };
