// Re-export shim for Node's `_http_common`.
import { METHODS } from 'node:http';
const CRLF = '\r\n';
const mod = { CRLF, METHODS };
export default mod;
export { mod as 'module.exports', CRLF, METHODS };
