// Re-export of Node's `_http_client`. The implementation is `internal/http`.
import { ClientRequest } from 'node:internal/http';

const mod = { ClientRequest };
export default mod;
export { mod as 'module.exports', ClientRequest };
