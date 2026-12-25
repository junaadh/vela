// Vela's own, not a port: the garbage collections, for each that wants to hear of them (the
// observers of node:perf_hooks, the profilers of node:v8). The VM's list is emptied as it is
// read, so one reader gives all of them what it has.

import { takeCollections, trackCollections } from 'vela:node/performance';

const { ArrayPrototypeIndexOf, ArrayPrototypePush, ArrayPrototypeSlice, ArrayPrototypeSplice } = primordials;

/** The heap's bytes: all, those in use, and those outside. */
export interface HeapSizes {
  total: number;
  used: number;
  external: number;
}

export interface GarbageCollection {
  /** Nanoseconds from the process's start, and how many it took. */
  began: number;
  took: number;
  /** The program asked for it. */
  requested: boolean;
  before: HeapSizes;
  after: HeapSizes;
}

type Listener = (collection: GarbageCollection) => void;
const listeners: Listener[] = [];

const sizes = (numbers: Float64Array, at: number): HeapSizes =>
  ({ total: numbers[at], used: numbers[at + 1], external: numbers[at + 2] });

/** Tells the listeners of the collections since the last call. */
export function tellCollections(): void {
  if (listeners.length === 0) return;
  const numbers = takeCollections();
  if (numbers.length === 0) return;
  const told = ArrayPrototypeSlice(listeners);
  for (let i = 0; i < numbers.length; i += 9) {
    const collection: GarbageCollection = {
      began: numbers[i],
      took: numbers[i + 1],
      requested: numbers[i + 2] === 1,
      before: sizes(numbers, i + 3),
      after: sizes(numbers, i + 6),
    };
    for (let each = 0; each < told.length; each++) told[each](collection);
  }
}

/** `listener` hears of the collections from now on. */
export function listenToCollections(listener: Listener): void {
  tellCollections();
  ArrayPrototypePush(listeners, listener);
  trackCollections(true);
}

/** Tells of those until now, and then `listener` hears of no more. */
export function ignoreCollections(listener: Listener): void {
  tellCollections();
  const at = ArrayPrototypeIndexOf(listeners, listener);
  if (at !== -1) ArrayPrototypeSplice(listeners, at, 1);
  if (listeners.length === 0) trackCollections(false);
}
