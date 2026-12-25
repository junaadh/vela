// Ported from Node.js v26.12.1, lib/tls.js (MIT: see crates/vela-node/LICENSE): the
// checks of a server's name and of ALPN protocol lists.

import { Buffer } from 'node:buffer';
import { codes } from 'node:internal/errors';
import { isArrayBufferView, isUint8Array } from 'node:internal/util/types';
import { domainToASCII } from 'node:internal/url';
import cares from 'vela:node/cares_wrap';
import net from 'node:net';

const {
  Array,
  ArrayIsArray,
  ArrayPrototypeForEach,
  ArrayPrototypeIncludes,
  ArrayPrototypeJoin,
  ArrayPrototypePush,
  ArrayPrototypeReduce,
  ArrayPrototypeSome,
  JSONParse,
  RegExpPrototypeExec,
  RegExpPrototypeSymbolReplace,
  StringFromCharCode,
  StringPrototypeCharCodeAt,
  StringPrototypeEndsWith,
  StringPrototypeIncludes,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeStartsWith,
  StringPrototypeSubstring,
} = primordials;

const {
  ERR_INVALID_ARG_VALUE,
  ERR_OUT_OF_RANGE,
  ERR_TLS_CERT_ALTNAME_FORMAT,
  ERR_TLS_CERT_ALTNAME_INVALID,
} = codes;

/** What `checkServerIdentity` reads of a certificate. */
interface PeerCertificate {
  subject?: { CN?: string | string[] };
  subjectaltname?: string;
}

/** The wire form of ALPN protocols: each name after its length. */
function convertProtocols(protocols: readonly string[]): Buffer {
  const lens = new Array<number>(protocols.length);
  const buff = Buffer.allocUnsafe(ArrayPrototypeReduce(protocols, (p: number, c: string, i: number) => {
    const len = Buffer.byteLength(c);
    if (len === 0) {
      throw new ERR_INVALID_ARG_VALUE(`protocols[${i}]`, c, 'must be a non-empty string');
    }
    if (len > 255) {
      throw new ERR_OUT_OF_RANGE('The byte length of the protocol at index ' +
        `${i} exceeds the maximum length.`, '<= 255', len, true);
    }
    lens[i] = len;
    return p + 1 + len;
  }, 0) as number);

  let offset = 0;
  for (let i = 0, c = protocols.length; i < c; i++) {
    buff[offset++] = lens[i];
    buff.write(protocols[i], offset);
    offset += lens[i];
  }

  return buff;
}

function validateALPNBuffer(buffer: Buffer): void {
  let offset = 0;
  while (offset < buffer.length) {
    const len = buffer[offset];
    if (len === 0) {
      throw new ERR_INVALID_ARG_VALUE('ALPNProtocols', buffer, 'must not contain zero-length protocol');
    }
    if (offset + 1 + len > buffer.length) {
      throw new ERR_INVALID_ARG_VALUE('ALPNProtocols', buffer, 'contains truncated protocol');
    }
    offset += 1 + len;
  }
}

function convertALPNProtocols(protocols: unknown, out: { ALPNProtocols?: unknown }): void {
  // If protocols is Array - translate it into buffer
  if (ArrayIsArray(protocols)) {
    out.ALPNProtocols = convertProtocols(protocols as string[]);
  } else if (isUint8Array(protocols)) {
    // Copy new buffer not to be modified by user.
    const buf = Buffer.from(protocols);
    validateALPNBuffer(buf);
    out.ALPNProtocols = buf;
  } else if (isArrayBufferView(protocols)) {
    const buf = Buffer.from(protocols.buffer.slice(
      protocols.byteOffset,
      protocols.byteOffset + protocols.byteLength,
    ));
    validateALPNBuffer(buf);
    out.ALPNProtocols = buf;
  }
}

function unfqdn(host: string): string {
  return RegExpPrototypeSymbolReplace(/[.]$/, host, '');
}

// String#toLowerCase() is locale-sensitive so we use
// a conservative version that only lowercases A-Z.
function toLowerCase(c: string): string {
  return StringFromCharCode(32 + StringPrototypeCharCodeAt(c, 0));
}

function splitHost(host: string): string[] {
  return StringPrototypeSplit(RegExpPrototypeSymbolReplace(/[A-Z]/g, unfqdn(host), toLowerCase), '.');
}

function check(hostParts: string[], pattern: string, wildcards: boolean): boolean {
  // Empty strings, null, undefined, etc. never match.
  if (!pattern) return false;

  const patternParts = splitHost(pattern);

  if (hostParts.length !== patternParts.length) return false;

  // Pattern has empty components, e.g. "bad..example.com".
  if (ArrayPrototypeIncludes(patternParts, '')) return false;

  // RFC 6125 allows IDNA U-labels (Unicode) in names but we have no good way to
  // detect their encoding or normalize them so we simply reject them. Control
  // characters and blanks are rejected as well.
  const isBad = (s: string): boolean => RegExpPrototypeExec(/[^\x21-\x7F]/u, s) !== null;
  if (ArrayPrototypeSome(patternParts, isBad)) return false;

  // Check host parts from right to left first.
  for (let i = hostParts.length - 1; i > 0; i -= 1) {
    if (hostParts[i] !== patternParts[i]) return false;
  }

  const hostSubdomain = hostParts[0];
  const patternSubdomain = patternParts[0];
  const patternSubdomainParts = StringPrototypeSplit(patternSubdomain, '*', 3);

  // Short-circuit when the subdomain does not contain a wildcard. RFC 6125 does
  // not allow wildcard substitution for components containing IDNA A-labels
  // (Punycode) so match those verbatim.
  if (patternSubdomainParts.length === 1 || StringPrototypeIncludes(patternSubdomain, 'xn--')) {
    return hostSubdomain === patternSubdomain;
  }

  if (!wildcards) return false;

  // More than one wildcard is always wrong.
  if (patternSubdomainParts.length > 2) return false;

  // *.tld wildcards are not allowed.
  if (patternParts.length <= 2) return false;

  const prefix = patternSubdomainParts[0];
  const suffix = patternSubdomainParts[1];

  if (prefix.length + suffix.length > hostSubdomain.length) return false;
  if (!StringPrototypeStartsWith(hostSubdomain, prefix)) return false;
  return StringPrototypeEndsWith(hostSubdomain, suffix);
}

// Any valid JSON string literal. This MUST match the JSON specification
// (ECMA-404 / RFC8259) exactly.
const jsonStringPattern = /^"(?:[^"\\\x00-\x1f]|\\(?:["\\/bfnrt]|u[0-9a-fA-F]{4}))*"/;

function splitEscapedAltNames(altNames: string): string[] {
  const result: string[] = [];
  let currentToken = '';
  let offset = 0;
  while (offset !== altNames.length) {
    const nextSep = StringPrototypeIndexOf(altNames, ',', offset);
    const nextQuote = StringPrototypeIndexOf(altNames, '"', offset);
    if (nextQuote !== -1 && (nextSep === -1 || nextQuote < nextSep)) {
      // There is a quote character and there is no separator before the quote.
      currentToken += StringPrototypeSubstring(altNames, offset, nextQuote);
      const match = RegExpPrototypeExec(jsonStringPattern, StringPrototypeSubstring(altNames, nextQuote));
      if (!match) {
        throw new ERR_TLS_CERT_ALTNAME_FORMAT();
      }
      currentToken += JSONParse(match[0]) as string;
      offset = nextQuote + match[0].length;
    } else if (nextSep !== -1) {
      // There is a separator and no quote before it.
      currentToken += StringPrototypeSubstring(altNames, offset, nextSep);
      ArrayPrototypePush(result, currentToken);
      currentToken = '';
      offset = nextSep + 2;
    } else {
      currentToken += StringPrototypeSubstring(altNames, offset);
      offset = altNames.length;
    }
  }
  ArrayPrototypePush(result, currentToken);
  return result;
}

function checkServerIdentity(hostname: string, cert: PeerCertificate): Error | undefined {
  const subject = cert.subject;
  const altNames = cert.subjectaltname;
  const dnsNames: string[] = [];
  const ips: (string | undefined)[] = [];

  hostname = '' + hostname;
  const hostnameASCII = domainToASCII(hostname);

  // Remove trailing dots for error messages and matching.
  hostname = unfqdn(hostname);
  const hostnameASCIIWithoutFQDN = unfqdn(hostnameASCII);
  const hostnameIsIP = net.isIP(hostname);
  const hostnameASCIIIsIP = net.isIP(hostnameASCIIWithoutFQDN);

  if (altNames) {
    const splitAltNames = StringPrototypeIncludes(altNames, '"') ?
      splitEscapedAltNames(altNames) :
      StringPrototypeSplit(altNames, ', ');
    ArrayPrototypeForEach(splitAltNames, (name: string) => {
      if (StringPrototypeStartsWith(name, 'DNS:')) {
        ArrayPrototypePush(dnsNames, StringPrototypeSlice(name, 4));
      } else if (StringPrototypeStartsWith(name, 'IP Address:')) {
        ArrayPrototypePush(ips, cares.canonicalizeIP(StringPrototypeSlice(name, 11)));
      }
    });
  }

  // Non-canonical IP address spellings can be interpreted differently by
  // domainToASCII() and the operating system resolver. Reject them instead of
  // validating a certificate against an address that may not be the peer.
  if (!hostnameIsIP && hostnameASCIIIsIP) {
    return new ERR_TLS_CERT_ALTNAME_INVALID('Host is a non-canonical IP address', hostname, cert);
  }

  let valid = false;
  let reason = 'Unknown reason';

  // An IP literal must not be IDNA-normalized: domainToASCII() returns '' for
  // an IPv6 literal, so IP hosts are matched against the original hostname.
  if (hostnameIsIP) {
    valid = ArrayPrototypeIncludes(ips, cares.canonicalizeIP(hostname));
    if (!valid) {
      reason = `IP: ${hostname} is not in the cert's list: ` + ArrayPrototypeJoin(ips, ', ');
    }
  } else if (dnsNames.length > 0 || subject?.CN) {
    const hostParts = splitHost(hostnameASCIIWithoutFQDN);
    const wildcard = (pattern: string): boolean => check(hostParts, pattern, true);

    if (dnsNames.length > 0) {
      valid = ArrayPrototypeSome(dnsNames, wildcard);
      if (!valid) reason = `Host: ${hostname}. is not in the cert's altnames: ${altNames}`;
    } else {
      // Match against Common Name only if no supported identifiers exist.
      const cn = subject!.CN!;

      if (ArrayIsArray(cn)) valid = ArrayPrototypeSome(cn as string[], wildcard);
      else valid = wildcard(cn as string);

      if (!valid) reason = `Host: ${hostname}. is not cert's CN: ${cn}`;
    }
  } else {
    reason = 'Cert does not contain a DNS name';
  }

  if (!valid) {
    return new ERR_TLS_CERT_ALTNAME_INVALID(reason, hostname, cert);
  }
}

export { checkServerIdentity, convertALPNProtocols };
