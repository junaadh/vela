// Re-export of Node's `_http_outgoing`. The implementation is `internal/http`.
import {
  OutgoingMessage,
  validateHeaderName,
  validateHeaderValue,
  kHighWaterMark,
} from 'node:internal/http';

const mod = { OutgoingMessage, validateHeaderName, validateHeaderValue, kHighWaterMark };
export default mod;
export {
  mod as 'module.exports',
  OutgoingMessage,
  validateHeaderName,
  validateHeaderValue,
  kHighWaterMark,
};
