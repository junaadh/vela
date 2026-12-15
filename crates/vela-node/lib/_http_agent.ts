// Re-export of Node's `_http_agent`. The implementation is `internal/http`.
import { Agent, globalAgent } from 'node:internal/http';

const mod = { Agent, globalAgent };
export default mod;
export { mod as 'module.exports', Agent, globalAgent };
