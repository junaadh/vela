// Ported from Node.js v26.12.1, lib/internal/per_context/domexception.js (MIT: see
// crates/vela-node/LICENSE). The code is Node's; Vela's changes are types and ES module
// exports. The structured clone hooks are here as Node has them, for their shape:
// `structuredClone` copies a DOMException itself, and the transfer mode is left out.

const {
  Error,
  ErrorPrototype,
  NumberIsFinite,
  NumberIsNaN,
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectPrototypeHasOwnProperty,
  ObjectSetPrototypeOf,
  RangeError,
  SafeMap,
  SafeSet,
  SafeWeakMap,
  Symbol,
  SymbolToStringTag,
  TypeError,
  Number,
} = primordials;

export const messaging_clone_symbol: unique symbol = Symbol('messaging_clone_symbol') as typeof messaging_clone_symbol;
// Vela: how structuredClone reaches a host object's own copying without loading
// its module: a key's copy, and a port's move.
export const messaging_copy_symbol: unique symbol = Symbol('messaging_copy_symbol') as typeof messaging_copy_symbol;
export const messaging_transfer_symbol: unique symbol =
  Symbol('messaging_transfer_symbol') as typeof messaging_transfer_symbol;
export const messaging_deserialize_symbol: unique symbol =
  Symbol('messaging_deserialize_symbol') as typeof messaging_deserialize_symbol;

/** What a DOMException keeps apart from the object: its message and name. */
interface DOMExceptionInternals {
  message: string;
  name: string;
}

/** The options a DOMException may be given in place of its name. */
interface DOMExceptionOptions {
  name?: unknown;
  cause?: unknown;
}

/** The options of a QuotaExceededError. */
interface QuotaExceededErrorOptions {
  __proto__?: null;
  quota?: number;
  requested?: number;
}

/** An error with Node's `code` and its own `toString`, as `throwInvalidThisError` makes. */
interface InvalidThisError extends Error {
  code?: string;
}

function throwInvalidThisError(Base: ErrorConstructor | TypeErrorConstructor, type: string): never {
  const err: InvalidThisError = new Base();
  const key = 'ERR_INVALID_THIS';
  ObjectDefineProperties(err, {
    message: {
      __proto__: null,
      value: `Value of "this" must be of ${type}`,
      enumerable: false,
      writable: true,
      configurable: true,
    },
    toString: {
      __proto__: null,
      value: function toString(this: Error): string {
        return `${this.name} [${key}]: ${this.message}`;
      },
      enumerable: false,
      writable: true,
      configurable: true,
    },
  });
  err.code = key;
  throw err;
}

const internalsMap: WeakMap<object, DOMExceptionInternals> = new SafeWeakMap();
const nameToCodeMap: Map<string, number> = new SafeMap();

// These were removed from the error names table.
// See https://github.com/heycam/webidl/pull/946.
const disusedNamesSet: Set<string> = new SafeSet<string>()
  .add('DOMStringSizeError')
  .add('NoDataAllowedError')
  .add('ValidationError');

// The DOMException WebIDL interface defines that:
// - ObjectGetPrototypeOf(DOMException) === Function.
// - ObjectGetPrototypeOf(DOMException.prototype) === Error.prototype.
// Thus, we can not simply use the pattern of `class DOMException extends Error` and call
// `super()` to construct an object. The `super` in `super()` call in the constructor will
// be resolved to `Function`, instead of `Error`. Use the trick of return overriding to
// create an object with the `[[ErrorData]]` internal slot.
// Ref: https://tc39.es/ecma262/multipage/ecmascript-language-expressions.html#sec-getsuperconstructor
class DOMException {
  declare stack?: string;
  declare cause?: unknown;

  constructor(message: unknown = '', options: unknown = 'Error') {
    // Invokes the Error constructor to create an object with the [[ErrorData]]
    // internal slot.
    // eslint-disable-next-line no-restricted-syntax
    // Use `new.target.prototype` to support DOMException subclasses.
    const self: DOMException = ObjectSetPrototypeOf(new Error(), new.target.prototype);

    if (options && typeof options === 'object') {
      const { name }: DOMExceptionOptions = options;
      internalsMap.set(self, {
        message: `${message}`,
        name: `${name}`,
      });

      if ('cause' in options) {
        ObjectDefineProperty(self, 'cause', {
          __proto__: null,
          value: options.cause,
          configurable: true,
          writable: true,
          enumerable: false,
        });
      }
    } else {
      internalsMap.set(self, {
        message: `${message}`,
        name: `${options}`,
      });
    }
    // Return the error object as the return overriding of the constructor.
    // eslint-disable-next-line no-constructor-return
    return self;
  }

  get name(): string {
    const internals = internalsMap.get(this);
    if (internals === undefined) {
      throwInvalidThisError(TypeError, 'DOMException');
    }
    return internals.name;
  }

  get message(): string {
    const internals = internalsMap.get(this);
    if (internals === undefined) {
      throwInvalidThisError(TypeError, 'DOMException');
    }
    return internals.message;
  }

  get code(): number {
    const internals = internalsMap.get(this);
    if (internals === undefined) {
      throwInvalidThisError(TypeError, 'DOMException');
    }

    if (disusedNamesSet.has(internals.name)) {
      return 0;
    }

    const code = nameToCodeMap.get(internals.name);
    return code === undefined ? 0 : code;
  }

  [messaging_clone_symbol](): { data: DOMExceptionData; deserializeInfo: string } {
    const internals = internalsMap.get(this);
    if (internals === undefined) {
      throwInvalidThisError(TypeError, 'DOMException');
    }
    const data: DOMExceptionData = { message: internals.message, name: internals.name, stack: this.stack };
    if (ObjectPrototypeHasOwnProperty(this, 'cause')) data.cause = this.cause;
    return { data, deserializeInfo: 'internal/per_context/domexception:DOMException' };
  }

  [messaging_deserialize_symbol](data: DOMExceptionData): void {
    internalsMap.set(this, { message: data.message, name: data.name });
    this.stack = data.stack;
    if (ObjectPrototypeHasOwnProperty(data, 'cause')) {
      ObjectDefineProperty(this, 'cause', {
        __proto__: null, value: data.cause, configurable: true, writable: true, enumerable: false,
      });
    }
  }
}

interface DOMExceptionData {
  message: string;
  name: string;
  stack: string | undefined;
  cause?: unknown;
}

const DOMExceptionPrototype = DOMException.prototype;
ObjectSetPrototypeOf(DOMExceptionPrototype, ErrorPrototype);
ObjectDefineProperties(DOMExceptionPrototype, {
  [SymbolToStringTag]: { __proto__: null, configurable: true, value: 'DOMException' },
  name: { __proto__: null, enumerable: true, configurable: true },
  message: { __proto__: null, enumerable: true, configurable: true },
  code: { __proto__: null, enumerable: true, configurable: true },
});

for (const { 0: name, 1: codeName, 2: value } of [
  ['IndexSizeError', 'INDEX_SIZE_ERR', 1],
  ['DOMStringSizeError', 'DOMSTRING_SIZE_ERR', 2],
  ['HierarchyRequestError', 'HIERARCHY_REQUEST_ERR', 3],
  ['WrongDocumentError', 'WRONG_DOCUMENT_ERR', 4],
  ['InvalidCharacterError', 'INVALID_CHARACTER_ERR', 5],
  ['NoDataAllowedError', 'NO_DATA_ALLOWED_ERR', 6],
  ['NoModificationAllowedError', 'NO_MODIFICATION_ALLOWED_ERR', 7],
  ['NotFoundError', 'NOT_FOUND_ERR', 8],
  ['NotSupportedError', 'NOT_SUPPORTED_ERR', 9],
  ['InUseAttributeError', 'INUSE_ATTRIBUTE_ERR', 10],
  ['InvalidStateError', 'INVALID_STATE_ERR', 11],
  ['SyntaxError', 'SYNTAX_ERR', 12],
  ['InvalidModificationError', 'INVALID_MODIFICATION_ERR', 13],
  ['NamespaceError', 'NAMESPACE_ERR', 14],
  ['InvalidAccessError', 'INVALID_ACCESS_ERR', 15],
  ['ValidationError', 'VALIDATION_ERR', 16],
  ['TypeMismatchError', 'TYPE_MISMATCH_ERR', 17],
  ['SecurityError', 'SECURITY_ERR', 18],
  ['NetworkError', 'NETWORK_ERR', 19],
  ['AbortError', 'ABORT_ERR', 20],
  ['URLMismatchError', 'URL_MISMATCH_ERR', 21],
  ['QuotaExceededError', 'QUOTA_EXCEEDED_ERR', 22],
  ['TimeoutError', 'TIMEOUT_ERR', 23],
  ['InvalidNodeTypeError', 'INVALID_NODE_TYPE_ERR', 24],
  ['DataCloneError', 'DATA_CLONE_ERR', 25],
  // There are some more error names, but since they don't have codes assigned,
  // we don't need to care about them.
] as const) {
  const desc = { __proto__: null, enumerable: true, value };
  ObjectDefineProperty(DOMException, codeName, desc);
  ObjectDefineProperty(DOMExceptionPrototype, codeName, desc);
  nameToCodeMap.set(name, value);
}

// https://webidl.spec.whatwg.org/#quotaexceedederror
class QuotaExceededError extends DOMException {
  #quota: number | null;
  #requested: number | null;

  constructor(message: unknown = '', options: QuotaExceededErrorOptions | null | undefined = { __proto__: null }) {
    super(message, 'QuotaExceededError');

    let quota: number | null = null;
    let requested: number | null = null;

    if (options !== null && options !== undefined) {
      if ('quota' in options) {
        // Vela: Node's `+options.quota`; the same for a number or undefined.
        quota = Number(options.quota);
        if (!NumberIsFinite(quota)) {
          // eslint-disable-next-line no-restricted-syntax
          throw new TypeError(
            `Cannot convert options.quota to a double: the value is ${NumberIsNaN(quota) ? 'NaN' : 'Infinity'}`,
          );
        }
        if (quota < 0) {
          // eslint-disable-next-line no-restricted-syntax
          throw new RangeError('options.quota must not be negative');
        }
      }

      if ('requested' in options) {
        requested = Number(options.requested);
        if (!NumberIsFinite(requested)) {
          // eslint-disable-next-line no-restricted-syntax
          throw new TypeError(
            `Cannot convert options.requested to a double: the value is ${NumberIsNaN(requested) ? 'NaN' : 'Infinity'}`,
          );
        }
        if (requested < 0) {
          // eslint-disable-next-line no-restricted-syntax
          throw new RangeError('options.requested must not be negative');
        }
      }
    }

    if (quota !== null && requested !== null && requested < quota) {
      // eslint-disable-next-line no-restricted-syntax
      throw new RangeError('options.requested must not be less than options.quota');
    }

    this.#quota = quota;
    this.#requested = requested;
  }

  get quota(): number | null {
    if (!(#quota in this)) {
      throwInvalidThisError(TypeError, 'QuotaExceededError');
    }
    return this.#quota;
  }

  get requested(): number | null {
    if (!(#requested in this)) {
      throwInvalidThisError(TypeError, 'QuotaExceededError');
    }
    return this.#requested;
  }
}

ObjectDefineProperties(QuotaExceededError.prototype, {
  [SymbolToStringTag]: { __proto__: null, configurable: true, value: 'QuotaExceededError' },
  quota: { __proto__: null, enumerable: true, configurable: true },
  requested: { __proto__: null, enumerable: true, configurable: true },
});

/** A copy of `error`, as `structuredClone` makes. */
export function cloneDOMException(error: DOMException): DOMException {
  if (!(error instanceof QuotaExceededError)) return new DOMException(error.message, error.name);
  const { quota, requested } = error;
  return new QuotaExceededError(error.message, {
    __proto__: null,
    ...(quota === null ? {} : { quota }),
    ...(requested === null ? {} : { requested }),
  });
}

export function isDOMException(value: unknown): value is DOMException {
  return typeof value === 'object' && value !== null && internalsMap.has(value);
}

export {
  DOMException,
  QuotaExceededError,
};
