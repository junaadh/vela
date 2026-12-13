// LazyTransform is a special type of Transform stream that is lazily loaded.
// This is used for performance with bi-API-ship: when two APIs are available
// for the stream, one conventional and one non-conventional.

// Ported from Node.js v26.12.1, lib/internal/streams/lazy_transform.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectSetPrototypeOf,
} = primordials;

import Transform, {
  type Transform as TransformInstance,
  type TransformConstructor,
  type TransformOptions,
} from 'node:internal/streams/transform';

/** A `Transform` stream whose underlying `Transform` state is initialized on first access. */
export interface LazyTransform extends TransformInstance {
  _options?: TransformOptions;
}

export interface LazyTransformConstructor extends Omit<TransformConstructor, 'prototype'> {
  new (options?: TransformOptions): LazyTransform;
  (this: LazyTransform, options?: TransformOptions): void;
  readonly prototype: LazyTransform;
}

const LazyTransform: LazyTransformConstructor = function LazyTransform(
  this: LazyTransform,
  options?: TransformOptions,
): void {
  this._options = options;
} as LazyTransformConstructor;

ObjectSetPrototypeOf(LazyTransform.prototype, Transform.prototype);
ObjectSetPrototypeOf(LazyTransform, Transform);

function makeGetter(name: '_readableState' | '_writableState'): (this: LazyTransform) => unknown {
  return function(this: LazyTransform): unknown {
    Transform.call(this, this._options);
    this._writableState.decodeStrings = false;
    return this[name];
  };
}

function makeSetter(name: '_readableState' | '_writableState'): (this: LazyTransform, val: unknown) => void {
  return function(this: LazyTransform, val: unknown): void {
    ObjectDefineProperty(this, name, {
      __proto__: null,
      value: val,
      enumerable: true,
      configurable: true,
      writable: true,
    });
  };
}

ObjectDefineProperties(LazyTransform.prototype, {
  _readableState: {
    __proto__: null,
    get: makeGetter('_readableState'),
    set: makeSetter('_readableState'),
    configurable: true,
    enumerable: true,
  },
  _writableState: {
    __proto__: null,
    get: makeGetter('_writableState'),
    set: makeSetter('_writableState'),
    configurable: true,
    enumerable: true,
  },
});

export default LazyTransform;
export { LazyTransform };
