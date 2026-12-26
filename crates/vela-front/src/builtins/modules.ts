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

// By URL: for each module that awaits at its top level and has begun, what waits for its end
// in the graphs that need it (`undefined` once it has run), and what each module that failed
// threw (in a one-element array).
interface ModuleWaiter {
  fulfilled: () => void;
  failed: (reason: unknown) => void;
}
const runningModules: Record<string, ModuleWaiter[] | undefined> = {};
const finishedModules: Record<string, boolean> = {};
const failedModules: Record<string, [unknown]> = {};

// Whether the main module's own code is done (its jobs run), or failed after that.
const mainModule = { ran: false, failed: false };
// Tells in the error why a module written as CommonJS failed, once Node's bootstrap set it.
// `url`: the module that was asked for; `awaits`: it does at its top level.
type ExplainFailure = (error: unknown, url: string, awaits: boolean) => void;
let explainFailure: ExplainFailure | undefined;

// The module whose own code runs or ran last, and those begun whose imports still run: what
// has failed when one throws. For the modules that run their own imports (the compiler's
// `guard_evaluation`).
let begunModule = "";
// Those begun before it that wait for what they `require`.
const outerModules: string[] = [];
const importingModules: string[] = [];
const enterModule = (url: string): void => {
  importingModules.push(url);
};
const beginModule = (url: string): void => {
  begunModule = url;
  if (url !== "" && importingModules[importingModules.length - 1] === url) {
    importingModules.pop();
  }
};
// Once the main module has run, what it left as the last one begun runs no more.
const moduleEvaluating = (url: string): boolean => {
  const over = mainModule.ran ? 0 : -1;
  if ((begunModule === url && outerModules.length !== over) || importingModules.includes(url)) return true;
  for (let i = outerModules.length - 1; i > over; i--) if (outerModules[i] === url) return true;
  return false;
};
// One that failed fails so again, whoever asks.
const checkModule = (url: string): void => {
  if (failedModules[url] !== undefined) {
    throw failedModules[url][0];
  }
};
const runGuarded = (init: Callable): unknown => {
  const depth = importingModules.length;
  const outer = begunModule;
  outerModules.push(outer);
  begunModule = "";
  try {
    return init();
  } catch (error) {
    if (begunModule !== "") {
      failedModules[begunModule] = [error];
    }
    while (importingModules.length > depth) {
      failedModules[importingModules.pop() as string] = [error];
    }
    throw error;
  } finally {
    outerModules.pop();
    begunModule = outer;
  }
};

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
  if (fatal) __vela_native("setIntrinsic", 148, top);
  if (fatal) __vela_native(
    "performThen",
    top,
    undefined,
    (reason: unknown): void => {
      explainFailure?.(reason, urls[main], awaits[main]);
      __vela_native("enqueueCallback", (): never => {
        mainModule.failed = true;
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
    checkModule(url);
    try {
      return runGuarded(inits[index] as Callable);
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
      resolvePromise(top, fatal ? [value] : undefined);
    }
  };
  // AsyncModuleExecutionRejected: the module and every module waiting for it fail.
  const failed = (index: number, error: unknown): void => {
    if (state[index] === 3) {
      return;
    }
    state[index] = 3;
    errors[index] = error;
    if (urls[index] !== "") {
      failedModules[urls[index]] = [error];
    }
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
    __vela_call(arraySort, ready, (a: number, b: number): number => a - b);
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
    const url = urls[index];
    const waiter = { fulfilled: (): void => fulfilled(index), failed: (reason: unknown): void => failed(index, reason) };
    // Another graph may have started it.
    const running = runningModules[url];
    if (running !== undefined) {
      running.push(waiter);
      return;
    }
    const waiters = [waiter];
    if (url !== "") {
      runningModules[url] = waiters;
    }
    const init = inits[index] as Callable;
    __vela_native(
      "performThen",
      init(),
      (): void => {
        if (url !== "") {
          runningModules[url] = undefined;
          finishedModules[url] = true;
        }
        for (const each of waiters) {
          each.fulfilled();
        }
      },
      (reason: unknown): void => {
        if (url !== "") {
          runningModules[url] = undefined;
          failedModules[url] = [reason];
        }
        for (const each of waiters) {
          each.failed(reason);
        }
      },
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
    } else if (awaits[i] && finishedModules[urls[i]]) {
      evaluated(i, undefined);
    } else if (awaits[i] && failedModules[urls[i]] === undefined) {
      start(i);
    } else if (fatal) {
      // A throw here ends the run, as it would without a top-level await.
      try {
        evaluated(i, run(i));
      } catch (error) {
        explainFailure?.(error, urls[main], awaits[main]);
        throw error;
      }
    } else {
      let value: unknown;
      try {
        value = run(i);
      } catch (error) {
        // Nothing after it runs. What imports it failed too, for good.
        state[i] = 3;
        for (let at = i + 1; at < count; at++) {
          if (__vela_call(arraySome, dependencies[at], (dependency: number): boolean => dependency < at && state[dependency] === 3)) {
            state[at] = 3;
            if (urls[at] !== "") {
              failedModules[urls[at]] = [error];
            }
          }
        }
        rejectPromise(top, error);
        break;
      }
      evaluated(i, value);
    }
  }
  return top;
};

// A module as `import()` runs it, Node's `ModuleJob`: its graph in evaluation order (itself
// last, see `evaluateModules`).
interface ModuleJob {
  // Not an ES module, but what a CommonJS file or the host exports.
  synthetic: boolean;
  namespace: () => unknown;
  urls: string[];
  inits: unknown[];
  awaits: boolean[];
  dependencies: number[][];
}

// What was imported so far, by URL: each module has one job, whoever asks for it.
const moduleJobs: Record<string, ModuleJob> = {};
// Those whose graph is linked (`ModuleJob.instantiated`), and with `null`, those `require`
// ran, which `import()` has nothing to wait for.
const linkedModules: Record<string, Promise<void> | null | undefined> = {};
const linkedAlready = Promise.resolve() as Promise<void>;
// The promise of each evaluation an `import()` began.
const evaluations: Record<string, object> = {};

// What the `import()`s of one file can run: URLs, initializers, whether each awaits at its top
// level, and what each imports, by position.
type ModuleGraph = [urls: string[], inits: unknown[], awaits: boolean[], dependencies: number[][]];

// The part of `graph` that `root` needs, in evaluation order: `root` last.
const graphFrom = (graph: ModuleGraph, root: number): ModuleGraph => {
  const [allUrls, allInits, allAwaits, allDependencies] = graph;
  // Where each is in the order: -2 not visited, -1 being visited.
  const places: number[] = [];
  for (let i = 0; i < allUrls.length; i++) {
    places.push(-2);
  }
  const order: number[] = [];
  let cyclic = false;
  const visit = (module: number): void => {
    places[module] = -1;
    for (const dependency of allDependencies[module]) {
      if (places[dependency] === -2) {
        visit(dependency);
      } else if (places[dependency] === -1) {
        cyclic = true;
      }
    }
    places[module] = order.length;
    order.push(module);
  };
  visit(root);
  const urls: string[] = [];
  const inits: unknown[] = [];
  const awaits: boolean[] = [];
  const dependencies: number[][] = [];
  for (const module of order) {
    urls.push(allUrls[module]);
    inits.push(allInits[module]);
    awaits.push(allAwaits[module]);
    const own: number[] = [];
    for (const dependency of allDependencies[module]) {
      own.push(places[dependency]);
    }
    dependencies.push(own);
  }
  return [urls, cyclic ? cycleInits(inits, awaits, dependencies) : inits, awaits, dependencies];
};

// The initializers to run where there are cycles. One that awaits nothing runs its own imports
// first, so a cycle is run by the module it was reached by, which is its last in the order.
const cycleInits = (inits: unknown[], awaits: boolean[], dependencies: number[][]): unknown[] => {
  const importers: number[][] = [];
  const roots: number[] = [];
  const waits: boolean[] = [];
  for (let i = 0; i < inits.length; i++) {
    importers.push([]);
    roots.push(-1);
    waits.push(false);
  }
  for (let i = 0; i < inits.length; i++) {
    for (const dependency of dependencies[i]) {
      importers[dependency].push(i);
    }
  }
  const reach = (from: number, each: (index: number) => boolean): void => {
    const stack = [from];
    while (stack.length > 0) {
      const index = stack.pop() as number;
      if (each(index)) {
        for (const importer of importers[index]) {
          stack.push(importer);
        }
      }
    }
  };
  for (let root = inits.length - 1; root >= 0; root--) {
    reach(root, (index: number): boolean => {
      if (roots[index] !== -1) {
        return false;
      }
      roots[index] = root;
      return true;
    });
    if (awaits[root]) {
      reach(root, (index: number): boolean => {
        if (waits[index]) {
          return false;
        }
        waits[index] = true;
        return true;
      });
    }
  }
  const runs: unknown[] = [];
  for (let i = 0; i < inits.length; i++) {
    runs.push(inits[waits[roots[i]] ? i : roots[i]]);
  }
  return runs;
};

// `linked`: a static import of the program had it linked before.
const moduleJob = (
  linked: boolean,
  synthetic: boolean,
  namespace: () => unknown,
  graph: ModuleGraph,
  root: number,
): ModuleJob => {
  const [urls, inits, awaits, dependencies] = graphFrom(graph, root);
  const url = urls[inits.length - 1];
  // Awaited: it has no `then`, whatever the program gave `Object.prototype`.
  const job = { __proto__: null, synthetic, namespace, urls, inits, awaits, dependencies };
  if (url !== "") {
    moduleJobs[url] = job;
    if (linked && linkedModules[url] === undefined) {
      linkedModules[url] = linkedAlready;
    }
  }
  return job;
};

// `require` runs these ES modules, the last of them the one asked for: what `run` gives.
// `cycle` throws, for when that one is still running; `link` checks what it imports, unless
// that was linked before.
const runRequired = (urls: string[], run: Callable, cycle: Callable, link: Callable): unknown => {
  const main = urls[urls.length - 1];
  checkModule(main);
  if (moduleEvaluating(main)) {
    cycle();
  }
  if (linkedModules[main] === undefined) {
    link();
  }
  const marked: string[] = [];
  for (const url of urls) {
    if (linkedModules[url] === undefined) {
      linkedModules[url] = null;
      marked.push(url);
    }
  }
  try {
    return runGuarded(run);
  } catch (error) {
    // `import()` of one of them is to find out itself.
    for (const url of marked) {
      linkedModules[url] = undefined;
    }
    explainFailure?.(error, main, false);
    throw error;
  }
};

// Node's `addJobsToDependencyGraph`, whose promises `import()` waits for.
const linkJob = async (job: ModuleJob, index: number, seen: boolean[]): Promise<void> => {
  if (seen[index]) {
    return;
  }
  seen[index] = true;
  // The loader Vela links in is no import of the program's.
  const dependencies: number[] = [];
  for (const dependency of job.dependencies[index]) if (job.urls[dependency] !== "") dependencies.push(dependency);
  const all = newPromise();
  let pending = dependencies.length;
  if (pending === 0) {
    resolvePromise(all, undefined);
  }
  const linked = (): void => {
    pending--;
    if (pending === 0) {
      resolvePromise(all, undefined);
    }
  };
  for (const dependency of dependencies) {
    __vela_native("performThen", linkJob(job, dependency, seen), linked, undefined, undefined, undefined, undefined);
  }
  return all as unknown as Promise<void>;
};

const linkModule = async (job: ModuleJob): Promise<void> => {
  await linkJob(job, job.inits.length - 1, []);
  for (const url of job.urls) {
    linkedModules[url] = linkedAlready;
  }
};

// Node's `ModuleJob.run`.
const runModule = async (job: ModuleJob): Promise<void> => {
  const { synthetic, urls, inits, awaits, dependencies } = job;
  const url = urls[inits.length - 1];
  let linked = linkedModules[url];
  if (linked === null) {
    return;
  }
  if (linked === undefined || url === "") {
    linked = linkModule(job);
    linkedModules[url] = linked;
  }
  await linked;
  let evaluation = evaluations[url];
  if (evaluation === undefined || url === "") {
    if (synthetic && failedModules[url] === undefined) {
      // Its throw is `evaluate()`'s own, not a rejected promise's.
      try {
        const init = inits[inits.length - 1] as Callable;
        init();
      } catch (error) {
        failedModules[url] = [error];
        throw error;
      }
    }
    // Without a top-level await the module runs what it imports itself, and waits for it.
    evaluation = awaits.includes(true)
      ? evaluateModules(inits, awaits, dependencies, urls, false)
      : evaluateModules([inits[inits.length - 1]], [false], [[]], [url], false);
    evaluations[url] = evaluation;
  }
  try {
    await evaluation;
  } catch (error) {
    explainFailure?.(error, url, awaits[inits.length - 1]);
    throw error;
  }
};

// What `import defer` gives: until its module has run, a proxy of the namespace object, which
// shows nothing. Asked for more than symbols and `then` it runs the module, and becomes that object.
// By the namespace object: the proxy, and what its module imports.
const deferredNamespaces = new WeakMap<object, { proxy: object; graph: () => ModuleGraph; root: number }>();
const asksModule = (key: PropertyKey): boolean => typeof key !== "symbol" && key !== "then";
const deferredHandler = {
  __proto__: null,
  get: (target: object, key: PropertyKey): unknown => {
    if (asksModule(key)) {
      evaluateDeferred(target);
    }
    return (target as Properties)[key as string];
  },
  has: (target: object, key: PropertyKey): boolean => {
    if (asksModule(key)) {
      evaluateDeferred(target);
    }
    return key in target;
  },
  // Nothing can be written, which needs no module to run.
  set: (): boolean => false,
};
const deferNamespace = (namespace: object, graph: () => ModuleGraph, root: number): object => {
  const proxy = __vela_native("makeProxy", namespace, deferredHandler);
  __vela_call(weakMapSet, deferredNamespaces, namespace, { proxy, graph, root });
  return proxy;
};

// EnsureDeferredNamespaceEvaluation. What of the module's graph awaits has run already.
const evaluateDeferred = (namespace: object): void => {
  const deferred = __vela_call(weakMapGet, deferredNamespaces, namespace);
  if (deferred === undefined) {
    return;
  }
  const [urls, inits, awaits, dependencies] = graphFrom(deferred.graph(), deferred.root);
  const last = urls.length - 1;
  for (let i = 0; i <= last; i++) {
    const url = urls[i];
    if (awaits[i] ? !finishedModules[url] && failedModules[url] === undefined : moduleEvaluating(url)) {
      throw new TypeError("Deferred module is not ready for sync execution");
    }
  }
  // Nothing in it waits: it is over when this returns. Its failure is thrown here.
  const evaluation = awaits.includes(true)
    ? evaluateModules(inits, awaits, dependencies, urls, false)
    : evaluateModules([inits[last]], [false], [[]], [urls[last]], false);
  __vela_native("performThen", evaluation, undefined, (): void => {}, undefined, undefined, undefined);
  checkModule(urls[last]);
  __vela_call(weakMapDelete, deferredNamespaces, namespace);
  __vela_native("settleProxy", deferred.proxy);
};

// Every `import()`, with the async functions Node has for one (`importModuleDynamically`,
// `ModuleLoader.import` and the one it traces), so that each step is on the tick it is there.
// `load` finds the module and compiles it, at once.
// `source`: the default export is asked for, a module's source object.
const importTraced = async (load: () => ModuleJob, source: boolean): Promise<unknown> => {
  const job = await load();
  await runModule(job);
  const namespace = job.namespace();
  return source ? (namespace as Properties).default : namespace;
};
const importByLoader = async (load: () => ModuleJob, source: boolean): Promise<unknown> => importTraced(load, source);
const importCallback = async (load: () => ModuleJob, source: boolean): Promise<unknown> => importByLoader(load, source);
// What the `module.import` tracing channel puts around an `import()`, once
// `diagnostics_channel` is loaded.
type ImportTracer = (specifier: unknown, parent: string, run: () => Promise<unknown>) => Promise<unknown>;
let importTracer: ImportTracer | undefined;
// And around a `require`. It is kept here, not in the loader, which may not have run yet
// when `diagnostics_channel` does (an embedded run).
type RequireTracer = (id: string, parentFilename: string | undefined, load: () => unknown) => unknown;
let requireTracer: RequireTracer | undefined;

// The engine passes on what the host's promise becomes.
const importModule = (load: () => ModuleJob, specifier: unknown, parent: string, source = false): unknown => {
  const result = newPromise();
  const imported = importTracer === undefined
    ? importCallback(load, source)
    : importTracer(specifier, parent, (): Promise<unknown> => importCallback(load, source));
  __vela_native("performThen", imported, undefined, undefined, result, undefined, undefined);
  return result;
};

// While `module.registerHooks` has hooks, they say what every `import()` loads: the job of it,
// and what `import.meta.resolve` gives. `parent`: a file's path or a module's URL.
interface ImportHooks {
  load(specifier: string, attributes: Properties | undefined, parent: string, deferred: boolean): ModuleJob;
  resolve(specifier: unknown, parentURL: unknown, moduleURL: string): string;
}
let importHooks: ImportHooks | undefined;
// Not on the thread of `module.register`'s hooks, whose answers are promises.
let metaResolves = true;

// `import("x")` of a module the compiler loaded.
const dynamicImport = (url: string, make: () => ModuleJob, specifier: unknown, options: unknown, parent: string): unknown =>
  importHooks === undefined
    ? importModule((): ModuleJob => (url === "" ? undefined : moduleJobs[url]) ?? make(), specifier, parent)
    : dynamicImportComputed(specifier, options, parent);

// `import("name")` of a module that cannot be had.
const dynamicImportFailed = (code: string, message: string): never => {
  const error = new Error(message);
  (error as unknown as Properties).code = code;
  throw error;
};

// The import attributes in the options of an `import()` (ECMA-262 13.3.10.2,
// EvaluateImportCall, from step 9), undefined without any.
const importAttributes = (options: unknown): Properties | undefined => {
  if (options === undefined) {
    return undefined;
  }
  if (!isObject(options)) {
    throw new TypeError("The second argument to import() must be an object");
  }
  const attributes = (options as Properties).with;
  if (attributes === undefined) {
    return undefined;
  }
  if (!isObject(attributes)) {
    throw new TypeError("The 'with' option must be an object");
  }
  const found = __vela_native("createObject", null) as Properties;
  for (const key of enumerableKeys(attributes)) {
    const value = (attributes as Properties)[key];
    if (typeof value !== "string") {
      throw new TypeError("Import attribute value must be a string");
    }
    found[key] = value;
  }
  return found;
};

// `import()` in code of `vm`: Node's `importModuleDynamicallyCallback` is asked, once there is
// one. The compiler knows a script's host defined option, a symbol, by its place here.
type AskedImport = (option: symbol, specifier: string, phase: number, attributes: Properties, referrer: string) => unknown;
let askedImport: AskedImport | undefined;
const importOptions: symbol[] = [];
const importOptionIds = new Map<symbol, number>();
const importOptionId = (option: symbol): number => {
  let id = __vela_call(mapGet, importOptionIds, option);
  if (id === undefined) {
    id = importOptions.length;
    importOptions.push(option);
    __vela_call(mapSet, importOptionIds, option, id);
  }
  return id;
};

// What `vm` does for its modules, each known by its host defined option: it makes an
// `import.meta`, and hears of each one's namespace and initializer as it is linked.
interface VmModuleHooks {
  initializeImportMeta(option: symbol, meta: object): void;
  linked(option: symbol, namespace: object, init: () => unknown): void;
}
let vmModuleHooks: VmModuleHooks | undefined;
const vmImportMeta = (id: number): object => {
  const meta = __vela_native("createObject", null) as object;
  (vmModuleHooks as VmModuleHooks).initializeImportMeta(importOptions[id], meta);
  return meta;
};
const vmModuleLinked = (id: number, namespace: object, init: () => unknown): void => {
  (vmModuleHooks as VmModuleHooks).linked(importOptions[id], namespace, init);
};

const dynamicImportAsked = (specifier: unknown, options: unknown, id: number, referrer: string, phase: number): unknown => {
  try {
    const name = stringOf(specifier);
    const attributes = importAttributes(options) ?? (__vela_native("createObject", null) as Properties);
    return (askedImport as AskedImport)(importOptions[id], name, phase, attributes, referrer);
  } catch (error) {
    const promise = newPromise();
    rejectPromise(promise, error);
    return promise;
  }
};

// `import(x)` that the compiler could not load: `x` is not a string literal, or there was
// nothing by that name then. It is resolved from `parent`, the file it is written in, to the
// URL modules have their jobs by, and compiled as `import("url")`, which gives its job.
// `deferred`: it is `import.defer(x)`.
const dynamicImportComputed = (specifier: unknown, options: unknown, parent: string, deferred = false): unknown => {
  let name: string;
  let attributes: Properties | undefined;
  try {
    name = stringOf(specifier);
    attributes = importAttributes(options);
  } catch (error) {
    const promise = newPromise();
    rejectPromise(promise, error);
    return promise;
  }
  return importModule((): ModuleJob => {
    if (importHooks !== undefined) {
      return importHooks.load(name, attributes, parent, deferred);
    }
    const type = (attributes?.type as string | undefined) ?? "";
    const resolve = globalObject.__velaResolveImport;
    const evaluate = globalObject.__velaEvalCode;
    if (typeof resolve !== "function" || typeof evaluate !== "function") {
      throw new Error("import('" + name + "'): this host loads modules before the program runs");
    }
    // As text it is another module (`modules::TEXT`), and so is its deferred namespace's.
    const url = (resolve(name, parent, type, attributes) as string) + (type === "text" ? "\0text" : "") + (deferred ? "\0defer" : "");
    const given = type === "json" ? ", { with: { type: 'json' } }" : "";
    return moduleJobs[url] ?? evaluate("import(" + jsonText(url) + given + ")", "<import>.mjs") as ModuleJob;
  }, name, parent);
};

const dynamicImportDefer = (specifier: unknown, options: unknown, parent: string): unknown => dynamicImportComputed(specifier, options, parent, true);

// `import.source(x)`: the module the compiler makes for what `x` is, resolved, with this ending
// (`wasm::SOURCE`), has the object as its default export.
const dynamicImportSource = (specifier: unknown, options: unknown, parent: string): unknown => {
  let name: string;
  try {
    name = stringOf(specifier);
    importAttributes(options);
  } catch (error) {
    const promise = newPromise();
    rejectPromise(promise, error);
    return promise;
  }
  return importModule((): ModuleJob => {
    const resolve = globalObject.__velaResolveImport;
    const evaluate = globalObject.__velaEvalCode;
    if (typeof resolve !== "function" || typeof evaluate !== "function") {
      throw new Error("import.source('" + name + "'): this host loads modules before the program runs");
    }
    const url = (resolve(name, parent) as string) + "\0source";
    return moduleJobs[url] ?? evaluate("import(" + jsonText(url) + ")", "<import>.mjs") as ModuleJob;
  }, name, parent, true);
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
  if ((has & 1) !== 0 && metaResolves) {
    meta.resolve = function resolve(specifier: unknown, parentURL: unknown): string {
      if (importHooks !== undefined) {
        return importHooks.resolve(specifier, parentURL, url);
      }
      // A name the compiler resolved may be one of the `paths` of a tsconfig, which only it knows.
      if (parentURL === undefined && typeof specifier === "string" && ownFlags(resolved, specifier) >= 0) {
        return resolved[specifier];
      }
      const host = globalObject.__velaResolveFromMeta;
      return typeof host === "function"
        ? host(specifier, parentURL, url) as string
        : resolveModuleUrl(stringOf(specifier), url, resolved, filename);
    };
  }
  meta.url = url;
  return meta;
};

// `import.meta.resolve(specifier)` without Node's library: a URL as is, a path against the module's URL
// (whether or not the file exists, as in Node), a bare name as the loader resolved it.
function resolveModuleUrl(specifier: string, base: string, resolved: Record<string, string>, filename: string): string {
  if (ownFlags(resolved, specifier) >= 0) {
    return resolved[specifier];
  }
  if (hasScheme(specifier)) {
    return specifier;
  }
  const relative = specifier === "." || specifier === ".." || beginsWith(specifier, "./") || beginsWith(specifier, "../");
  if (!relative && !beginsWith(specifier, "/")) {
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
  const joined = beginsWith(path, "/") ? path : basePath.slice(0, __vela_call(stringLastIndexOf, basePath, "/") + 1) + path;
  const segments: string[] = [];
  const parts = __vela_native("split", joined, "/", undefined);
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
    const c = __vela_native("charCodeAt", text, i);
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
    const code = __vela_call(stringCodePointAt, char, 0) as number;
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
