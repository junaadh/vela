// Modules with a top-level `await`: async module evaluation (ECMA-262 16.2.1.5.3,
// InnerModuleEvaluation and the AsyncModuleExecution* steps), so that each module runs
// on the tick Node 26 runs it. Part of the prelude: see `builtins` in
// vela-front/src/lib.rs for the order.

// The completion value of the async module that just finished (`moduleDone`, called at
// the end of its body): the program's result when it is the main module.
const moduleCompletion = { value: undefined as unknown };
const moduleDone = (value: unknown): void => {
  moduleCompletion.value = value;
};

// By URL: the promise of each module that awaits at its top level, once it runs, and what
// each one that does not threw (in a one-element array).
const runningModules: Record<string, unknown> = {};
const failedModules: Record<string, [unknown]> = {};

// Runs the modules (`inits`, in evaluation order, the main one last; `awaits` says which
// await at their top level, `dependencies` what each imports, by position). A module
// none of whose dependencies is still running runs at its turn: to its end, or for one
// that awaits, to its first `await`. The others wait, and run once the last of those
// finishes, in evaluation order. A promise of the main module's completion value, in a
// one-element array; when it rejects, the run ends with its reason.
// `urls`: what the registry has them by, or `""`.
// With `fatal` false (an `import()`), a failure rejects the promise and ends nothing.
const evaluateModules = (inits: unknown[], awaits: boolean[], dependencies: number[][], urls: string[], fatal: boolean = true): object => {
  const count = inits.length;
  const main = count - 1;
  const top = newPromise();
  if (fatal) __vela_native(
    "performThen",
    top,
    undefined,
    (reason: unknown): void => {
      __vela_native("enqueueCallback", (): never => {
        throw reason;
      });
    },
    undefined,
    undefined,
    undefined,
  );
  // Runs module `index`, which does not await. One that failed fails so again, whoever asks.
  const run = (index: number): unknown => {
    const url = urls[index];
    if (failedModules[url] !== undefined) {
      throw failedModules[url][0];
    }
    try {
      return (inits[index] as Callable)();
    } catch (error) {
      if (url !== "") {
        failedModules[url] = [error];
      }
      throw error;
    }
  };
  // Per module: 0 not run, 1 running or waiting (asynchronously), 2 evaluated, 3 failed.
  const state: number[] = [];
  const errors: unknown[] = [];
  const pending: number[] = [];
  const parents: number[][] = [];
  for (let i = 0; i < count; i++) {
    state.push(0);
    pending.push(0);
    parents.push([]);
  }
  const evaluated = (index: number, value: unknown): void => {
    state[index] = 2;
    if (index === main) {
      // Boxed: a thenable completion value is the result, not followed.
      resolvePromise(top, [value]);
    }
  };
  // AsyncModuleExecutionRejected: the module and every module waiting for it fail.
  const failed = (index: number, error: unknown): void => {
    if (state[index] === 3) {
      return;
    }
    state[index] = 3;
    errors[index] = error;
    for (const parent of parents[index]) {
      failed(parent, error);
    }
    if (index === main) {
      rejectPromise(top, error);
    }
  };
  // GatherAvailableAncestors.
  const gather = (index: number, ready: number[]): void => {
    for (const parent of parents[index]) {
      if (ready.includes(parent) || state[parent] === 3) {
        continue;
      }
      pending[parent]--;
      if (pending[parent] === 0) {
        ready.push(parent);
        if (!awaits[parent]) {
          gather(parent, ready);
        }
      }
    }
  };
  // AsyncModuleExecutionFulfilled.
  const fulfilled = (index: number): void => {
    if (state[index] === 3) {
      return;
    }
    evaluated(index, moduleCompletion.value);
    moduleCompletion.value = undefined;
    const ready: number[] = [];
    gather(index, ready);
    ready.sort((a: number, b: number): number => a - b);
    for (const module of ready) {
      if (state[module] === 3) {
        continue;
      }
      if (awaits[module]) {
        start(module);
        continue;
      }
      let value: unknown;
      try {
        value = run(module);
      } catch (error) {
        failed(module, error);
        continue;
      }
      evaluated(module, value);
    }
  };
  // ExecuteAsyncModule.
  const start = (index: number): void => {
    state[index] = 1;
    // Another graph may have started it: its promise is the one there is.
    const url = urls[index];
    const promise = runningModules[url] ?? (inits[index] as Callable)();
    if (url !== "") {
      runningModules[url] = promise;
    }
    __vela_native(
      "performThen",
      promise,
      (): void => fulfilled(index),
      (reason: unknown): void => failed(index, reason),
      undefined,
      undefined,
      undefined,
    );
  };
  for (let i = 0; i < count; i++) {
    let waiting = 0;
    let broken = -1;
    for (const dependency of dependencies[i]) {
      if (dependency < i && state[dependency] === 1) {
        waiting++;
        parents[dependency].push(i);
      } else if (dependency < i && state[dependency] === 3) {
        broken = dependency;
      }
    }
    pending[i] = waiting;
    if (broken >= 0) {
      failed(i, errors[broken]);
    } else if (waiting > 0) {
      state[i] = 1;
    } else if (awaits[i]) {
      start(i);
    } else if (fatal) {
      // A throw here ends the run, as it would without a top-level await.
      evaluated(i, run(i));
    } else {
      let value: unknown;
      try {
        value = run(i);
      } catch (error) {
        failed(i, error);
        continue;
      }
      evaluated(i, value);
    }
  }
  return top;
};

// Namespaces already handed out by `import()`, keyed by the module's file URL.
// Each runtime compilation makes its own namespace object, so a second `import()`
// of the same file has to return the first one.
const importedModules: Record<string, Promise<unknown>> = {};

const rememberImport = (url: string, load: () => unknown): Promise<unknown> => {
  if (url !== "" && importedModules[url] !== undefined) {
    return importedModules[url];
  }
  const pending = (
    new Promise<void>((resolve: () => void): void => {
      setImmediate(resolve);
    }) as Promise<void>
  ).then(load) as Promise<unknown>;
  if (url !== "") {
    importedModules[url] = pending;
  }
  return pending;
};

// `import(x)` of a module the loader found: it runs (once) in the event loop's next
// turn, after the jobs already queued, as in Node, where loading it waits on the file;
// the promise resolves to its namespace. Resolving checks for `then`, as JavaScript's
// does, so a module exporting `then` is awaited through it.
const dynamicImport = (url: string, load: () => unknown): unknown => rememberImport(url, load);

// `import(x)` of a module whose graph awaits at its top level: in the next turn, as
// `dynamicImport`, the graph (`urls`, `inits`, `awaits`, `dependencies`, in evaluation
// order, the module last) runs as async module evaluation runs it; the promise resolves
// to the namespace once the module has run, or rejects with what it threw. A module
// already running (asked for by another `import()`) is waited for, not run again.
const dynamicImportGraph = (
  url: string,
  namespace: () => unknown,
  urls: string[],
  inits: unknown[],
  awaits: boolean[],
  dependencies: number[][],
): unknown => {
  if (url !== "" && importedModules[url] !== undefined) {
    return importedModules[url];
  }
  const turn = (
    new Promise<void>((resolve: () => void): void => {
      setImmediate(resolve);
    }) as Promise<void>
  ).then((): unknown => evaluateModules(inits, awaits, dependencies, urls, false)) as Promise<unknown>;
  const pending = turn.then(namespace) as Promise<unknown>;
  if (url !== "") {
    importedModules[url] = pending;
  }
  return pending;
};

// `import("name")` of a host module that cannot be had as an object: a rejected promise.
const dynamicImportFailed = (code: string, message: string): unknown => {
  const error = new Error(message);
  (error as unknown as Properties).code = code;
  return Promise.reject(error);
};

// The `type` import attribute in the options of an `import()`, `""` without one
// (ECMA-262 13.3.10.2, EvaluateImportCall, from step 9). Node ignores other attributes.
const importType = (options: unknown): string => {
  if (options === undefined) {
    return "";
  }
  if (!isObject(options)) {
    throw new TypeError("The second argument to import() must be an object");
  }
  const attributes = (options as Properties).with;
  if (attributes === undefined) {
    return "";
  }
  if (!isObject(attributes)) {
    throw new TypeError("The 'with' option must be an object");
  }
  let type = "";
  for (const key of Object.keys(attributes as object)) {
    const value = (attributes as Properties)[key];
    if (typeof value !== "string") {
      throw new TypeError("Import attribute value must be a string");
    }
    if (key === "type") {
      type = value;
    }
  }
  return type;
};

// `import(x)` that the compiler could not load: `x` is not a string literal, or there was
// nothing by that name then. It is resolved from `parent`, the file it is written in, to the
// URL the registry has modules by, and compiled as `import("url")`.
const dynamicImportComputed = (specifier: unknown, options: unknown, parent: string): unknown => {
  const promise = newPromise();
  try {
    const name = stringOf(specifier);
    const type = importType(options);
    const resolve = globalObject.__velaResolveImport;
    const evaluate = globalObject.__velaEvalCode;
    if (typeof resolve !== "function" || typeof evaluate !== "function") {
      throw new Error("import('" + name + "'): this host loads modules before the program runs");
    }
    const url = resolve(name, parent, type) as string;
    if (importedModules[url] !== undefined) {
      return importedModules[url];
    }
    const attributes = type === "" ? "" : ", { with: { type: 'json' } }";
    return evaluate("import(" + JSON.stringify(url) + attributes + ")", "<import>.mjs");
  } catch (error) {
    rejectPromise(promise, error);
  }
  return promise;
};

// `import.meta`: a null-prototype object with Node's properties, in Node's order.
// `has`: 1 `resolve`, 2 `filename` and `dirname`, 4 `main`, as the target Node has them.
// `resolved`: what each bare specifier `import.meta.resolve` is called with resolved to.
const makeImportMeta = (
  url: string,
  filename: string,
  dirname: string,
  main: boolean,
  resolved: Record<string, string>,
  has: number,
): object => {
  const meta = __vela_native("createObject", null) as Properties;
  if ((has & 2) !== 0) {
    meta.dirname = dirname;
    meta.filename = filename;
  }
  if ((has & 4) !== 0) {
    meta.main = main;
  }
  if ((has & 1) !== 0) {
    meta.resolve = (specifier: unknown): string => resolveModuleUrl(stringOf(specifier), url, resolved, filename);
  }
  meta.url = url;
  return meta;
};

// `import.meta.resolve(specifier)`: a URL as is, a path against the module's URL
// (whether or not the file exists, as in Node), a bare name as the loader resolved it.
function resolveModuleUrl(specifier: string, base: string, resolved: Record<string, string>, filename: string): string {
  if (Object.prototype.hasOwnProperty.call(resolved, specifier)) {
    return resolved[specifier];
  }
  if (hasScheme(specifier)) {
    return specifier;
  }
  const relative = specifier === "." || specifier === ".." || specifier.startsWith("./") || specifier.startsWith("../");
  if (!relative && !specifier.startsWith("/")) {
    const resolve = globalObject.__velaResolveImport;
    if (typeof resolve === "function") {
      return resolve(specifier, filename) as string;
    }
    const error = new Error("Cannot find package '" + specifier + "' imported from " + filename);
    (error as unknown as Properties).code = "ERR_MODULE_NOT_FOUND";
    throw error;
  }
  let end = specifier.length;
  for (let i = 0; i < specifier.length; i++) {
    if (specifier[i] === "?" || specifier[i] === "#") {
      end = i;
      break;
    }
  }
  const path = specifier.slice(0, end);
  const basePath = base.slice("file://".length);
  const joined = path.startsWith("/") ? path : basePath.slice(0, basePath.lastIndexOf("/") + 1) + path;
  const segments: string[] = [];
  const parts = joined.split("/");
  for (let i = 1; i < parts.length; i++) {
    const part = parts[i];
    const last = i === parts.length - 1;
    if (part === "..") {
      segments.pop();
      if (last) {
        segments.push("");
      }
    } else if (part === ".") {
      if (last) {
        segments.push("");
      }
    } else {
      segments.push(part);
    }
  }
  return "file:///" + urlEncode(segments.join("/"), true) + urlEncode(specifier.slice(end), false);
}

// Whether `text` starts with a URL scheme (`node:`, `file:`, `data:`).
function hasScheme(text: string): boolean {
  const colon = text.indexOf(":");
  if (colon < 1) {
    return false;
  }
  for (let i = 0; i < colon; i++) {
    const c = text.charCodeAt(i);
    const letter = (c >= 65 && c <= 90) || (c >= 97 && c <= 122);
    if (!letter && (i === 0 || !((c >= 48 && c <= 57) || c === 43 || c === 45 || c === 46))) {
      return false;
    }
  }
  return true;
}

// Percent-encodes what a URL's path (or its query and fragment) cannot hold as is.
function urlEncode(text: string, path: boolean): string {
  const hex = "0123456789ABCDEF";
  const special = path ? " \"<>`{}" : " \"<>`";
  let out = "";
  for (const char of text) {
    const code = char.codePointAt(0) as number;
    if (code > 32 && code < 127 && !special.includes(char)) {
      out += char;
      continue;
    }
    const bytes: number[] =
      code < 0x80
        ? [code]
        : code < 0x800
          ? [0xc0 | (code >> 6), 0x80 | (code & 63)]
          : code < 0x10000
            ? [0xe0 | (code >> 12), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63)]
            : [0xf0 | (code >> 18), 0x80 | ((code >> 12) & 63), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63)];
    for (const byte of bytes) {
      out += "%" + hex[byte >> 4] + hex[byte & 15];
    }
  }
  return out;
}
