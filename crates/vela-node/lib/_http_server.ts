// Re-export shim for Node's `_http_server`.
import { Server, ServerResponse, STATUS_CODES } from 'node:http';
const mod = { Server, ServerResponse, STATUS_CODES };
export default mod;
export { mod as 'module.exports', Server, ServerResponse, STATUS_CODES };
