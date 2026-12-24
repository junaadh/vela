// Ported from Node.js v26.12.1, lib/internal/webstreams/queuingstrategies.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.
// Streams are not transferred between threads yet.

const {
  ObjectDefineProperties,
  ObjectDefineProperty,
  SymbolToStringTag,
} = primordials;

import { codes } from 'node:internal/errors';
import { customInspectSymbol as kInspect, kEnumerableProperty } from 'node:internal/util';
import type { InspectOptionsStylized } from 'node:internal/util/inspect';
import { customInspect, getNonWritablePropertyDescriptor } from 'node:internal/webstreams/util';
import { validateObject } from 'node:internal/validators';

const {
  ERR_MISSING_OPTION,
} = codes;

interface StrategyState {
  highWaterMark: number;
}

export interface QueuingStrategyInit {
  highWaterMark: number;
}

const nameDescriptor = { __proto__: null, value: 'size' };
const byteSizeFunction = ObjectDefineProperty(
  (chunk: ArrayBufferView): number => chunk.byteLength,
  'name',
  nameDescriptor,
);
const countSizeFunction = ObjectDefineProperty((): number => 1, 'name', nameDescriptor);

export class ByteLengthQueuingStrategy {
  #state: StrategyState;
  #byteSizeFunction = byteSizeFunction;

  constructor(init: QueuingStrategyInit) {
    validateObject(init, 'init');
    if (init.highWaterMark === undefined)
      throw new ERR_MISSING_OPTION('init.highWaterMark');

    // The highWaterMark value is not checked until the strategy
    // is actually used, per the spec.
    this.#state = {
      highWaterMark: +init.highWaterMark,
    };
  }

  get highWaterMark(): number {
    return this.#state.highWaterMark;
  }

  get size(): (chunk: ArrayBufferView) => number {
    return this.#byteSizeFunction;
  }

  [kInspect](depth: number, options: InspectOptionsStylized): string | undefined {
    return customInspect(depth, options, 'ByteLengthQueuingStrategy', {
      highWaterMark: this.highWaterMark,
    });
  }
}

ObjectDefineProperties(ByteLengthQueuingStrategy.prototype, {
  highWaterMark: kEnumerableProperty,
  size: kEnumerableProperty,
  [SymbolToStringTag]: getNonWritablePropertyDescriptor(ByteLengthQueuingStrategy.name),
});

export class CountQueuingStrategy {
  #state: StrategyState;
  #countSizeFunction = countSizeFunction;

  constructor(init: QueuingStrategyInit) {
    validateObject(init, 'init');
    if (init.highWaterMark === undefined)
      throw new ERR_MISSING_OPTION('init.highWaterMark');

    // The highWaterMark value is not checked until the strategy
    // is actually used, per the spec.
    this.#state = {
      highWaterMark: +init.highWaterMark,
    };
  }

  get highWaterMark(): number {
    return this.#state.highWaterMark;
  }

  get size(): () => number {
    return this.#countSizeFunction;
  }

  [kInspect](depth: number, options: InspectOptionsStylized): string | undefined {
    return customInspect(depth, options, 'CountQueuingStrategy', {
      highWaterMark: this.highWaterMark,
    });
  }
}

ObjectDefineProperties(CountQueuingStrategy.prototype, {
  highWaterMark: kEnumerableProperty,
  size: kEnumerableProperty,
  [SymbolToStringTag]: getNonWritablePropertyDescriptor(CountQueuingStrategy.name),
});

const queuingStrategies = {
  ByteLengthQueuingStrategy,
  CountQueuingStrategy,
};

export { queuingStrategies as 'module.exports' };
export default queuingStrategies;
