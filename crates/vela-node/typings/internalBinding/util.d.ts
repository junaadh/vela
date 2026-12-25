// Node's `internalBinding('util')`: what Node's C++ gives its library about values the
// engine knows (V8's), here from the prelude (vela-front src/builtins/bindings.ts).

/** What `getCallSites` gives for one frame (Node's `CallSite` object). */
export interface CallSite {
  functionName: string;
  scriptId: string;
  scriptName: string;
  lineNumber: number;
  columnNumber: number;
  /** Same as `columnNumber`. */
  column: number;
}

export interface UtilBinding {
  /**
   * Node's `internalBinding('util').previewEntries` (V8's `PreviewEntries`): the entries a
   * Map, Set, WeakMap or WeakSet, or an iterator over a Map or Set, holds from where it
   * is, without advancing the iterator. Key-value entries come flat (`[k0, v0, k1, v1]`).
   * With `isIterator` true it gives `[entries, isKeyValue]`, `isKeyValue` telling whether
   * the entries are pairs (a Map's `entries()` iterator) or single values.
   */
  previewEntries(value: object): unknown[];
  previewEntries(value: object, isIterator: true): [entries: unknown[], isKeyValue: boolean];
  /**
   * Node's `internalBinding('util').getOwnNonIndexProperties` (V8's `GetPropertyNames` with
   * `KeyCollectionMode::kOwnOnly` and `IndexFilter::kSkipIndices`): the object's own keys that
   * are not array indices, strings then symbols in property order, filtered by `filter` (a
   * `constants` property filter: ONLY_ENUMERABLE leaves out non-enumerable keys, SKIP_SYMBOLS
   * symbols, SKIP_STRINGS strings).
   */
  getOwnNonIndexProperties(object: object, filter: number): (string | symbol)[];
  /** Node's `internalBinding('util').constants`: V8's `PropertyFilter` values. */
  readonly constants: {
    readonly ALL_PROPERTIES: 0;
    readonly ONLY_WRITABLE: 1;
    readonly ONLY_ENUMERABLE: 2;
    readonly ONLY_CONFIGURABLE: 4;
    readonly SKIP_STRINGS: 8;
    readonly SKIP_SYMBOLS: 16;
    /** V8's `Promise::PromiseState`: what `getPromiseDetails` gives as the state. */
    readonly kPending: 0;
    readonly kFulfilled: 1;
    readonly kRejected: 2;
  };
  /** Vela's own: Proxy `value` stands for an object with interceptors, and is no Proxy to a program. */
  markIntercepted(value: object): void;
  /**
   * Node's `internalBinding('util').getProxyDetails`: undefined unless `value` is a Proxy.
   * For a Proxy, with `fullProxy` true, `[target, handler]`; with `fullProxy` false, the
   * target alone. A revoked Proxy's target and handler are null. No trap runs.
   */
  getProxyDetails(value: unknown, fullProxy: true): [target: object | null, handler: object | null] | undefined;
  getProxyDetails(value: unknown, fullProxy: false): object | null | undefined;
  /**
   * Node's `internalBinding('util').getPromiseDetails`: `[state]` for a pending promise,
   * `[state, result]` for a settled one (the value or the reason), `state` being one of
   * `constants`' kPending, kFulfilled, kRejected. Runs no code of the promise's.
   */
  getPromiseDetails(promise: Promise<unknown>): [state: 0 | 1 | 2, result?: unknown];
  /**
   * Node's `internalBinding('util').getConstructorName` (V8's
   * `Object::GetConstructorName`): the name of the constructor the object was made by, as
   * the engine recorded it (the class name of an instance, 'Object' for a literal), found
   * without reading any property a program could have changed. For an object whose
   * prototype chain gave no name.
   */
  getConstructorName(object: object): string;
  /** Node's `internalBinding('util').getExternalValue`: the address a V8 External holds. */
  getExternalValue(external: object): bigint;
  /** A V8 External stand-in: `types.isExternal` is true for it. */
  createExternal(): object;
  /**
   * Node's `internalBinding('util').getCallSites`: the `frameCount` (1 to 200) innermost
   * frames of the stack of the caller of `util.getCallSites` (that call's own frame left
   * out), outermost last; each a plain object with the properties of `CallSite`, in that
   * order, 1-based line and column.
   */
  getCallSites(frameCount: number): CallSite[];
  /**
   * Node's `internalBinding('util').isInsideNodeModules`: whether the innermost frame of
   * the program's own code (not Node's library's) among the `frameLimit` innermost frames
   * of the stack is in a `node_modules` directory; `defaultValue` (false) when none is.
   * Runs no `Error.prepareStackTrace`.
   */
  isInsideNodeModules(frameLimit: number, defaultValue?: boolean): boolean;
  /**
   * Node's `internalBinding('util').parseEnv` (its `Dotenv::ParseContent`): the variables
   * a `.env` file's text sets, as a plain object, later lines overriding earlier ones.
   */
  parseEnv(content: string): Record<string, string>;
  /** Node's `internalBinding('util').markPromiseAsHandled`: marks the promise as having a
   * rejection handler, so its rejection is not reported as unhandled. */
  markPromiseAsHandled(promise: Promise<unknown>): void;
  /**
   * Node's `internalBinding('util').arrayBufferViewHasBuffer` (V8's
   * `ArrayBufferView::HasBuffer`): false for a view of at most 64 bytes that
   * allocated its own storage and whose `.buffer` has not been read.
   */
  arrayBufferViewHasBuffer(view: ArrayBufferView): boolean;
  /** Puts the source line and caret of a syntax error above its stack, once. */
  decorateErrorStack(error: unknown): void;
  /** Node's private symbols the library stores on objects without listing them. */
  readonly privateSymbols: {
    readonly arrow_message_private_symbol: symbol;
    readonly decorated_private_symbol: symbol;
    readonly host_defined_option_symbol: symbol;
  };
  /** Node's `uv_sleep`: blocks for `msec` milliseconds. */
  sleep(msec: number): void;
}
