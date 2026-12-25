// Ported from Node.js v26.12.1, lib/internal/bench_runner/reporter/json.js
// (MIT: see crates/vela-node/LICENSE).

import { isError } from 'node:internal/util';
import type { BenchRecord } from 'node:internal/bench_runner/benchmarks_stream';

const {
  ArrayIsArray,
  ArrayPrototypePush,
  JSONStringify,
  ObjectKeys,
  SafeWeakSet,
  String,
} = primordials;

function toJSONValue(value: unknown, seen: WeakSet<object>): unknown {
  if (typeof value === 'bigint') return String(value);
  if (value === null || typeof value !== 'object') return value;
  if (seen.has(value)) return '[Circular]';
  seen.add(value);

  const result = { __proto__: null } as { [key: string]: unknown };
  if (isError(value)) {
    const { name, message, stack, code, cause, errors } =
      value as Error & { code?: unknown; cause?: unknown; errors?: unknown };
    result.name = name;
    result.message = message;
    result.stack = stack;
    result.code = code;
    if (cause !== undefined) {
      result.cause = toJSONValue(cause, seen);
    }
    if (errors !== undefined) {
      result.errors = toJSONValue(errors, seen);
    }
    return result;
  }

  if (ArrayIsArray(value)) {
    const list: unknown[] = [];
    for (let i = 0; i < value.length; i++) {
      ArrayPrototypePush(list, toJSONValue(value[i], seen));
    }
    return list;
  }

  const keys = ObjectKeys(value);
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    result[key] = toJSONValue((value as Record<string, unknown>)[key], seen);
  }
  return result;
}

function stringify(record: BenchRecord | undefined): string {
  return JSONStringify(record === undefined ? null :
    toJSONValue(record, new SafeWeakSet()));
}

export default async function* jsonReporter(source: AsyncIterable<BenchRecord>): AsyncGenerator<string, void, void> {
  for await (const record of source) {
    yield `${stringify(record)}\n`;
  }
}
