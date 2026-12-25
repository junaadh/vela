// Ported from Node.js v26.12.1, lib/internal/test_runner/tests_stream.js
// (MIT: see crates/vela-node/LICENSE).

import Readable from 'node:internal/streams/readable';

const {
  ArrayPrototypePush,
  ArrayPrototypeShift,
  ArrayPrototypeSlice,
  NumberMAX_SAFE_INTEGER,
  Symbol,
} = primordials;

export interface TestLocation {
  line?: number;
  column?: number;
  file?: string;
}

export interface TestDetails {
  duration_ms?: number;
  error?: unknown;
  type?: string;
  passed?: boolean;
  attempt?: number;
  classname?: string;
}

export interface TestDirective {
  skip?: string | boolean;
  todo?: string | boolean;
  expectFailure?: string | boolean;
}

export interface TestEvent {
  type: string;
  data: Record<string, unknown>;
}

const kEmitMessage = Symbol('kEmitMessage');

class TestsStream extends Readable {
  #buffer: (TestEvent | null)[];
  #canPush: boolean;

  constructor() {
    super({
      objectMode: true,
      highWaterMark: NumberMAX_SAFE_INTEGER,
    });
    this.#buffer = [];
    this.#canPush = true;
  }

  _read(): void {
    this.#canPush = true;

    while (this.#buffer.length > 0) {
      const obj = ArrayPrototypeShift(this.#buffer);

      if (!this.#tryPush(obj ?? null)) {
        return;
      }
    }
  }

  fail(
    nesting: number,
    loc: TestLocation | undefined,
    testNumber: number,
    name: string,
    details: TestDetails,
    directive: TestDirective | undefined,
    testId: number | undefined,
    parentId: number | undefined,
    tags: readonly string[],
  ): void {
    this[kEmitMessage]('test:fail', {
      __proto__: null,
      name,
      nesting,
      testNumber,
      testId,
      parentId,
      details,
      tags: ArrayPrototypeSlice(tags),
      ...(details.classname ? { __proto__: null, classname: details.classname } : {}),
      ...loc,
      ...directive,
    });
  }

  ok(
    nesting: number,
    loc: TestLocation | undefined,
    testNumber: number,
    name: string,
    details: TestDetails,
    directive: TestDirective | undefined,
    testId: number | undefined,
    parentId: number | undefined,
    tags: readonly string[],
  ): void {
    this[kEmitMessage]('test:pass', {
      __proto__: null,
      name,
      nesting,
      testNumber,
      testId,
      parentId,
      details,
      tags: ArrayPrototypeSlice(tags),
      ...(details.classname ? { __proto__: null, classname: details.classname } : {}),
      ...loc,
      ...directive,
    });
  }

  complete(
    nesting: number,
    loc: TestLocation | undefined,
    testNumber: number,
    name: string,
    details: TestDetails,
    directive: TestDirective | undefined,
    testId: number | undefined,
    parentId: number | undefined,
    tags: readonly string[],
  ): void {
    this[kEmitMessage]('test:complete', {
      __proto__: null,
      name,
      nesting,
      testNumber,
      testId,
      parentId,
      details,
      tags: ArrayPrototypeSlice(tags),
      ...loc,
      ...directive,
    });
  }

  plan(nesting: number, loc: TestLocation | undefined, count: number): void {
    this[kEmitMessage]('test:plan', {
      __proto__: null,
      nesting,
      count,
      ...loc,
    });
  }

  getSkip(reason: string | boolean | undefined = undefined): TestDirective {
    return { skip: reason ?? true };
  }

  getTodo(reason: string | boolean | undefined = undefined): TestDirective {
    return { todo: reason ?? true };
  }

  getXFail(expectation: string | boolean | undefined = undefined): TestDirective {
    return { expectFailure: expectation ?? true };
  }

  enqueue(
    nesting: number,
    loc: TestLocation | undefined,
    name: string,
    type: string,
    testId: number | undefined,
    parentId: number | undefined,
    tags: readonly string[],
  ): void {
    this[kEmitMessage]('test:enqueue', {
      __proto__: null,
      nesting,
      name,
      type,
      testId,
      parentId,
      tags: ArrayPrototypeSlice(tags),
      ...loc,
    });
  }

  dequeue(
    nesting: number,
    loc: TestLocation | undefined,
    name: string,
    type: string,
    testId: number | undefined,
    parentId: number | undefined,
    tags: readonly string[],
  ): void {
    this[kEmitMessage]('test:dequeue', {
      __proto__: null,
      nesting,
      name,
      type,
      testId,
      parentId,
      tags: ArrayPrototypeSlice(tags),
      ...loc,
    });
  }

  start(
    nesting: number,
    loc: TestLocation | undefined,
    name: string,
    testId: number | undefined,
    parentId: number | undefined,
    tags: readonly string[],
  ): void {
    this[kEmitMessage]('test:start', {
      __proto__: null,
      nesting,
      name,
      testId,
      parentId,
      tags: ArrayPrototypeSlice(tags),
      ...loc,
    });
  }

  log(
    nesting: number,
    loc: TestLocation | undefined,
    message: string,
    data: unknown,
    name: string,
    testId: number | undefined,
    parentId: number | undefined,
  ): void {
    this[kEmitMessage]('test:log', {
      __proto__: null,
      name,
      nesting,
      testId,
      parentId,
      message,
      data,
      ...loc,
    });
  }

  diagnostic(nesting: number, loc: TestLocation | undefined, message: string, level = 'info'): void {
    this[kEmitMessage]('test:diagnostic', {
      __proto__: null,
      nesting,
      message,
      level,
      ...loc,
    });
  }

  coverage(nesting: number, loc: TestLocation | undefined, summary: unknown): void {
    this[kEmitMessage]('test:coverage', {
      __proto__: null,
      nesting,
      summary,
      ...loc,
    });
  }

  summary(
    nesting: number,
    file: string | undefined,
    success: boolean,
    counts: Record<string, number>,
    duration_ms: number,
  ): void {
    this[kEmitMessage]('test:summary', {
      __proto__: null,
      success,
      counts,
      duration_ms,
      file,
    });
  }

  interrupted(tests: unknown[]): void {
    this[kEmitMessage]('test:interrupted', {
      __proto__: null,
      tests,
    });
  }

  end(): void {
    this.#tryPush(null);
  }

  /** The events of watch mode come without data. */
  [kEmitMessage](type: string, data?: Record<string, unknown>): void {
    this.emit(type, data);
    this.#tryPush({ type, data: data! });
  }

  #tryPush(message: TestEvent | null): boolean {
    if (this.#canPush) {
      this.#canPush = this.push(message);
    } else {
      ArrayPrototypePush(this.#buffer, message);
    }

    return this.#canPush;
  }
}

export { TestsStream, kEmitMessage };
