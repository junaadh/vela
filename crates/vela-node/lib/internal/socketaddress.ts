// Ported from Node.js v26.12.1, lib/internal/socketaddress.js and what it uses of
// src/node_sockaddr.cc (MIT: see crates/vela-node/LICENSE). An address is not transferred to
// workers yet, so the transfer hooks are left out.

import { isIP } from 'node:internal/net';
import { codes } from 'node:internal/errors';
import { customInspectSymbol as kInspect, kEmptyObject } from 'node:internal/util';
import { inspect, type InspectOptions } from 'node:internal/util/inspect';
import { URLParse } from 'node:internal/url';
import {
  validateObject,
  validatePort,
  validateString,
  validateUint32,
} from 'node:internal/validators';

const { StringPrototypeSlice, StringPrototypeToLowerCase, Number } = primordials;

const { ERR_INVALID_ADDRESS, ERR_INVALID_ARG_VALUE } = codes;

interface SocketAddressOptions {
  address?: string;
  family?: string;
  port?: number;
  flowlabel?: number;
}

type Detail = Required<SocketAddressOptions>;

class SocketAddress {
  #detail: Detail;

  static isSocketAddress(value: unknown): value is SocketAddress {
    return typeof value === 'object' && value !== null && #detail in value;
  }

  constructor(options: SocketAddressOptions = kEmptyObject) {
    validateObject(options, 'options');
    let { family = 'ipv4' } = options;
    const {
      address = (family === 'ipv4' ? '127.0.0.1' : '::'),
      port = 0,
      flowlabel = 0,
    } = options;

    if (typeof family?.toLowerCase === 'function')
      family = StringPrototypeToLowerCase(family);
    if (family !== 'ipv4' && family !== 'ipv6')
      throw new ERR_INVALID_ARG_VALUE('options.family', options.family);

    validateString(address, 'options.address');
    validatePort(port, 'options.port');
    validateUint32(flowlabel, 'options.flowlabel', false);

    if (isIP(address) !== (family === 'ipv4' ? 4 : 6)) throw new ERR_INVALID_ADDRESS();
    this.#detail = { address, port: port | 0, family, flowlabel: flowlabel | 0 };
  }

  get address(): string {
    return this.#detail.address;
  }

  get port(): number {
    return this.#detail.port;
  }

  get family(): string {
    return this.#detail.family;
  }

  get flowlabel(): number {
    return this.#detail.flowlabel;
  }

  [kInspect](depth: number, options: InspectOptions): unknown {
    if (depth < 0)
      return this;

    const opts = {
      ...options,
      depth: options.depth == null ? null : options.depth - 1,
    };

    return `SocketAddress ${inspect(this.toJSON(), opts)}`;
  }

  toJSON(): Detail {
    return {
      address: this.address,
      port: this.port,
      family: this.family,
      flowlabel: this.flowlabel,
    };
  }

  /**
   * Parse an "${ip}:${port}" formatted string into a SocketAddress.
   * Returns undefined if the input cannot be successfully parsed.
   */
  static parse(input: string): SocketAddress | undefined {
    validateString(input, 'input');
    // While URL.parse is not expected to throw, there are several
    // other pieces here that do... the destucturing, the SocketAddress
    // constructor, etc. So we wrap this in a try/catch to be safe.
    try {
      const {
        hostname: address,
        port,
      } = URLParse(`http://${input}`)!;
      if (address[0] === '[' && address[address.length - 1] === ']') {
        return new SocketAddress({
          address: StringPrototypeSlice(address, 1, -1),
          port: Number(port) | 0,
          family: 'ipv6',
        });
      }
      return new SocketAddress({ address, port: Number(port) | 0 });
    } catch {
      // Ignore errors here. Return undefined if the input cannot
      // be successfully parsed or is not a proper socket address.
    }
  }
}

export { SocketAddress };
export type { SocketAddressOptions };
