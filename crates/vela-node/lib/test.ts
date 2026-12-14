// Ported from Node.js v26.12.1, lib/test.js (MIT: see crates/vela-node/LICENSE).

import { register } from 'node:internal/test_runner/assert';
import {
  test,
  suite,
  before,
  after,
  beforeEach,
  afterEach,
  getTestContext,
} from 'node:internal/test_runner/harness';
import { MockTracker } from 'node:internal/test_runner/mock/mock';
import { run } from 'node:internal/test_runner/runner';
import {
  setDefaultSnapshotSerializers,
  setResolveSnapshotPath,
} from 'node:internal/test_runner/snapshot';

const {
  ObjectAssign,
  ObjectDefineProperty,
} = primordials;

const describe = suite;
const it = test;

let lazyMock: MockTracker | undefined;
let lazySnapshot: {
  setDefaultSnapshotSerializers: typeof setDefaultSnapshotSerializers;
  setResolveSnapshotPath: typeof setResolveSnapshotPath;
} | undefined;
let lazyAssert: { register: typeof register } | undefined;

function getMock(): MockTracker {
  if (lazyMock === undefined) {
    lazyMock = new MockTracker();
  }
  return lazyMock;
}

function getSnapshot() {
  if (lazySnapshot === undefined) {
    lazySnapshot = {
      setDefaultSnapshotSerializers,
      setResolveSnapshotPath,
    };
  }
  return lazySnapshot;
}

function getAssert() {
  if (lazyAssert === undefined) {
    lazyAssert = { register };
  }
  return lazyAssert;
}

const mock = getMock();
const snapshot = getSnapshot();
const assert = getAssert();

ObjectAssign(test, {
  after,
  afterEach,
  before,
  beforeEach,
  describe,
  getTestContext,
  it,
  run,
  suite,
  test,
});

ObjectDefineProperty(test, 'mock', {
  __proto__: null,
  configurable: true,
  enumerable: true,
  get: getMock,
});

ObjectDefineProperty(test, 'snapshot', {
  __proto__: null,
  configurable: true,
  enumerable: true,
  get: getSnapshot,
});

ObjectDefineProperty(test, 'assert', {
  __proto__: null,
  configurable: true,
  enumerable: true,
  get: getAssert,
});

export default test;
export {
  test as 'module.exports',
  after,
  afterEach,
  assert,
  before,
  beforeEach,
  describe,
  getTestContext,
  it,
  mock,
  run,
  snapshot,
  suite,
  test,
};
