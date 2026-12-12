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

// Runs the modules (`inits`, in evaluation order, the main one last; `awaits` says which
// await at their top level, `dependencies` what each imports, by position). A module
// none of whose dependencies is still running runs at its turn: to its end, or for one
// that awaits, to its first `await`. The others wait, and run once the last of those
// finishes, in evaluation order. A promise of the main module's completion value, in a
// one-element array; when it rejects, the run ends with its reason.
const evaluateModules = (inits: unknown[], awaits: boolean[], dependencies: number[][]): object => {
  const count = inits.length;
  const main = count - 1;
  const top = newPromise();
  __vela_native(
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
  // Per module: 0 not run, 1 running or waiting (asynchronously), 2 evaluated, 3 failed.
  const state: number[] = [];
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
        value = (inits[module] as Callable)();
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
    const promise = (inits[index] as Callable)();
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
    for (const dependency of dependencies[i]) {
      if (dependency < i && state[dependency] === 1) {
        waiting++;
        parents[dependency].push(i);
      }
    }
    pending[i] = waiting;
    if (waiting > 0) {
      state[i] = 1;
    } else if (awaits[i]) {
      start(i);
    } else {
      // A throw here ends the run, as it would without a top-level await.
      evaluated(i, (inits[i] as Callable)());
    }
  }
  return top;
};
