// What the ported modules see that Node's typings do not give: Vela's host modules
// (Node's `internalBinding`), and `process` as the prelude makes it.

declare module 'vela:node/process' {
  export function platform(): string;
  export function arch(): string;
  export function cwd(): string;
  /** The environment as `[name, value, name, value, ...]`. */
  export function environment(): string[];
}

// Node's code writes descriptors as `{ __proto__: null, ... }`, so no
// `Object.prototype.get` a program adds can make one an accessor.
interface PropertyDescriptor {
  __proto__?: null;
}

// What Node's typings leave out: the safe classes primordials.js makes, and V8's
// additions to `Error`.
declare namespace primordials {
  export const SafeMap: MapConstructor;
  export const SafeSet: SetConstructor;
  export const SafeWeakMap: WeakMapConstructor;
  export const SafeWeakSet: WeakSetConstructor;
  export const SafeArrayIterator: new <T>(array: T[]) => IterableIterator<T>;
  export const SafeStringIterator: new (string: string) => IterableIterator<string>;
  export const AsyncFunctionPrototype: object;
  export const AsyncGeneratorFunctionPrototype: object;
  export const GeneratorFunctionPrototype: object;
}

interface ErrorConstructor {
  stackTraceLimit: number;
  captureStackTrace(target: object, constructorOpt?: Function): void;
}

// Node's `internalBinding`, for the bindings the prelude gives (see its bindings.ts);
// Node's typings give their types.
interface VelaInternalBindings {
  types: import('./internalBinding/types').TypesBinding;
  errors: {
    /** V8's SetPrepareStackTraceCallback. The trace is the frames' text for now. */
    setPrepareStackTraceCallback(callback: (global: object, error: Error, trace: string[]) => unknown): void;
  };
}
declare function internalBinding<T extends keyof VelaInternalBindings>(binding: T): VelaInternalBindings[T];

// Node's internal `require`: a built-in module, run the first time it is asked for (its
// namespace object). Only for the built-in sources, and only with a literal name.
declare function require(id: string): unknown;

declare module 'vela:node/os' {
  /** Node's `internalBinding('constants').os.signals`: name to number. */
  export function signals(): Record<string, number>;
}

declare const process: {
  platform: string;
  arch: string;
  env: Record<string, string | undefined>;
  cwd(): string;
  nextTick(callback: (...args: unknown[]) => void, ...args: unknown[]): void;
};
