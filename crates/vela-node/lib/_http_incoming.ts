// Re-export shim for Node's `_http_incoming`.
import { IncomingMessage } from 'node:http';
const mod = { IncomingMessage };
export default mod;
export { mod as 'module.exports', IncomingMessage };
