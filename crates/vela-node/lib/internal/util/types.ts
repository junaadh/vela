// Ported from Node.js v26.12.1, lib/internal/util/types.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports` (each member by name, and the object as the default).

const {
  ArrayBufferIsView,
  ObjectDefineProperties,
  TypedArrayPrototypeGetSymbolToStringTag,
} = primordials;

/** A test of a value's kind, as `util.types` has them. */
export type TypeCheck = (value: unknown) => boolean;

/** A KeyObject's or CryptoKey's native key handle. */
interface KeyHandle {
  equals(other: KeyHandle | undefined): boolean;
}

/** What `internal/crypto/keys` gives when it loads. */
export interface CryptoKeys {
  isKeyObject(obj: unknown): boolean;
  isCryptoKey(obj: unknown): boolean;
  getKeyObjectHandle(key: object): KeyHandle;
  getKeyObjectType(key: object): string;
  getCryptoKeyHandle(key: object): KeyHandle;
  getCryptoKeyType(key: object): string;
  getCryptoKeyExtractable(key: object): boolean;
  getCryptoKeyAlgorithm(key: object): unknown;
  getCryptoKeyUsagesMask(key: object): number;
  getCryptoKeySecondaryHandle(key: object): KeyHandle | undefined;
  getCryptoKeySeedData(key: object): unknown;
}

function isDataView(value: unknown): value is DataView {
  return ArrayBufferIsView(value) && TypedArrayPrototypeGetSymbolToStringTag(value) === undefined;
}

function isTypedArray(value: unknown): value is TypedArray {
  return TypedArrayPrototypeGetSymbolToStringTag(value) !== undefined;
}

function isUint8Array(value: unknown): value is Uint8Array {
  return TypedArrayPrototypeGetSymbolToStringTag(value) === 'Uint8Array';
}

function isUint8ClampedArray(value: unknown): value is Uint8ClampedArray {
  return TypedArrayPrototypeGetSymbolToStringTag(value) === 'Uint8ClampedArray';
}

function isUint16Array(value: unknown): value is Uint16Array {
  return TypedArrayPrototypeGetSymbolToStringTag(value) === 'Uint16Array';
}

function isUint32Array(value: unknown): value is Uint32Array {
  return TypedArrayPrototypeGetSymbolToStringTag(value) === 'Uint32Array';
}

function isInt8Array(value: unknown): value is Int8Array {
  return TypedArrayPrototypeGetSymbolToStringTag(value) === 'Int8Array';
}

function isInt16Array(value: unknown): value is Int16Array {
  return TypedArrayPrototypeGetSymbolToStringTag(value) === 'Int16Array';
}

function isInt32Array(value: unknown): value is Int32Array {
  return TypedArrayPrototypeGetSymbolToStringTag(value) === 'Int32Array';
}

function isFloat16Array(value: unknown): value is Float16Array {
  return TypedArrayPrototypeGetSymbolToStringTag(value) === 'Float16Array';
}

function isFloat32Array(value: unknown): value is Float32Array {
  return TypedArrayPrototypeGetSymbolToStringTag(value) === 'Float32Array';
}

function isFloat64Array(value: unknown): value is Float64Array {
  return TypedArrayPrototypeGetSymbolToStringTag(value) === 'Float64Array';
}

function isBigInt64Array(value: unknown): value is BigInt64Array {
  return TypedArrayPrototypeGetSymbolToStringTag(value) === 'BigInt64Array';
}

function isBigUint64Array(value: unknown): value is BigUint64Array {
  return TypedArrayPrototypeGetSymbolToStringTag(value) === 'BigUint64Array';
}

const binding = internalBinding('types');
const {
  isExternal,
  isDate,
  isArgumentsObject,
  isBigIntObject,
  isBooleanObject,
  isNumberObject,
  isStringObject,
  isSymbolObject,
  isNativeError,
  isRegExp,
  isAsyncFunction,
  isGeneratorFunction,
  isGeneratorObject,
  isPromise,
  isMap,
  isSet,
  isMapIterator,
  isSetIterator,
  isWeakMap,
  isWeakSet,
  isWeakRef,
  isFinalizationRegistry,
  isArrayBuffer,
  isSharedArrayBuffer,
  isProxy,
  isModuleNamespaceObject,
  isAnyArrayBuffer,
  isBoxedPrimitive,
} = binding;

const isArrayBufferView: (value: unknown) => value is ArrayBufferView = ArrayBufferIsView;

// Vela: Node loads `internal/crypto/keys` to ask it. Before it is loaded there is no key.
let cryptoKeys: CryptoKeys | undefined;
export function setCryptoKeys(keys: CryptoKeys): void {
  cryptoKeys = keys;
}
export function loadedCryptoKeys(): CryptoKeys | undefined {
  return cryptoKeys;
}

function isKeyObject(obj: unknown): boolean {
  if (!process.versions.openssl) {
    return false;
  }

  return cryptoKeys !== undefined && cryptoKeys.isKeyObject(obj);
}

function isCryptoKey(obj: unknown): boolean {
  if (!process.versions.openssl) {
    return false;
  }

  return cryptoKeys !== undefined && cryptoKeys.isCryptoKey(obj);
}

/** `util.types`: Node's `module.exports` of this module. */
export interface UtilTypes {
  [name: string]: TypeCheck;
}

// Vela: Node spreads `internalBinding('types')` into `module.exports`; the binding's
// members are written out here, in the order V8's binding has them (its `isDataView`
// is replaced, in place, by the one above).
const types: UtilTypes = {
  isExternal,
  isDate,
  isArgumentsObject,
  isBigIntObject,
  isBooleanObject,
  isNumberObject,
  isStringObject,
  isSymbolObject,
  isNativeError,
  isRegExp,
  isAsyncFunction,
  isGeneratorFunction,
  isGeneratorObject,
  isPromise,
  isMap,
  isSet,
  isMapIterator,
  isSetIterator,
  isWeakMap,
  isWeakSet,
  isWeakRef,
  isFinalizationRegistry,
  isArrayBuffer,
  isDataView,
  isSharedArrayBuffer,
  isProxy,
  isModuleNamespaceObject,
  isAnyArrayBuffer,
  isBoxedPrimitive,
  isArrayBufferView,
  isTypedArray,
  isUint8Array,
  isUint8ClampedArray,
  isUint16Array,
  isUint32Array,
  isInt8Array,
  isInt16Array,
  isInt32Array,
  isFloat16Array,
  isFloat32Array,
  isFloat64Array,
  isBigInt64Array,
  isBigUint64Array,
};

ObjectDefineProperties(types, {
  isKeyObject: {
    __proto__: null,
    configurable: false,
    enumerable: true,
    value: isKeyObject,
  },
  isCryptoKey: {
    __proto__: null,
    configurable: false,
    enumerable: true,
    value: isCryptoKey,
  },
});

export default types;
export {
  types as 'module.exports',
  isExternal,
  isDate,
  isArgumentsObject,
  isBigIntObject,
  isBooleanObject,
  isNumberObject,
  isStringObject,
  isSymbolObject,
  isNativeError,
  isRegExp,
  isAsyncFunction,
  isGeneratorFunction,
  isGeneratorObject,
  isPromise,
  isMap,
  isSet,
  isMapIterator,
  isSetIterator,
  isWeakMap,
  isWeakSet,
  isWeakRef,
  isFinalizationRegistry,
  isArrayBuffer,
  isDataView,
  isSharedArrayBuffer,
  isProxy,
  isModuleNamespaceObject,
  isAnyArrayBuffer,
  isBoxedPrimitive,
  isArrayBufferView,
  isTypedArray,
  isUint8Array,
  isUint8ClampedArray,
  isUint16Array,
  isUint32Array,
  isInt8Array,
  isInt16Array,
  isInt32Array,
  isFloat16Array,
  isFloat32Array,
  isFloat64Array,
  isBigInt64Array,
  isBigUint64Array,
  isKeyObject,
  isCryptoKey,
};
