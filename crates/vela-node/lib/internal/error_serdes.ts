// Ported from Node.js v26.12.1, lib/internal/error_serdes.js
// (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { inspect } from 'node:internal/util/inspect';
import { deserialize, serialize } from 'node:v8';

const {
  AggregateError,
  ArrayPrototypeForEach,
  Error,
  EvalError,
  FunctionPrototypeCall,
  ObjectAssign,
  ObjectCreate,
  ObjectDefineProperty,
  ObjectGetOwnPropertyDescriptor,
  ObjectGetOwnPropertyNames,
  ObjectGetPrototypeOf,
  ObjectKeys,
  ObjectPrototypeToString,
  RangeError,
  ReferenceError,
  SafeSet,
  StringFromCharCode,
  StringPrototypeSubstring,
  SymbolFor,
  SymbolToStringTag,
  SyntaxError,
  TypeError,
  URIError,
} = primordials;

const customInspectSymbol = inspect.custom;

const kSerializedError = 0;
const kSerializedObject = 1;
const kInspectedError = 2;
const kInspectedSymbol = 3;
const kCustomInspectedObject = 4;
const kCircularReference = 5;

const kSymbolStringLength = 'Symbol('.length;

const errors: Record<string, { prototype: object }> = {
  AggregateError,
  Error,
  EvalError,
  RangeError,
  ReferenceError,
  SyntaxError,
  TypeError,
  URIError,
};
const errorConstructorNames: Set<unknown> = new SafeSet<unknown>(ObjectKeys(errors));

type Descriptors = Record<string, PropertyDescriptor>;

function TryGetAllProperties(object: object | null, target: object | null, rememberSet: Set<unknown>): Descriptors {
  const all: Descriptors = ObjectCreate(null);
  if (object === null)
    return all;
  ObjectAssign(all, TryGetAllProperties(ObjectGetPrototypeOf(object), target, rememberSet));
  const keys = ObjectGetOwnPropertyNames(object);
  ArrayPrototypeForEach(keys, (key: string) => {
    let descriptor: PropertyDescriptor | undefined;
    try {
      descriptor = ObjectGetOwnPropertyDescriptor(object, key);
    } catch { return; }
    if (descriptor === undefined) return;
    const getter = descriptor.get;
    if (getter && key !== '__proto__') {
      try {
        descriptor.value = FunctionPrototypeCall(getter, target);
        delete descriptor.get;
        delete descriptor.set;
      } catch {
        // Continue regardless of error.
      }
    }
    if (key === 'cause') {
      descriptor.value = serializeError(descriptor.value, rememberSet);
      all[key] = descriptor;
    } else if ('value' in descriptor &&
            typeof descriptor.value !== 'function' && typeof descriptor.value !== 'symbol') {
      all[key] = descriptor;
    }
  });
  return all;
}

/** The names of the constructors of `object` and of what it inherits from. */
function GetConstructorNames(object: object): unknown[] {
  const names: unknown[] = [];

  for (let current: object | null = object;
    current !== null;
    current = ObjectGetPrototypeOf(current)) {
    const desc = ObjectGetOwnPropertyDescriptor(current, 'constructor');
    if (desc?.value) {
      ObjectDefineProperty(names, names.length, {
        __proto__: null,
        value: ObjectGetOwnPropertyDescriptor(desc.value, 'name')?.value, enumerable: true,
      });
    }
  }

  return names;
}

function serializeError(error: unknown, rememberSet: Set<unknown> = new SafeSet<unknown>()): Buffer {
  if (typeof error === 'symbol') {
    return Buffer.from(StringFromCharCode(kInspectedSymbol) + inspect(error), 'utf8');
  }

  try {
    if (typeof error === 'object' && error !== null &&
        ObjectPrototypeToString(error) === '[object Error]') {
      if (rememberSet.has(error)) {
        return Buffer.from([kCircularReference]);
      }
      rememberSet.add(error);

      const names = GetConstructorNames(error);
      for (let i = 0; i < names.length; i++) {
        const name = names[i];
        if (errorConstructorNames.has(name)) {
          const serialized = serialize({
            constructor: name,
            properties: TryGetAllProperties(error, error, rememberSet),
          });
          return Buffer.concat([Buffer.from([kSerializedError]), serialized]);
        }
      }
    }
  } catch {
    // Continue regardless of error.
  }
  try {
    if (error != null && customInspectSymbol in (error as object)) {
      return Buffer.from(StringFromCharCode(kCustomInspectedObject) + inspect(error), 'utf8');
    }
  } catch {
    // Continue regardless of error.
  }
  try {
    const serialized = serialize(error);
    return Buffer.concat([Buffer.from([kSerializedObject]), serialized]);
  } catch {
    // Continue regardless of error.
  }
  return Buffer.from(StringFromCharCode(kInspectedError) + inspect(error), 'utf8');
}

function fromBuffer(error: Uint8Array): Buffer {
  return Buffer.from(error.buffer, error.byteOffset + 1, error.byteLength - 1);
}

function deserializeError(error: Uint8Array): unknown {
  switch (error[0]) {
    case kSerializedError: {
      const { constructor, properties } =
        deserialize(error.subarray(1)) as { constructor: string; properties: PropertyDescriptorMap };
      const ctor = errors[constructor];
      ObjectDefineProperty(properties, SymbolToStringTag, {
        __proto__: null,
        value: { __proto__: null, value: 'Error', configurable: true },
        enumerable: true,
      });
      if ('cause' in properties && 'value' in properties.cause) {
        properties.cause.value = deserializeError(properties.cause.value);
      }
      return ObjectCreate(ctor.prototype, properties);
    }
    case kSerializedObject:
      return deserialize(error.subarray(1));
    case kInspectedError:
      return fromBuffer(error).toString('utf8');
    case kInspectedSymbol: {
      const buf = fromBuffer(error);
      return SymbolFor(StringPrototypeSubstring(buf.toString('utf8'), kSymbolStringLength, buf.length - 1));
    }
    case kCustomInspectedObject:
      return {
        __proto__: null,
        [customInspectSymbol]: () => fromBuffer(error).toString('utf8'),
      };
    case kCircularReference:
      return {
        __proto__: null,
        [customInspectSymbol]: () => '[Circular object]',
      };
  }
  throw new Error('This should not happen');
}

export { serializeError, deserializeError };
