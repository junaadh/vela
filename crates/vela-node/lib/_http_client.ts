// Re-export shim for Node's `_http_client`.
import { ClientRequest } from 'node:http';
const mod = { ClientRequest };
export default mod;
export { mod as 'module.exports', ClientRequest };
