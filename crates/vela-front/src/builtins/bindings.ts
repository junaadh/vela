// V8 Externals: objects the embedder marks, with an address `getExternalValue` returns.
const externalValues = new WeakMap<object, bigint>();

// Node's objects with property interceptors, such as `process.env`: made as proxies
// here, which no program should see.
const interceptedObjects = new WeakSet<object>();
const proxyParts = (value: unknown): [object | null, object | null] | undefined => {
  const pair = __vela_native("proxyRecord", value);
  return pair === undefined || __vela_call(weakSetHas, interceptedObjects, value as object) ? undefined : pair;
};
let nextExternal = 1n;

function sameBytes(a: Elements, b: Elements): boolean {
  const length = __vela_native("viewLength", a);
  if (length !== __vela_native("viewLength", b)) return false;
  for (let i = 0; i < length; i++) if (a[i] !== b[i]) return false;
  return true;
}

function createExternal(): object {
  const external = {};
  __vela_call(weakMapSet, externalValues, external, nextExternal);
  nextExternal += 1n;
  return external;
}

// `internalBinding(name)`: what Node's library asks of the engine underneath it, for the
// bindings whose work is the engine's here (the types of values, error stacks). Node's
// C++ and V8 give them there; here the prelude does, from what it knows of its own
// objects. Bindings for the host's work (files, processes) are host functions in Rust
// that the built-ins import instead (`vela:node/*`). Only the prelude and the host's
// built-in sources see the name, as only Node's library sees Node's.
// Part of the prelude, after primordials.ts.

// What a built-in source's `require` of a module Vela has not ported yet calls: Node has
// all of its own, so there the lazy `require` never fails; here it throws when it runs.
const missingBuiltin = (): never => {
  const error = new Error("Cannot find module: a built-in module Vela has not ported yet");
  (error as unknown as Properties).code = "MODULE_NOT_FOUND";
  throw error;
};

let reportUncaught: ((error: unknown, fromPromise: boolean) => boolean) | undefined;

/** The source line and caret an error has that its `stack` does not begin with yet. */
let hiddenArrow = (_error: unknown): string => "";

const internalBinding = (function makeInternalBinding(): (name: string) => object {
  const arrowMessagePrivateSymbol = __vela_native("newPrivateSymbol", "node:arrowMessage");
  const decoratedPrivateSymbol = __vela_native("newPrivateSymbol", "node:decorated");
  const hostDefinedOptionSymbol = __vela_native("newPrivateSymbol", "node:host_defined_option_symbol");
  __vela_native("setIntrinsic", 146, arrowMessagePrivateSymbol);
  hiddenArrow = (error: unknown): string => {
    const marked = error as { [key: symbol]: unknown };
    const arrow = marked[arrowMessagePrivateSymbol];
    return typeof arrow === "string" && marked[decoratedPrivateSymbol] !== true ? arrow + "\n" : "";
  };
  /** Node's `DecorateErrorStack`: an error's source line and caret go above its stack, once. */
  const decorateErrorStack = (error: unknown): void => {
    if (!isObject(error)) return;
    const marked = error as { stack?: unknown; [key: symbol]: unknown };
    const arrow = marked[arrowMessagePrivateSymbol];
    if (typeof arrow !== "string" || marked[decoratedPrivateSymbol] === true || typeof marked.stack !== "string") return;
    marked.stack = arrow + "\n" + marked.stack;
    marked[decoratedPrivateSymbol] = true;
  };

  /** What `vela:eval` does for `vm` (see vela.d.ts), and `cacheKey` as a `Buffer`. */
  interface ScriptHost {
    compileScript(
      code: string, filename: string, line: number, column: number, imports: number, scope: object | undefined,
    ): [number, string | undefined, string | undefined, boolean];
    runScript(
      id: number, scope: object | undefined, timeout: number | undefined, sigint: boolean,
      runMicrotasks: (() => void) | undefined, display: boolean,
    ): unknown;
    compileFunction(
      code: string, params: string[], filename: string, line: number, column: number, imports: number,
      scope: object | undefined, extensions: object[],
    ): [Properties, string | undefined, string | undefined];
    cacheKey(script: number | undefined, code: string | undefined): Uint8Array;
    vmModule(code: string, name: string, line: number, column: number, scope: object | undefined): string[];
    linkVmModules(given: string[], scope: object | undefined): void;
    runInRealm(
      run: unknown, scope: object | undefined, timeout: number | undefined, sigint: boolean, runMicrotasks: (() => void) | undefined,
    ): unknown;
  }
  /** An `ArrayBufferView`. */
  interface Bytes {
    buffer: ArrayBuffer;
    byteOffset: number;
    byteLength: number;
  }
  let scripts: ScriptHost;
  const scriptId = __vela_native("newPrivateSymbol", "node:script");
  const noContextify = newSymbol("vm_context_no_contextify");
  const scopeOf = (context: object | null | undefined): Scope | undefined =>
    context === null || context === undefined ? undefined : contextScope(context);

  /**
   * Node's `StoreCodeCacheResult`: whether `given` is `key`, and with `produce` that. V8 does
   * not look at what is given for code it `found` compiled.
   */
  const cacheResult = (
    target: Properties, key: () => Uint8Array, given: Bytes | undefined, produce: boolean, found: boolean,
  ): void => {
    if (given !== undefined && found) {
      target.cachedDataRejected = false;
    } else if (given !== undefined) {
      const own = key();
      const bytes = new Uint8Array(given.buffer, given.byteOffset, given.byteLength);
      target.cachedDataRejected = !sameBytes(own as unknown as Elements, bytes as unknown as Elements);
    }
    if (produce) {
      target.cachedData = key();
      target.cachedDataProduced = true;
    }
  };

  const ContextifyScript = function ContextifyScript(
    this: Properties, code: string, filename: string, lineOffset: number, columnOffset: number,
    cachedData: Bytes | undefined, produceCachedData: boolean,
    parsingContext: object | undefined, option: symbol,
  ): void {
    let made: [number, string | undefined, string | undefined, boolean];
    try {
      made = scripts.compileScript(code, filename, lineOffset, columnOffset, importOptionId(option), scopeOf(parsingContext));
    } catch (error) {
      decorateErrorStack(error);
      throw error;
    }
    __vela_native("privateAdd", this, scriptId, made[0]);
    __vela_native("privateAdd", this, hostDefinedOptionSymbol, option);
    cacheResult(this, () => scripts.cacheKey(made[0], undefined), cachedData, produceCachedData, made[3]);
    this.sourceURL = made[1];
    this.sourceMapURL = made[2];
  };
  const idOfScript = (script: unknown): number => {
    if (!isObject(script) || !__vela_native("privateHas", script, scriptId)) throw new TypeError("Illegal invocation");
    return __vela_native("privateGet", script, scriptId) as number;
  };
  ContextifyScript.prototype = {
    createCachedData: function createCachedData(this: unknown): Uint8Array {
      return scripts.cacheKey(idOfScript(this), undefined);
    },
    /** Node's `ContextifyScript::RunInContext`; `context` null: the main one. */
    runInContext: function runInContext(
      this: unknown, context: object | null, timeout: number, displayErrors: boolean, breakOnSigint: boolean,
    ): unknown {
      const id = idOfScript(this);
      const scope = scopeOf(context);
      const running = asyncEnterStack.length;
      try {
        return scripts.runScript(
          id, scope, timeout < 0 ? undefined : timeout, breakOnSigint, scope?.ownQueue === true ? runMicrotasks : undefined, displayErrors,
        );
      } catch (error) {
        abandonScript(scope);
        // More than this script's when it was stopped: no `finally` ran inside it.
        while (asyncEnterStack.length > running) leaveAsyncPromise(asyncEnterStack[asyncEnterStack.length - 1]);
        if (displayErrors) {
          // Reading the stack may run the program's own `Error.prepareStackTrace`.
          try {
            decorateErrorStack(error);
          } catch {}
        }
        throw error;
      }
    },
  } as object;
  __vela_native("defineProperty", ContextifyScript.prototype, "constructor", ContextifyScript, 5);

  /** Node's `CompileFunction`. */
  const compileFunction = (
    code: string, filename: string, lineOffset: number, columnOffset: number,
    cachedData: Bytes | undefined, produceCachedData: boolean, parsingContext: object | undefined,
    extensions: object[], params: string[] | undefined, option: symbol,
  ): object => {
    const given: object[] = [];
    for (let i = 0; i < extensions.length; i++) if (extensions[i] !== null) given.push(extensions[i]);
    let made: [Properties, string | undefined, string | undefined];
    try {
      made = scripts.compileFunction(
        code, params ?? [], filename, lineOffset, columnOffset, importOptionId(option), scopeOf(parsingContext),
        given,
      );
    } catch (error) {
      decorateErrorStack(error);
      throw error;
    }
    __vela_native("privateAdd", made[0], hostDefinedOptionSymbol, option);
    const result = __vela_native("createObject", null) as Properties;
    result.function = made[0];
    result.sourceURL = made[1];
    result.sourceMapURL = made[2];
    cacheResult(result, () => scripts.cacheKey(undefined, (params ?? []).join() + "\n" + code), cachedData, produceCachedData, false);
    return result;
  };
  let bufferDirectsSet = false;
  const moduleLoadList: string[] = [];
  const bindingsUsed = __vela_native("createObject", null) as Record<string, boolean | undefined>;
  const bindings: Record<string, object> = {
    builtins: {
      /** `process.moduleLoadList`: the bindings asked for and the built-in modules that ran, in order. */
      moduleLoadList,
      /** What each built-in module does last (vela-node's build.rs). */
      loaded: (id: string): void => {
        moduleLoadList.push("NativeModule " + id);
      },
    },
    types: {
      // Node's binding: true for async functions and async generators.
      isAsyncFunction: (value: unknown): boolean => {
        const kind = __vela_native("functionKind", value);
        return kind === 3 || kind === 4;
      },
      isGeneratorFunction: (value: unknown): boolean => {
        const kind = __vela_native("functionKind", value);
        return kind === 2 || kind === 4;
      },
      isRegExp: (value: unknown): boolean => isRegExpObject(value),
      isDate: (value: unknown): boolean => isDateObject(value),
      isPromise: (value: unknown): boolean => __vela_native("isPromise", value),
      isNumberObject: (value: unknown): boolean => typeof primitiveOf(value) === "number",
      isStringObject: (value: unknown): boolean => typeof primitiveOf(value) === "string",
      isBooleanObject: (value: unknown): boolean => typeof primitiveOf(value) === "boolean",
      isBigIntObject: (value: unknown): boolean => typeof primitiveOf(value) === "bigint",
      isSymbolObject: (value: unknown): boolean => typeof primitiveOf(value) === "symbol",
      isBoxedPrimitive: (value: unknown): boolean => primitiveOf(value) !== undefined,
      // Collections and their iterators, by the store slot each kind has.
      isMap: (value: unknown): boolean => hasSlot(value, mapStore),
      isSet: (value: unknown): boolean => hasSlot(value, setStore),
      isWeakMap: (value: unknown): boolean => hasSlot(value, weakMapStore),
      isWeakSet: (value: unknown): boolean => hasSlot(value, weakSetStore),
      isWeakRef: (value: unknown): boolean => hasSlot(value, weakRefTarget),
      isFinalizationRegistry: (value: unknown): boolean => hasSlot(value, registryCells),
      // A collection iterator's `kindSlot` holds `kind * 2 + stride - 1`: stride 2 for a Map's.
      isMapIterator: (value: unknown): boolean => hasSlot(value, storeSlot) && ((value as Properties)[kindSlot] as number) % 2 === 1,
      isSetIterator: (value: unknown): boolean => hasSlot(value, storeSlot) && ((value as Properties)[kindSlot] as number) % 2 === 0,
      isArrayBuffer: (value: unknown): boolean =>
        __vela_native("bufferLength", value) >= 0 && !__vela_native("bufferShared", value),
      isAnyArrayBuffer: (value: unknown): boolean => __vela_native("bufferLength", value) >= 0,
      isSharedArrayBuffer: (value: unknown): boolean => __vela_native("bufferShared", value),
      isProxy: (value: unknown): boolean => proxyParts(value) !== undefined,
      isExternal: (value: unknown): boolean =>
        value !== null && typeof value === "object" && __vela_call(weakMapHas, externalValues, value as object),
      // A generator object, sync or async: one the VM runs as a task.
      isGeneratorObject: (value: unknown): boolean =>
        __vela_native("taskState", value) !== undefined || __vela_native("asyncGeneratorRecord", value) !== undefined,
      // `[[ErrorData]]` brand: true for Error/DOMException instances, false for plain
      // objects inheriting from Error.prototype or passed to Error.captureStackTrace.
      isNativeError: (value: unknown): boolean =>
        (typeof value === "object" || typeof value === "function") &&
        value !== null &&
        __vela_native("privateHas", value, errorData),
      // Private mark placed on plain and mapped arguments objects.
      isArgumentsObject: (value: unknown): boolean => hasSlot(value, argumentsTag),
      // A module namespace: null prototype, not extensible, tagged "Module".
      isModuleNamespaceObject: (value: unknown): boolean =>
        value !== null &&
        typeof value === "object" &&
        __vela_native("prototypeOf", value) === null &&
        !extensible(value) &&
        (value as Properties)[Symbol.toStringTag] === "Module",
    },
    errors: {
      setPrepareStackTraceCallback,
      formatFrames: (ids: number[]): string => __vela_native("formatFrames", ids),
      frameParts: (id: number): unknown[] | undefined => __vela_native("frameParts", id),
      // Node's C++ TriggerUncaughtException: `error` goes uncaught, as a throw nothing
      // catches does ('uncaughtException' listeners, else the process exits).
      // Bootstrap installs the reporter; until then a throw is the report.
      setTriggerUncaughtException: (
        report: (error: unknown, fromPromise: boolean) => boolean,
      ): void => {
        reportUncaught = report;
      },
      triggerUncaughtException: (error: unknown, fromPromise: boolean): void => {
        if (reportUncaught !== undefined && reportUncaught(error, fromPromise)) return;
        throw error;
      },
    },
    util: {
      // V8's PropertyFilter flags, for getOwnNonIndexProperties.
      constants: {
        kPending: 0,
        kFulfilled: 1,
        kRejected: 2,
        kExiting: 0,
        kExitCode: 1,
        kHasExitCode: 2,
        ALL_PROPERTIES: 0,
        ONLY_WRITABLE: 1,
        ONLY_ENUMERABLE: 2,
        ONLY_CONFIGURABLE: 4,
        SKIP_STRINGS: 8,
        SKIP_SYMBOLS: 16,
        kDisallowCloneAndTransfer: 0,
        kTransferable: 1,
        kCloneable: 2,
      },
      // V8's GetOwnPropertyNames with KeyCollectionMode::kOwnOnly and
      // IndexFilter::kSkipIndices: own keys that are not array indices, strings then
      // symbols, as `filter` allows.
      getOwnNonIndexProperties: (object: object, filter: number): PropertyKey[] => {
        const keys: PropertyKey[] = [];
        if (proxyParts(object) !== undefined) {
          // Its traps, as V8 asks them: with no filter, only `ownKeys`, and indices too.
          const all = allOwnKeys(object);
          for (let i = 0; i < all.length; i++) {
            const key = all[i];
            if (typeof key === "symbol" ? (filter & 16) !== 0 : (filter & 8) !== 0) continue;
            const number = typeof key === "string" ? +key >>> 0 : 0;
            const index = typeof key === "string" && number !== 4294967295 && `${number}` === key;
            if (filter === 0) {
              keys.push(index ? number : key);
              continue;
            }
            if (index) continue;
            const found = ownDescriptor(object, key);
            if (found === undefined) continue;
            if ((filter & 1) !== 0 && found.writable !== true) continue;
            if ((filter & 2) !== 0 && found.enumerable !== true) continue;
            if ((filter & 4) !== 0 && found.configurable !== true) continue;
            keys.push(key);
          }
          return keys;
        }
        const consider = (key: PropertyKey): void => {
          const flags = __vela_native("propertyFlags", object, key);
          if (flags < 0) {
            return;
          }
          if ((filter & 1) !== 0 && (flags & 1) === 0) {
            return;
          }
          if ((filter & 2) !== 0 && (flags & 2) === 0) {
            return;
          }
          if ((filter & 4) !== 0 && (flags & 4) === 0) {
            return;
          }
          keys.push(key);
        };
        if ((filter & 8) === 0) {
          const names = __vela_native("ownNames", object, true);
          for (let i = 0; i < names.length; i++) consider(names[i]);
        }
        if ((filter & 16) === 0) {
          const symbols = __vela_native("ownSymbols", object) as symbol[];
          for (let i = 0; i < symbols.length; i++) {
            consider(symbols[i]);
          }
        }
        return keys;
      },
      // V8's Promise::State and Promise::Result: `[state, result]`, or `[state]` while
      // pending; `undefined` for what is not a promise.
      getPromiseDetails: (promise: unknown): [number, unknown?] | undefined => {
        if (!__vela_native("isPromise", promise)) {
          return undefined;
        }
        const state = __vela_native("promiseState", promise);
        return state === 0 ? [state] : [state, __vela_native("promiseResult", promise)];
      },
      decorateErrorStack,
      markPromiseAsHandled: (promise: unknown): void => {
        __vela_native("promiseMarkHandled", promise);
      },
      // V8's ArrayBufferView::HasBuffer. A view of at most 64 bytes that allocated
      // its own storage has no buffer until `.buffer` is read.
      arrayBufferViewHasBuffer: (view: unknown): boolean => {
        if (__vela_native("viewKind", view) < 0) {
          throw new TypeError("arrayBufferViewHasBuffer expects an ArrayBufferView");
        }
        return __vela_native("viewHasBuffer", view);
      },
      privateSymbols: {
        arrow_message_private_symbol: arrowMessagePrivateSymbol,
        decorated_private_symbol: decoratedPrivateSymbol,
        host_defined_option_symbol: hostDefinedOptionSymbol,
      },
      // Node's `uv_sleep`: blocks the thread for `msec` milliseconds.
      sleep: (msec: number): void => {
        const end = __vela_native("dateNow") + msec;
        while (__vela_native("dateNow") < end) {
          // Busy wait: the prelude has no host sleep of its own.
        }
      },
      // Proxy `value` is an object with interceptors from here on.
      markIntercepted: (value: object): void => {
        __vela_call(weakSetAdd, interceptedObjects, value);
      },
      // Node's `getProxyDetails`: undefined unless `value` is a proxy. `full` is the
      // `[target, handler]` pair (both null once revoked); otherwise only the target.
      getProxyDetails: (value: unknown, full: boolean = true): [object | null, object | null] | object | null | undefined => {
        const pair = proxyParts(value);
        if (pair === undefined) {
          return undefined;
        }
        return full ? pair : pair[0];
      },
      // The frames of the caller's stack, from its `Error` stack text: `frameCount` of
      // them, after the frame that called `util.getCallSites` and this one.
      // Node's IsInsideNodeModules: whether the innermost frame of the program's own code
      // (a file's, not Node's library's) within the `frameLimit` innermost frames is in a
      // node_modules directory; `defaultValue` when none is. The frames are read as the
      // VM keeps them, so no `Error.prepareStackTrace` runs (it may call back in here).
      isInsideNodeModules: (frameLimit: number, defaultValue?: boolean): boolean => {
        const frames = __vela_native("split", __vela_stack(), "\n    at ", undefined);
        for (let i = 1; i < frames.length && i <= frameLimit; i++) {
          const frame = frames[i];
          const open = __vela_call(stringLastIndexOf, frame, " (");
          const location = open >= 0 && frame[frame.length - 1] === ")" ? frame.slice(open + 2, -1) : frame;
          if (!(beginsWith(location, "/") || beginsWith(location, "file:") || location.includes("\\"))) {
            continue;
          }
          return location.includes("/node_modules/") || location.includes("\\node_modules\\");
        }
        return defaultValue === true;
      },
      getCallSites: (frameCount: number): object[] => {
        const ids = __vela_native("captureFrames", undefined);
        const sites: object[] = [];
        if (ids === undefined) {
          return sites;
        }
        // The prelude's own frames are not in a stack, so the sites start after
        // util.getCallSites's frame.
        let first = 0;
        while (first < ids.length) {
          const parts = __vela_native("frameParts", ids[first]);
          if (parts !== undefined && parts[2] === "getCallSites") {
            first++;
            break;
          }
          first++;
        }
        if (first >= ids.length) {
          first = 0;
        }
        for (let i = first; i < ids.length && sites.length < frameCount; i++) {
          const parts = __vela_native("frameParts", ids[i]);
          if (parts === undefined) {
            continue;
          }
          const fnName = parts[2];
          const fileName = parts[4];
          const lineNumber = parts[5];
          const columnNumber = parts[6];
          const col = typeof columnNumber === "number" ? columnNumber : 0;
          sites.push({
            functionName: typeof fnName === "string" ? fnName : "",
            scriptId: "0",
            scriptName: typeof fileName === "string" ? fileName : "",
            lineNumber: typeof lineNumber === "number" ? lineNumber : 0,
            columnNumber: col,
            column: col,
          });
        }
        return sites;
      },
      // Node's Dotenv::ParseContent (`src/node_dotenv.cc`): `KEY=value` lines, `export `
      // prefixes, `#` comments with or without a leading space, quotes that span lines
      // only when the closer exists, `\n` escapes inside double quotes. A null prototype,
      // as `ToObject` builds one. Later lines win.
      parseEnv: (content: string): Record<string, string> => {
        const result = __vela_native("createObject", null) as Record<string, string>;
        const trim = (input: string): string => {
          let start = 0;
          let end = input.length;
          while (start < end) {
            const unit = input[start];
            if (unit !== " " && unit !== "\t" && unit !== "\n") {
              break;
            }
            start += 1;
          }
          while (end > start) {
            const unit = input[end - 1];
            if (unit !== " " && unit !== "\t" && unit !== "\n") {
              break;
            }
            end -= 1;
          }
          return input.slice(start, end);
        };
        let rest = trim(__vela_native("split", content, "\r", undefined).join(""));
        while (rest !== "") {
          if (rest[0] === "\n" || rest[0] === "#") {
            const newline = rest.indexOf("\n");
            rest = newline < 0 ? "" : rest.slice(newline + 1);
            continue;
          }
          let split = rest.indexOf("=");
          const newlineFirst = rest.indexOf("\n");
          if (split < 0 || (newlineFirst >= 0 && newlineFirst < split)) {
            if (newlineFirst >= 0) {
              rest = trim(rest.slice(newlineFirst + 1));
              continue;
            }
            break;
          }
          let key = trim(rest.slice(0, split));
          rest = rest.slice(split + 1);
          if (rest === "" || rest[0] === "\n") {
            result[key] = "";
            continue;
          }
          rest = trim(rest);
          if (key === "") {
            continue;
          }
          if (beginsWith(key, "export ")) {
            key = trim(key.slice(7));
          }
          if (rest === "") {
            result[key] = "";
            break;
          }
          if (rest[0] === '"') {
            const closing = rest.indexOf('"', 1);
            if (closing >= 0) {
              result[key] = __vela_native("split", rest.slice(1, closing), "\\n", undefined).join("\n");
              const newline = rest.indexOf("\n", closing + 1);
              rest = trim(newline < 0 ? "" : rest.slice(newline + 1));
              continue;
            }
          }
          const quote = rest[0];
          if (quote === "'" || quote === '"' || quote === "`") {
            const closing = rest.indexOf(quote, 1);
            if (closing < 0) {
              const newline = rest.indexOf("\n");
              if (newline < 0) {
                result[key] = rest;
                break;
              }
              result[key] = rest.slice(0, newline);
              rest = rest.slice(newline + 1);
            } else {
              result[key] = rest.slice(1, closing);
              const newline = rest.indexOf("\n", closing + 1);
              rest = trim(newline < 0 ? "" : rest.slice(newline + 1));
              continue;
            }
          } else {
            const newline = rest.indexOf("\n");
            const line = newline < 0 ? rest : rest.slice(0, newline);
            const hash = line.indexOf("#");
            result[key] = trim(hash < 0 ? line : line.slice(0, hash));
            if (newline < 0) {
              break;
            }
            rest = rest.slice(newline + 1);
          }
          rest = trim(rest);
        }
        return result;
      },
      // V8's Object::GetConstructorName: the name recorded when `new` made the object
      // (it survives `setPrototype`), else the constructor up the prototype chain,
      // else "Object".
      getConstructorName: (value: object): string => {
        const recorded = __vela_native("constructorName", value);
        if (typeof recorded === "string" && recorded !== "") {
          return recorded;
        }
        let object: object | null = value;
        while (object !== null) {
          const flags = __vela_native("propertyFlags", object, "constructor");
          if (flags >= 0) {
            const ctor = (object as Properties).constructor;
            if (typeof ctor === "function") {
              const name: unknown = (ctor as { name?: unknown }).name;
              if (typeof name === "string" && name !== "") {
                return name;
              }
            }
          }
          object = __vela_native("prototypeOf", object);
        }
        return "Object";
      },
      getExternalValue: (value: unknown): bigint => {
        if (value === null || typeof value !== "object") return 0n;
        return __vela_call(weakMapGet, externalValues, value as object) ?? 0n;
      },
      createExternal,
      // V8's PreviewEntries: what a Map, Set, WeakMap or WeakSet, or an iterator over a
      // Map or Set, holds from where it is, without advancing it. Pairs come flat
      // (`[k0, v0, k1, v1]`); with `isIterator`, `[entries, isKeyValue]`.
      previewEntries: (value: unknown, isIterator?: boolean): unknown[] | [unknown[], boolean] => {
        const entries: unknown[] = [];
        let isKeyValue = false;
        const collect = (store: Store, stride: number, from: number, kind: number): void => {
          eachEntry(store, (at) => {
            if (at < from) {
              return;
            }
            const key = store[at * stride];
            const entryValue = store[at * stride + stride - 1];
            if (kind === 0) {
              entries.push(key);
            } else if (kind === 1) {
              entries.push(entryValue);
            } else {
              entries.push(key, entryValue);
            }
          });
        };
        if (value !== null && typeof value === "object") {
          const object = value as Properties;
          const iterated = object[storeSlot] as Store | undefined;
          if (iterated !== undefined || storeSlot in object) {
            if (iterated !== undefined) {
              const mode = object[kindSlot] as number;
              const stride = (mode % 2) + 1;
              const kind = (mode - stride + 1) / 2;
              collect(iterated, stride, object[nextIndexSlot] as number, kind);
              if (entries.length === 0) {
                // As V8's: one found at its end is finished, whatever is added later.
                object[storeSlot] = undefined;
              }
              isKeyValue = kind === 2;
            }
          } else {
            const store = __vela_native("collectionStore", object) as Store | undefined;
            const map = (object[mapStore] === undefined ? object[weakMapStore] : store) as Store | undefined;
            const set = (object[setStore] === undefined ? object[weakSetStore] : store) as Store | undefined;
            if (map !== undefined) {
              collect(map, 2, 0, 2);
              isKeyValue = true;
            } else if (set !== undefined) {
              collect(set, 1, 0, 1);
            }
          }
        }
        return isIterator === true ? [entries, isKeyValue] : entries;
      },
    },
    // Vela's: what the host's loop runs when nothing is left (see `exitHooks`).
    vela_loop: {
      setExitHooks: (beforeExit: () => void, exit: (unsettled: boolean) => number, fatal: (error: unknown, entry: string | undefined) => number): void => {
        exitHooks.beforeExit = beforeExit;
        exitHooks.exit = exit;
        exitHooks.fatal = fatal;
      },
      setExplainFailure: (explain: ExplainFailure): void => {
        explainFailure = explain;
      },
      setReportHooks: (field: (value: unknown) => string, whole: (thrown: unknown) => string | undefined): void => {
        reportHooks.field = field;
        reportHooks.whole = whole;
      },
      // How a rejection nothing handled is reported before it ends the program.
      setRejectionHook: (
        emit: (reason: unknown, promise: unknown) => boolean,
        handled?: () => void,
      ): void => {
        rejectionHook.emit = emit;
        rejectionHook.handled = handled;
      },
      promiseHandled: (promise: unknown): boolean => __vela_native("promiseHandled", promise),
      // How a timer reports a delay it could not use (Node's Timeout*Warning).
      setTimerWarning: (emit: (message: string, type: string) => void): void => {
        timerWarnings.emit = emit;
      },
      // Optional async_hooks context capture/restore for timers and immediates.
      setAsyncContextHooks: (
        capture: (() => unknown) | undefined,
        run: ((ctx: unknown, asyncId: number, triggerAsyncId: number, fn: () => void) => void) | undefined,
      ): void => {
        timerAsyncHooks.capture = capture;
        timerAsyncHooks.run = run;
      },
      setUncaughtHandledHook: (handled: () => void): void => {
        timerAsyncHooks.handled = handled;
      },
      uncaughtHandled: (): void => {
        if (timerAsyncHooks.handled !== undefined) timerAsyncHooks.handled();
      },
      setPromiseHooks: (
        init: ((promise: object, parent?: object) => void) | undefined,
        resolve: ((promise: object) => void) | undefined,
        before: ((promise: object) => void) | undefined,
        after: ((promise: object) => void) | undefined,
      ): void => {
        promiseAsyncHooks.init = init;
        promiseAsyncHooks.resolve = resolve;
        promiseAsyncHooks.before = before;
        promiseAsyncHooks.after = after;
        __vela_native("noteHooks", promiseHooksOn(), resolve !== undefined);
        // Nothing is left to tell of the functions entered: the VM takes their steps again.
        if (!promiseHooksOn()) asyncEnterStack.length = 0;
      },
      activeTimers,
      setStreamHooks: (ready: () => boolean, closed: () => boolean): void => {
        streamHooks.ready = ready;
        streamHooks.closed = closed;
      },
      setCollectionHook: (run: () => void): void => {
        collectionHook.run = run;
      },
      setNativeImmediate: (callback: () => void, unref?: boolean): void => {
        timerState.native.push(callback);
        if (unref !== true) timerState.nativeRefed = true;
      },
      setCompleted: (callback: () => void): void => {
        timerState.completed.push(callback);
      },
      runMicrotasks,
      runJobs: (): void => runJobs(false),
      asyncDepth: (): number => asyncEnterStack.length,
      leaveAsync: (depth: number): void => {
        while (asyncEnterStack.length > depth) leaveAsyncPromise(asyncEnterStack[asyncEnterStack.length - 1]);
      },
      setResourceInitHook: (init: ((resource: object, type: string) => number) | undefined): void => {
        timerResourceInit.hook = init;
      },
      setResourceDestroyHook: (destroy: ((asyncId: number) => void) | undefined): void => {
        timerResourceInit.destroy = destroy;
      },
      setBufferDirects: (
        equals: unknown,
        copy: unknown,
        concat: unknown,
        bufferCtor: unknown,
        fastBufferCtor: unknown,
        fastBufferProto: unknown,
        poolState: unknown,
      ): void => {
        if (bufferDirectsSet) return;
        bufferDirectsSet = true;
        __vela_native("setIntrinsic", 139, bufferCtor);
        __vela_native("setIntrinsic", 140, fastBufferProto);
        __vela_native("setIntrinsic", 141, fastBufferCtor);
        __vela_native("setIntrinsic", 142, poolState);
        __vela_native("setDirect", directFunctions.length + 3, equals);
        __vela_native("setDirect", directFunctions.length + 4, copy);
        __vela_native("setDirect", directFunctions.length + 5, concat);
      },
    },
    // Node's timers binding. Tests replace `getLibuvNow`, so the object stays mutable.
    timers: {
      // The clock timers are scheduled by, in whole milliseconds as libuv's.
      getLibuvNow: (): number => {
        const now = __vela_native("loopNow", false);
        return now - (now % 1);
      },
    },
    symbols: {
      vm_context_no_contextify: noContextify,
      vm_dynamic_import_default_internal: newSymbol("vm_dynamic_import_default_internal"),
      vm_dynamic_import_main_context_default: newSymbol("vm_dynamic_import_main_context_default"),
      vm_dynamic_import_missing_flag: newSymbol("vm_dynamic_import_missing_flag"),
      vm_dynamic_import_no_callback: newSymbol("vm_dynamic_import_no_callback"),
    },
    // Node's contextify binding. The REPL asks for the SIGINT watchdog around eval: a script
    // looks for the signal itself, so the watchdog reports none pending.
    contextify: {
      startSigintWatchdog: (): boolean => true,
      stopSigintWatchdog: (): boolean => false,
      setHost: (host: ScriptHost): void => {
        scripts = host;
      },
      ContextifyScript,
      compileFunction,
      makeContext: (
        object: Record<string, unknown> | symbol, _name: string, _origin: string | undefined,
        strings: boolean, wasm: boolean, ownQueue: boolean, option: symbol,
      ): object => {
        const made = makeContext(object === noContextify ? undefined : (object as Record<string, unknown>), strings, wasm, ownQueue);
        __vela_native("privateAdd", made, hostDefinedOptionSymbol, option);
        return made;
      },
      isContext: (object: object): boolean => contextScope(object) !== undefined,
      constants: { measureMemory: { mode: { SUMMARY: 0, DETAILED: 1 }, execution: { DEFAULT: 0, EAGER: 1 } } },
      setImportModuleDynamicallyCallback: (callback: AskedImport): void => {
        askedImport = callback;
      },
      /** What the hooks of `module.registerHooks` answer; undefined once there are none. */
      disallowMetaResolve: (): void => {
        metaResolves = false;
      },
      setImportHooks: (hooks: ImportHooks | undefined): void => {
        importHooks = hooks;
      },
      /** For the modules of `vm` (lib/internal/modules/module_wrap.ts). */
      importOptionId,
      setVmModuleHooks: (hooks: VmModuleHooks): void => {
        vmModuleHooks = hooks;
      },
      vmModule: (code: string, name: string, line: number, column: number, context: object | undefined): string[] =>
        scripts.vmModule(code, name, line, column, scopeOf(context)),
      linkVmModules: (given: string[], context: object | undefined): void => scripts.linkVmModules(given, scopeOf(context)),
      runInRealm: (run: () => unknown, context: object | undefined): unknown =>
        scripts.runInRealm(run, scopeOf(context), undefined, false, undefined),
      evaluateVmModules: (
        inits: (() => unknown)[], awaits: boolean[], dependencies: number[][], urls: string[],
        context: object | undefined, timeout: number, sigint: boolean,
      ): object | undefined => {
        const scope = scopeOf(context);
        const evaluate = (): object | undefined => (inits.length === 0 ? undefined : evaluateModules(inits, awaits, dependencies, urls, false));
        const running = asyncEnterStack.length;
        try {
          return scripts.runInRealm(
            evaluate, scope, timeout < 0 ? undefined : timeout, sigint, scope?.ownQueue === true ? runMicrotasks : undefined,
          ) as object | undefined;
        } catch (error) {
          abandonScript(scope);
          while (asyncEnterStack.length > running) leaveAsyncPromise(asyncEnterStack[asyncEnterStack.length - 1]);
          throw error;
        }
      },
      /** What the module with this URL threw, in an array of one. */
      moduleFailure: (url: string): [unknown] | undefined => failedModules[url],
      /** The job `import()` had for this URL. */
      moduleJob: (url: string): ModuleJob | undefined => moduleJobs[url],
      /** Whether the graph of an `import()`, or `require`, had this module. */
      isModuleLinked: (url: string): boolean => linkedModules[url] !== undefined,
      /** Runs the job `load` finds, as `import()` does. */
      importJob: importModule,
      /** Node's default loader: `import(specifier)` as in the file `parent`. */
      importFrom: (specifier: string, attributes: object | undefined, parent: string): unknown =>
        dynamicImportComputed(specifier, attributes === undefined ? undefined : { with: attributes }, parent),
      /** Whether the code running now may make functions from strings: else an `EvalError`. */
      checkStrings: checkStringsCodeGen,
      /** Whether it may compile WebAssembly. */
      allowsWasm: (): boolean => currentScope().wasm,
    },
  };
  for (const name of allOwnKeys(bindings)) {
    if (name === "timers") continue;
    setIntegrity(bindings[name as string], true);
  }
  const utilBinding = bindings.util as Properties;
  const typesBinding = bindings.types as Properties;
  __vela_native("setDirect", directFunctions.length, utilBinding.getProxyDetails);
  __vela_native("setDirect", directFunctions.length + 1, utilBinding.getOwnNonIndexProperties);
  __vela_native("setDirect", directFunctions.length + 2, typesBinding.isArgumentsObject);
  // The tests of a private member: after the three of `setBufferDirects`.
  [
    typesBinding.isDate, typesBinding.isRegExp, typesBinding.isMap, typesBinding.isSet,
    typesBinding.isWeakMap, typesBinding.isWeakSet, typesBinding.isNativeError, typesBinding.isBoxedPrimitive,
  ].forEach((test, i) => __vela_native("setDirect", directFunctions.length + 6 + i, test));
  return function internalBinding(name: string): object {
    const binding = bindings[name];
    if (binding === undefined || ownFlags(bindings, name) < 0) {
      throw new Error("No such binding: " + name);
    }
    if (bindingsUsed[name] === undefined) {
      bindingsUsed[name] = true;
      moduleLoadList.push("Internal Binding " + name);
    }
    return binding;
  };
})();
