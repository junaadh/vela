// Ported from Node.js v26.12.1, lib/worker_threads.js (MIT: see crates/vela-node/LICENSE).

import {
  getEnvironmentData,
  isInternalThread,
  isMainThread,
  parentPort as ownParentPort,
  resourceLimits,
  setEnvironmentData,
  SHARE_ENV,
  threadId,
  threadName,
  Worker,
  workerData as ownWorkerData,
} from 'node:internal/worker';
import { told } from 'node:internal/channel';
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
import { postMessageToThread } from 'node:internal/worker/messaging';

// The worker of the module hooks does not show its own to them.
const internal = told.__VELA_HOOKS_WORKER !== undefined;
const parentPort = internal ? null : ownParentPort;
const workerData = internal ? null : ownWorkerData;

export {
  BroadcastChannel,
  MessageChannel,
  MessagePort,
  isMarkedAsUntransferable,
  markAsUncloneable,
  markAsUntransferable,
  moveMessagePortToContext,
  receiveMessageOnPort,
  postMessageToThread,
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
  postMessageToThread,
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