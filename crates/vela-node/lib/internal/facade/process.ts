// What an ES module may import from `node:process` by name beyond its own exports: members it
// loads only when asked for (see `builtin_facade` in vela-front). Node's facade reads all.
import builtin from 'node:process';

export * from 'node:process';
export { default } from 'node:process';
export const {
  _events,
  _eventsCount,
  _exiting,
  _getActiveHandles,
  _getActiveRequests,
  _kill,
  _maxListeners,
  _rawDebug,
  addUncaughtExceptionCaptureCallback,
  availableMemory,
  binding,
  constrainedMemory,
  cpuUsage,
  dlopen,
  domain,
  execve,
  exitCode,
  finalization,
  allowedNodeEnvironmentFlags,
  getActiveResourcesInfo,
  getBuiltinModule,
  hasUncaughtExceptionCaptureCallback,
  loadEnvFile,
  noProcessWarnings,
  reallyExit,
  ref,
  report,
  resourceUsage,
  setUncaughtExceptionCaptureCallback,
  threadCpuUsage,
  unref,
} = builtin;
