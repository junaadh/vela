// Ported from Node.js v26.12.1, lib/worker_threads.js (MIT: see crates/vela-node/LICENSE).

import {
  getEnvironmentData,
  isInternalThread,
  isMainThread,
  parentPort,
  resourceLimits,
  setEnvironmentData,
  SHARE_ENV,
  threadId,
  threadName,
  Worker,
  workerData,
} from 'node:internal/worker';
import {
  BroadcastChannel,
  MessageChannel,
  MessagePort,
  isMarkedAsUntransferable,
  markAsUncloneable,
  markAsUntransferable,
  moveMessagePortToContext,
  receiveMessageOnPort,
} from 'node:internal/worker/io';

export {
  BroadcastChannel,
  MessageChannel,
  MessagePort,
  isMarkedAsUntransferable,
  markAsUncloneable,
  markAsUntransferable,
  moveMessagePortToContext,
  receiveMessageOnPort,
  isMainThread,
  isInternalThread,
  threadId,
  threadName,
  resourceLimits,
  SHARE_ENV,
  Worker,
  parentPort,
  workerData,
  getEnvironmentData,
  setEnvironmentData,
};

const workerThreadsExports = {
  isMainThread,
  isInternalThread,
  MessagePort,
  MessageChannel,
  BroadcastChannel,
  moveMessagePortToContext,
  markAsUntransferable,
  markAsUncloneable,
  isMarkedAsUntransferable,
  receiveMessageOnPort,
  resourceLimits,
  threadId,
  threadName,
  SHARE_ENV,
  Worker,
  parentPort,
  workerData,
  getEnvironmentData,
  setEnvironmentData,
};

export { workerThreadsExports as 'module.exports' };
export default workerThreadsExports;