// Adapted from Node.js v26.12.1 lib/internal/source_map/source_map_cache.js
// and prepare_stack_trace.js (MIT, see crates/vela-node/LICENSE).
import { validateBoolean, validateObject } from 'node:internal/validators';
import { defaultPrepareStackTrace, setInternalPrepareStackTrace, type FrameParts } from 'node:internal/errors';
import { SourceMap, type Payload } from 'node:internal/source_map/source_map';
import { mapSources } from 'vela:eval';

const {
  ArrayPrototypeMap, JSONParse, ObjectFreeze, RegExpPrototypeExec, SafeMap,
  StringPrototypeEndsWith, StringPrototypeIncludes, StringPrototypeSlice, StringPrototypeStartsWith, StringPrototypeSplit,
} = primordials;
const { frameParts } = internalBinding('errors');

interface Options { nodeModules?: boolean; generatedCode?: boolean }
interface Support { enabled: boolean; nodeModules: boolean; generatedCode: boolean }
let support: Support = ObjectFreeze({ __proto__: null, enabled: false, nodeModules: false, generatedCode: false });
const maps = new SafeMap<string, SourceMap | undefined>();
/** Code that is not what its file has, by the file's path or the module's URL. */
const given = new SafeMap<string, string>();

/** Node's `maybeCacheSourceMap`: `code` runs as `name`, and may say where its source map is. */
export function noteCode(name: string, code: string): void {
  if (!support.enabled || !StringPrototypeIncludes(code, 'sourceMappingURL=')) return;
  const path = StringPrototypeStartsWith(name, 'file:') ? require('node:url').fileURLToPath(name) : name;
  given.set(path, code);
  maps.delete(path);
}

export function getSourceMapsSupport(): Support {
  return support;
}

export function setSourceMapsEnabled(enabled: boolean): void {
  setSourceMapsSupport(enabled, { nodeModules: enabled, generatedCode: enabled });
}

export function setSourceMapsSupport(enabled: boolean, options: Options = {}): void {
  validateBoolean(enabled, 'enabled');
  validateObject(options, 'options');
  const { nodeModules = false, generatedCode = false } = options;
  validateBoolean(nodeModules, 'options.nodeModules');
  validateBoolean(generatedCode, 'options.generatedCode');
  support = ObjectFreeze({ __proto__: null, enabled, nodeModules, generatedCode });
  mapSources(enabled);
  setInternalPrepareStackTrace(enabled ?
    (error, trace) => defaultPrepareStackTrace(error, ArrayPrototypeMap(trace, mapFrame)) :
    defaultPrepareStackTrace);
}

function absolutize(payload: Payload, base: string): void {
  if (payload.sections) {
    for (let i = 0; i < payload.sections.length; i++) absolutize(payload.sections[i].map, base);
  } else {
    const root = payload.sourceRoot || '';
    payload.sources = ArrayPrototypeMap(payload.sources, (source: string) => new URL(root + source, base).href);
    payload.sourceRoot = '';
  }
}

// Read only local files referenced by the entry script or a captured frame.
// A bad map must never mask the original exception.
function load(path: string): SourceMap | undefined {
  const { readFileSync } = require('node:fs');
  const { fileURLToPath, pathToFileURL } = require('node:url');
  let base = pathToFileURL(path).href;
  const text = given.get(path) ?? readFileSync(path, 'utf8') as string;
  const directive = /\/\/[#@]\s*sourceMappingURL=([^\s]+)/g;
  let url: string | undefined;
  let match;
  while ((match = RegExpPrototypeExec(directive, text)) !== null) url = match[1];
  if (!url) return;
  const data = RegExpPrototypeExec(/^data:application\/json(?:;charset=[^;,]+)?(;base64)?,([^,]*)/, url);
  let json: string;
  if (data) {
    json = data[1] ? Buffer.from(data[2], 'base64').toString() : data[2];
  } else {
    base = new URL(url, base).href;
    if (!StringPrototypeStartsWith(base, 'file:')) return;
    json = readFileSync(fileURLToPath(base), 'utf8') as string;
  }
  const payload: Payload = JSONParse(json);
  absolutize(payload, base);
  const lineLengths = ArrayPrototypeMap(StringPrototypeSplit(text, /[\n\u2028\u2029]/), (line: string) => line.length);
  return new SourceMap(payload, { lineLengths });
}

function lookup(name: string, frame: boolean): SourceMap | undefined {
  try {
    const path = StringPrototypeStartsWith(name, 'file:') ? require('node:url').fileURLToPath(name) : name;
    if (!support.nodeModules && StringPrototypeIncludes(path, '/node_modules/')) return;
    if (!maps.has(path) && support.enabled && (frame || path === process.argv[1])) {
      maps.set(path, undefined);
      maps.set(path, load(path));
    }
    return maps.get(path);
  } catch {
    return;
  }
}

export function findSourceMap(name: string): SourceMap | undefined {
  if (typeof name !== 'string' || StringPrototypeStartsWith(name, 'node:')) return;
  return lookup(name, false);
}

// A captured frame's text, at its place in the source it was made from.
function mapFrame(frame: unknown): unknown {
  const parts = typeof frame === 'number' ? frameParts(frame) as FrameParts | undefined : undefined;
  if (parts === undefined) return frame;
  const { 0: text, 4: name, 5: line, 6: column } = parts;
  if (name === null || line === null || column === null) return text;
  if (!StringPrototypeStartsWith(name, '/') && !StringPrototypeStartsWith(name, 'file:')) return text;
  const entry = lookup(name, true)?.findEntry(line - 1, column - 1);
  if (!entry?.originalSource || entry.originalLine === undefined || entry.originalColumn === undefined) return text;
  let file = entry.originalSource;
  if (StringPrototypeStartsWith(file, 'file:')) {
    try { file = require('node:url').fileURLToPath(file); } catch { return text; }
  }
  const location = `${file}:${entry.originalLine + 1}:${entry.originalColumn + 1}`;
  const place = `${name}:${line}:${column}`;
  if (StringPrototypeEndsWith(text, ` (${place})`)) {
    return `${StringPrototypeSlice(text, 0, -place.length - 2)}(${location})`;
  }
  return StringPrototypeEndsWith(text, place) ? StringPrototypeSlice(text, 0, -place.length) + location : text;
}
