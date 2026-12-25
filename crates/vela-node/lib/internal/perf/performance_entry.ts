// Ported from Node.js v26.12.1, lib/internal/perf/performance_entry.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import { codes } from 'node:internal/errors';
import { customInspectSymbol as kInspect, kEnumerableProperty } from 'node:internal/util';
import { validateThisInternalField } from 'node:internal/validators';
import { inspect } from 'node:internal/util/inspect';

const {
  ObjectDefineProperties,
  Symbol,
} = primordials;

const { ERR_ILLEGAL_CONSTRUCTOR } = codes;

/** What `inspect` gives a `customInspectSymbol` method. */
export interface InspectOptions {
  depth?: number | null;
}

const kName: unique symbol = Symbol('PerformanceEntry.Name') as typeof kName;
const kEntryType: unique symbol = Symbol('PerformanceEntry.EntryType') as typeof kEntryType;
const kStartTime: unique symbol = Symbol('PerformanceEntry.StartTime') as typeof kStartTime;
const kDuration: unique symbol = Symbol('PerformanceEntry.Duration') as typeof kDuration;
const kDetail: unique symbol = Symbol('NodePerformanceEntry.Detail') as typeof kDetail;
const kSkipThrow: unique symbol = Symbol('kSkipThrow') as typeof kSkipThrow;

function isPerformanceEntry(obj: unknown): obj is PerformanceEntry {
  return (obj as PerformanceEntry | null | undefined)?.[kName] !== undefined;
}

class PerformanceEntry {
  declare [kName]: string;
  declare [kEntryType]: string;
  declare [kStartTime]: number;
  declare [kDuration]: number;

  constructor(
    skipThrowSymbol: symbol | undefined = undefined,
    name: string | undefined = undefined,
    type: string | undefined = undefined,
    start: number | undefined = undefined,
    duration: number | undefined = undefined,
  ) {
    if (skipThrowSymbol !== kSkipThrow) {
      throw new ERR_ILLEGAL_CONSTRUCTOR();
    }

    this[kName] = name as string;
    this[kEntryType] = type as string;
    this[kStartTime] = start as number;
    this[kDuration] = duration as number;
  }

  get name(): string {
    validateThisInternalField(this, kName, 'PerformanceEntry');
    return this[kName];
  }

  get entryType(): string {
    validateThisInternalField(this, kEntryType, 'PerformanceEntry');
    return this[kEntryType];
  }

  get startTime(): number {
    validateThisInternalField(this, kStartTime, 'PerformanceEntry');
    return this[kStartTime];
  }

  get duration(): number {
    validateThisInternalField(this, kDuration, 'PerformanceEntry');
    return this[kDuration];
  }

  [kInspect](depth: number, options: InspectOptions): unknown {
    if (depth < 0) return this;

    const opts = {
      ...options,
      depth: options.depth == null ? null : options.depth - 1,
    };

    return `${this.constructor.name} ${inspect(this.toJSON(), opts)}`;
  }

  toJSON(): object {
    validateThisInternalField(this, kName, 'PerformanceEntry');
    return {
      name: this[kName],
      entryType: this[kEntryType],
      startTime: this[kStartTime],
      duration: this[kDuration],
    };
  }
}
ObjectDefineProperties(PerformanceEntry.prototype, {
  name: kEnumerableProperty,
  entryType: kEnumerableProperty,
  startTime: kEnumerableProperty,
  duration: kEnumerableProperty,
  toJSON: kEnumerableProperty,
});

function createPerformanceEntry(name: string, type: string, start: number, duration: number): PerformanceEntry {
  return new PerformanceEntry(kSkipThrow, name, type, start, duration);
}

/**
 * Node.js specific extension to PerformanceEntry.
 */
class PerformanceNodeEntry extends PerformanceEntry {
  declare [kDetail]?: object;
  /** What `timerify`'s was called with. */
  [argument: number]: unknown;

  get detail(): object | undefined {
    validateThisInternalField(this, kDetail, 'NodePerformanceEntry');
    return this[kDetail];
  }

  override toJSON(): object {
    validateThisInternalField(this, kName, 'PerformanceEntry');
    return {
      name: this[kName],
      entryType: this[kEntryType],
      startTime: this[kStartTime],
      duration: this[kDuration],
      detail: this[kDetail],
    };
  }
}

function createPerformanceNodeEntry(
  name: string,
  type: string,
  start: number,
  duration: number,
  detail?: object,
): PerformanceNodeEntry {
  const entry = new PerformanceNodeEntry(kSkipThrow, name, type, start, duration);

  entry[kDetail] = detail;

  return entry;
}

export {
  createPerformanceEntry,
  PerformanceEntry,
  isPerformanceEntry,
  PerformanceNodeEntry,
  createPerformanceNodeEntry,
  kSkipThrow,
};
