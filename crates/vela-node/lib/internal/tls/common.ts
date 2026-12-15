// Ported from Node.js v26.12.1, lib/internal/tls/common.js (MIT: see crates/vela-node/LICENSE).
// `translatePeerCertificate` is the part the suite requires. Issuer and subject
// strings are left as the caller supplied them.

const {
  ObjectCreate,
  ObjectKeys,
  StringPrototypeSlice,
  StringPrototypeSplit,
} = primordials;

function parseInfoAccess(input: string): Record<string, string[]> {
  const out: Record<string, string[]> = ObjectCreate(null);
  const lines = StringPrototypeSplit(input, '\n');
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (line === '') continue;
    const colon = line.indexOf(':');
    if (colon < 0) continue;
    const key = StringPrototypeSlice(line, 0, colon);
    const value = StringPrototypeSlice(line, colon + 1);
    const existing = out[key];
    if (existing === undefined) {
      out[key] = [value];
    } else {
      existing.push(value);
    }
  }
  return out;
}

function translatePeerCertificate(c: unknown): unknown {
  if (!c) return null;
  if (typeof c !== 'object') return c;
  const input = c as Record<string, unknown>;
  const out: Record<string, unknown> = {};
  const keys = ObjectKeys(input);
  for (let i = 0; i < keys.length; i++) {
    out[keys[i]] = input[keys[i]];
  }
  if (Object.hasOwn(input, 'issuerCertificate')) {
    const issuer = input.issuerCertificate;
    if (issuer == null || issuer === '') {
      out.issuerCertificate = null;
    } else if (issuer === input) {
      out.issuerCertificate = input;
    } else {
      out.issuerCertificate = translatePeerCertificate(issuer);
    }
  }
  if (Object.hasOwn(input, 'infoAccess')) {
    const info = input.infoAccess;
    if (info == null) {
      out.infoAccess = null;
    } else if (info === '') {
      out.infoAccess = ObjectCreate(null);
    } else if (typeof info === 'string') {
      out.infoAccess = parseInfoAccess(info);
    }
  }
  return out;
}

const common = { translatePeerCertificate };

export { translatePeerCertificate, common as 'module.exports' };
export default common;
