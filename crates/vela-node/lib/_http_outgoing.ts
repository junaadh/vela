// Re-export shim for Node's `_http_outgoing`.
import { OutgoingMessage, validateHeaderName, validateHeaderValue } from 'node:http';
const mod = { OutgoingMessage, validateHeaderName, validateHeaderValue };
export default mod;
export { mod as 'module.exports', OutgoingMessage, validateHeaderName, validateHeaderValue };
