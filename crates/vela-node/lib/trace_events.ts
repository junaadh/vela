// Ported from Node.js v26.12.1, lib/trace_events.js (MIT: see crates/vela-node/LICENSE).

import { codes } from 'node:internal/errors';
import { getOptionValue } from 'node:internal/options';
import { validateObject, validateStringArray } from 'node:internal/validators';
import { checkWrite } from 'vela:node/permission';

const {
  ArrayFrom,
  ArrayPrototypeJoin,
  SafeMap,
  SafeSet,
  StringPrototypeReplaceAll,
  TypeError,
} = primordials;

const {
  ERR_TRACE_EVENTS_CATEGORY_REQUIRED,
} = codes;

const enabledCounts = new SafeMap<string, number>();

export interface CreateTracingOptions {
  categories: string[];
}

/** `GetTraceFilePath` (src/tracing/trace_event_helper.cc) of the first file. */
function traceFile(): string {
  const pattern = `${getOptionValue('--trace-event-file-pattern')}`;
  return StringPrototypeReplaceAll(StringPrototypeReplaceAll(pattern, '${pid}', `${process.pid}`), '${rotation}', '1');
}

export class Tracing {
  #categories: string[];
  #enabled = false;

  constructor(categories: string[]) {
    this.#categories = categories;
  }

  enable(): void {
    if (this.#enabled) return;
    this.#enabled = true;
    // `NodeCategorySet::Enable` (src/node_trace_events.cc) asks for the file it would write.
    checkWrite(traceFile());
    for (let i = 0; i < this.#categories.length; i++) {
      const cat = this.#categories[i];
      enabledCounts.set(cat, (enabledCounts.get(cat) ?? 0) + 1);
    }
  }

  disable(): void {
    if (!this.#enabled) return;
    this.#enabled = false;
    for (let i = 0; i < this.#categories.length; i++) {
      const cat = this.#categories[i];
      const next = (enabledCounts.get(cat) ?? 1) - 1;
      if (next <= 0) {
        enabledCounts.delete(cat);
      } else {
        enabledCounts.set(cat, next);
      }
    }
  }

  get enabled(): boolean {
    return this.#enabled;
  }

  get categories(): string {
    return ArrayPrototypeJoin(this.#categories, ',');
  }
}

export function createTracing(options: CreateTracingOptions): Tracing {
  validateObject(options, 'options');
  validateStringArray(options.categories, 'options.categories');
  if (options.categories.length <= 0) {
    if (ERR_TRACE_EVENTS_CATEGORY_REQUIRED) {
      throw new ERR_TRACE_EVENTS_CATEGORY_REQUIRED();
    }
    const err = new TypeError('At least one category is required') as TypeError & { code?: string };
    err.code = 'ERR_TRACE_EVENTS_CATEGORY_REQUIRED';
    throw err;
  }
  const unique = ArrayFrom(new SafeSet(options.categories));
  return new Tracing(unique);
}

export function getEnabledCategories(): string | undefined {
  if (enabledCounts.size === 0) return undefined;
  const cats: string[] = [];
  enabledCounts.forEach((_count, cat) => {
    cats.push(cat);
  });
  return ArrayPrototypeJoin(cats, ',');
}

const traceEventsExports = {
  createTracing,
  getEnabledCategories,
};

export { traceEventsExports as 'module.exports' };
export default traceEventsExports;
