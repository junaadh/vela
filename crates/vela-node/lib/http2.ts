// Ported from Node.js v26.12.1, lib/http2.js (MIT: see crates/vela-node/LICENSE).
// The public module is the re-export. Sessions, streams, and the compat request
// and response live in `internal/http2`, and the frames live in the Rust binding.

import {
  connect,
  constants,
  createServer,
  createSecureServer,
  getDefaultSettings,
  getPackedSettings,
  getUnpackedSettings,
  sensitiveHeaders,
  Http2Server,
  Http2SecureServer,
  Http2ServerRequest,
  Http2ServerResponse,
} from 'node:internal/http2/core';

const http2 = {
  connect,
  constants,
  createServer,
  createSecureServer,
  getDefaultSettings,
  getPackedSettings,
  getUnpackedSettings,
  sensitiveHeaders,
  Http2ServerRequest,
  Http2ServerResponse,
  Http2Server,
  Http2SecureServer,
};

export {
  connect,
  constants,
  createServer,
  createSecureServer,
  getDefaultSettings,
  getPackedSettings,
  getUnpackedSettings,
  sensitiveHeaders,
  Http2Server,
  Http2SecureServer,
  Http2ServerRequest,
  Http2ServerResponse,
};
export default http2;
export { http2 as 'module.exports' };
