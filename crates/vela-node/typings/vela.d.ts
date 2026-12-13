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

declare const process: {
  platform: string;
  arch: string;
  env: Record<string, string | undefined>;
  cwd(): string;
  nextTick(callback: (...args: unknown[]) => void, ...args: unknown[]): void;
};
