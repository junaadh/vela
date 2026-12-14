// Re-export shim for Node's `_http_agent`.
import { Agent, globalAgent } from 'node:http';
const mod = { Agent, globalAgent };
export default mod;
export { mod as 'module.exports', Agent, globalAgent };
