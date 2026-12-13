// Ported from Node.js v26.12.1, lib/internal/url.js (MIT: see crates/vela-node/LICENSE).
// Vela's changes are types and ES module exports. So far `isURL`, which
// util/comparisons uses; the rest comes with node:url.

/** What `isURL` reads of a value. */
interface URLShape {
  readonly href?: unknown;
  readonly protocol?: unknown;
  readonly auth?: unknown;
  readonly path?: unknown;
}

/**
 * Checks if a value has the shape of a WHATWG URL object.
 *
 * Using a symbol or instanceof would not be able to recognize URL objects
 * coming from other implementations (e.g. in Electron), so instead we are
 * checking some well known properties for a lack of a better test.
 *
 * We use `href` and `protocol` as they are the only properties that are
 * easy to retrieve and calculate due to the lazy nature of the getters.
 *
 * We check for `auth` and `path` attribute to distinguish legacy url instance with
 * WHATWG URL instance.
 * @param {*} self
 * @returns {self is URL}
 */
function isURL(self: URLShape | null | undefined): boolean {
  return Boolean(self?.href && self.protocol && self.auth === undefined && self.path === undefined);
}

export type { URLShape };
export {
  isURL,
};
