// V8 Externals: objects the embedder marks, with an address `getExternalValue` returns.
const externalValues = new WeakMap<object, bigint>();

// Node's objects with property interceptors, such as `process.env`: made as proxies
// here, which no program should see.
const interceptedObjects = new WeakSet<object>();
const proxyParts = (value: unknown): [object | null, object | null] | undefined => {
  const pair = __vela_native("proxyRecord", value);
  return pair === undefined || interceptedObjects.has(value as object) ? undefined : pair;
};
let nextExternal = 1n;

function createExternal(): object {
  const external = {};
  externalValues.set(external, nextExternal);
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

// Node's buffer compare: the bytes two views cover, the shorter length first, then by
// length.
function compareViews(a: TypedArray | DataView, b: TypedArray | DataView): number {
  // Elements read as `a[i]` (typedarray.ts's `Elements`).
  const left = new Uint8Array(a.buffer, a.byteOffset, a.byteLength) as unknown as Elements;
  const right = new Uint8Array(b.buffer, b.byteOffset, b.byteLength) as unknown as Elements;
  const leftLength = a.byteLength;
  const rightLength = b.byteLength;
  const length = leftLength < rightLength ? leftLength : rightLength;
  for (let i = 0; i < length; i++) {
    if (left[i] !== right[i]) {
      return left[i] < right[i] ? -1 : 1;
    }
  }
  return leftLength === rightLength ? 0 : leftLength < rightLength ? -1 : 1;
}

let reportUncaught: ((error: unknown, fromPromise: boolean) => boolean) | undefined;

const internalBinding = (function makeInternalBinding(): (name: string) => object {
  const arrowMessagePrivateSymbol = __vela_native("newPrivateSymbol", "node:arrowMessage");
  const decoratedPrivateSymbol = __vela_native("newPrivateSymbol", "node:decorated");
  const bindings: Record<string, object> = {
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
        value !== null && typeof value === "object" && externalValues.has(value as object),
      // A generator object, sync or async: one the VM runs as a task.
      isGeneratorObject: (value: unknown): boolean =>
        __vela_native("taskState", value) !== undefined || __vela_native("asyncGeneratorRecord", value) !== undefined,
      // `[[ErrorData]]` brand: true for Error/DOMException instances, false for plain
      // objects inheriting from Error.prototype or passed to Error.captureStackTrace.
      isNativeError: (value: unknown): boolean =>
        (typeof value === "object" || typeof value === "function") &&
        value !== null &&
        __vela_native("privateHas", value, errorData),
      // The arguments object carries an own `Symbol.toStringTag` of `"Arguments"`
      // (Vela has no separate arguments brand). That is what `util.inspect` keys on.
      isArgumentsObject: (value: unknown): boolean =>
        value !== null && typeof value === "object" && (value as Properties)[Symbol.toStringTag] === "Arguments",
      // A module namespace: null prototype, not extensible, tagged "Module".
      isModuleNamespaceObject: (value: unknown): boolean =>
        value !== null &&
        typeof value === "object" &&
        __vela_native("prototypeOf", value) === null &&
        !Object.isExtensible(value) &&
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
          const names = __vela_native("ownNames", object);
          for (let i = 0; i < names.length; i++) {
            const name = names[i];
            // An array index: the canonical form of an integer below 2 ** 32 - 1.
            const index = +name;
            if (index >>> 0 === index && index !== 4294967295 && "" + index === name) {
              continue;
            }
            consider(name);
          }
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
      markPromiseAsHandled: (promise: unknown): void => {
        __vela_native("promiseMarkHandled", promise);
      },
      // V8's ArrayBufferView::HasBuffer. A view of at most 64 bytes that allocated
      // its own storage has no buffer until `.buffer` is read.
      arrayBufferViewHasBuffer: (view: unknown): boolean => {
        if (!ArrayBuffer.isView(view)) {
          throw new TypeError("arrayBufferViewHasBuffer expects an ArrayBufferView");
        }
        const marked = bufferMaterializedSymbol();
        if ((view as Properties)[marked] !== undefined) {
          return true;
        }
        const bytes = (view as { byteLength?: number }).byteLength;
        return typeof bytes === "number" && bytes > 64;
      },
      privateSymbols: {
        arrow_message_private_symbol: arrowMessagePrivateSymbol,
        decorated_private_symbol: decoratedPrivateSymbol,
      },
      // Node's `uv_sleep`: blocks the thread for `msec` milliseconds.
      sleep: (msec: number): void => {
        const end = Date.now() + msec;
        while (Date.now() < end) {
          // Busy wait: the prelude has no host sleep of its own.
        }
      },
      // Proxy `value` is an object with interceptors from here on.
      markIntercepted: (value: object): void => {
        interceptedObjects.add(value);
      },
      // Node's `getProxyDetails`: undefined unless `value` is a proxy. `full` is the
      // `[target, handler]` pair (both null once revoked); otherwise only the target.
      getProxyDetails: (value: unknown, full: boolean): [object | null, object | null] | object | null | undefined => {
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
        const frames = __vela_stack().split("\n    at ");
        for (let i = 1; i < frames.length && i <= frameLimit; i++) {
          const frame = frames[i];
          const open = frame.lastIndexOf(" (");
          const location = open >= 0 && frame.endsWith(")") ? frame.slice(open + 2, -1) : frame;
          if (!(location.startsWith("/") || location.startsWith("file:") || location.includes("\\"))) {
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
        const result = Object.create(null) as Record<string, string>;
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
        let rest = trim(content.split("\r").join(""));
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
          if (key.startsWith("export ")) {
            key = trim(key.slice(7));
          }
          if (rest === "") {
            result[key] = "";
            break;
          }
          if (rest[0] === '"') {
            const closing = rest.indexOf('"', 1);
            if (closing >= 0) {
              result[key] = rest.slice(1, closing).split("\\n").join("\n");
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
              const name: unknown = Reflect.get(ctor, "name");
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
        return externalValues.get(value as object) ?? 0n;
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
              isKeyValue = kind === 2;
            }
          } else {
            const map = (object[mapStore] ?? object[weakMapStore]) as Store | undefined;
            const set = (object[setStore] ?? object[weakSetStore]) as Store | undefined;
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
    buffer: {
      // Node's buffer.compare: the bytes of two ArrayBufferViews, the shorter length
      // first, then by length.
      compare: (a: unknown, b: unknown): number => {
        // Node's THROW_AND_RETURN_UNLESS_BUFFER.
        if (__vela_native("viewKind", a) < 0 || __vela_native("viewKind", b) < 0) {
          const error = new TypeError("argument must be a buffer");
          (error as unknown as Properties).code = "ERR_INVALID_ARG_TYPE";
          throw error;
        }
        return compareViews(a as TypedArray | DataView, b as TypedArray | DataView);
      },
    },
    // Vela's: what the host's loop runs when nothing is left (see `exitHooks`).
    vela_loop: {
      setExitHooks: (beforeExit: () => void, exit: (unsettled: boolean) => number, fatal: (error: unknown) => number): void => {
        exitHooks.beforeExit = beforeExit;
        exitHooks.exit = exit;
        exitHooks.fatal = fatal;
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
      // `vm` restores the context a timer or immediate was scheduled in.
      setVmContextHooks: (
        capture: (() => unknown) | undefined,
        run: ((ctx: unknown, fn: () => void) => void) | undefined,
      ): void => {
        timerVmHooks.capture = capture;
        timerVmHooks.run = run;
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
      setNativeImmediate: (callback: () => void): void => {
        timerState.native.push(callback);
      },
      runMicrotasks,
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
    },
    // Node's timers binding. Tests replace `getLibuvNow`, so the object stays mutable.
    timers: {
      // The clock timers are scheduled by, in whole milliseconds as libuv's.
      getLibuvNow: (): number => {
        const now = __vela_native("loopNow", false);
        return now - (now % 1);
      },
    },
    // Node's contextify binding. The REPL asks for the SIGINT watchdog around eval.
    // Vela does not interrupt a running script, so the watchdog reports no pending signal.
    contextify: {
      startSigintWatchdog: (): boolean => true,
      stopSigintWatchdog: (): boolean => false,
    },
    // Node's llhttp binding. Bootstrap installs `HTTPParser`. The object stays
    // mutable because tests replace the constructor before `_http_common` loads.
    http_parser: {
      HTTPParser: undefined as object | undefined,
      methods: [
        "DELETE", "GET", "HEAD", "POST", "PUT", "CONNECT", "OPTIONS", "TRACE",
        "COPY", "LOCK", "MKCOL", "MOVE", "PROPFIND", "PROPPATCH", "SEARCH", "UNLOCK",
        "BIND", "REBIND", "UNBIND", "ACL", "REPORT", "MKACTIVITY", "CHECKOUT", "MERGE",
        "M-SEARCH", "NOTIFY", "SUBSCRIBE", "UNSUBSCRIBE", "PATCH", "PURGE",
        "MKCALENDAR", "LINK", "UNLINK", "SOURCE", "QUERY",
      ],
      allMethods: [
        "DELETE", "GET", "HEAD", "POST", "PUT", "CONNECT", "OPTIONS", "TRACE",
        "COPY", "LOCK", "MKCOL", "MOVE", "PROPFIND", "PROPPATCH", "SEARCH", "UNLOCK",
        "BIND", "REBIND", "UNBIND", "ACL", "REPORT", "MKACTIVITY", "CHECKOUT", "MERGE",
        "M-SEARCH", "NOTIFY", "SUBSCRIBE", "UNSUBSCRIBE", "PATCH", "PURGE",
        "MKCALENDAR", "LINK", "UNLINK", "SOURCE", "PRI", "DESCRIBE", "ANNOUNCE",
        "SETUP", "PLAY", "PAUSE", "TEARDOWN", "GET_PARAMETER", "SET_PARAMETER",
        "REDIRECT", "RECORD", "FLUSH", "QUERY",
      ],
    },
  };
  for (const name of Reflect.ownKeys(bindings)) {
    if (name === "timers" || name === "http_parser") continue;
    Object.freeze(bindings[name as string]);
  }
  return function internalBinding(name: string): object {
    const binding = bindings[name];
    if (binding === undefined || !Object.prototype.hasOwnProperty.call(bindings, name)) {
      throw new Error("No such binding: " + name);
    }
    return binding;
  };
})();
