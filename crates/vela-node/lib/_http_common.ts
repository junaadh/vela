// Re-export shim for Node's `_http_common`.
import { METHODS, _checkIsHttpToken, _checkInvalidHeaderChar } from 'node:http';
const CRLF = '\r\n';
const mod = { CRLF, METHODS, _checkIsHttpToken, _checkInvalidHeaderChar };
export default mod;
export { mod as 'module.exports', CRLF, METHODS, _checkIsHttpToken, _checkInvalidHeaderChar };
