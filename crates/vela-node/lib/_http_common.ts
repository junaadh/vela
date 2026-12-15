// Re-export of Node's `_http_common`. The implementation is `internal/http`.
import {
  METHODS,
  methods,
  HTTPParser,
  parsers,
  freeParser,
  _checkIsHttpToken,
  _checkInvalidHeaderChar,
} from 'node:internal/http';

const CRLF = '\r\n';
const mod = {
  CRLF,
  METHODS,
  methods,
  HTTPParser,
  parsers,
  freeParser,
  _checkIsHttpToken,
  _checkInvalidHeaderChar,
};

export default mod;
export {
  mod as 'module.exports',
  CRLF,
  METHODS,
  methods,
  HTTPParser,
  parsers,
  freeParser,
  _checkIsHttpToken,
  _checkInvalidHeaderChar,
};
