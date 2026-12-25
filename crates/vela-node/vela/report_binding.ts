// Ported from Node.js v26.12.1, src/node_report_module.cc and node_report.cc (MIT: see
// crates/vela-node/LICENSE): `internalBinding('report')`. The host writes the report (src/report.rs);
// here is what only JavaScript can tell it.

import { watchedFiles } from 'vela:node/fs_event_wrap';
import { isOn, make, name, rename, turn, write } from 'vela:node/report';
import { writeString } from 'vela:node/process';
import { giveReport, reportTrigger } from 'vela:node/worker_start';

const {
  ArrayPrototypePush,
  ObjectKeys,
  String,
  SymbolPrototypeToString,
} = primordials;

/** Places in the host's `SWITCHES` and `NAMES`. */
const kCompact = 0;
const kExcludeNetwork = 1;
const kExcludeEnv = 2;
const kOnFatalError = 3;
const kOnSignal = 4;
const kOnUncaughtException = 5;
const kDirectory = 0;
const kFilename = 1;
const kSignal = 2;

type Properties = Record<string, unknown>;

function isObject(value: unknown): value is Properties {
  return (typeof value === 'object' && value !== null) || typeof value === 'function';
}

/** `ErrorToString`: undefined when there is nothing to show, or reading it throws. */
function stackOf(error: unknown): string | undefined {
  if (typeof error === 'symbol') return SymbolPrototypeToString(error);
  if (!isObject(error)) return String(error);
  try {
    const { stack } = error;
    return typeof stack === 'string' ? stack : undefined;
  } catch {
    return undefined;
  }
}

/** The stack of `error`, then its other properties: each a name and a value. */
function described(error: unknown): string[] | undefined {
  const stack = stackOf(error);
  if (stack === undefined) return undefined;
  const told = [stack];
  if (!isObject(error)) return told;
  let keys: string[];
  try {
    keys = ObjectKeys(error);
  } catch {
    return told;
  }
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    if (key === 'stack' || key === 'message') continue;
    try {
      // As `ToString`, which throws for a symbol.
      const value = `${error[key]}`;
      ArrayPrototypePush(told, key, value);
    } catch {
      // Left out, as in Node.
    }
  }
  return told;
}

/** The file's name, or '' when it could not be written. */
export function writeReport(event: string, trigger: string, file: string | null | undefined, error: unknown): string {
  const { 0: filename, 1: words } = write(event, trigger, file ?? undefined, described(error), watchedFiles());
  writeString(2, words);
  return filename;
}

/** For an uncaught error: writes the report, and gives what Node prints of it on stderr. */
export function reportUncaught(error: unknown): string {
  let event = 'Exception';
  if (isObject(error) && !error.stack && error.message !== undefined && error.name !== undefined) event = String(error.message);
  return write(event, 'Exception', undefined, described(error), watchedFiles())[1];
}

export function getReport(error: unknown): string {
  return make('JavaScript API', 'GetReport', described(error), watchedFiles(), undefined);
}

/** In a worker named `worker`: gives its parent the report that it `asked` for, of a script that runs at `places`. */
export function giveSubreport(asked: number, worker: string, places: string[] | undefined): void {
  giveReport(make(`Worker thread subreport [${worker}]`, reportTrigger(asked), undefined, watchedFiles(), places));
}

export const getCompact = (): boolean => isOn(kCompact);
export const setCompact = (on: boolean): void => turn(kCompact, on);
export const getExcludeNetwork = (): boolean => isOn(kExcludeNetwork);
export const setExcludeNetwork = (on: boolean): void => turn(kExcludeNetwork, on);
export const getExcludeEnv = (): boolean => isOn(kExcludeEnv);
export const setExcludeEnv = (on: boolean): void => turn(kExcludeEnv, on);
export const shouldReportOnFatalError = (): boolean => isOn(kOnFatalError);
export const setReportOnFatalError = (on: boolean): void => turn(kOnFatalError, on);
export const shouldReportOnSignal = (): boolean => isOn(kOnSignal);
export const setReportOnSignal = (on: boolean): void => turn(kOnSignal, on);
export const shouldReportOnUncaughtException = (): boolean => isOn(kOnUncaughtException);
export const setReportOnUncaughtException = (on: boolean): void => turn(kOnUncaughtException, on);
export const getDirectory = (): string => name(kDirectory);
export const setDirectory = (directory: string): void => rename(kDirectory, directory);
export const getFilename = (): string => name(kFilename);
export const setFilename = (filename: string): void => rename(kFilename, filename);
export const getSignal = (): string => name(kSignal);
export const setSignal = (signal: string): void => rename(kSignal, signal);
