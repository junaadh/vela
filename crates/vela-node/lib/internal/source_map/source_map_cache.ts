// Adapted from Node.js v26.12.1 lib/internal/source_map/source_map_cache.js
// and prepare_stack_trace.js (MIT, see crates/vela-node/LICENSE).
import { validateBoolean, validateObject } from 'node:internal/validators';
import { defaultPrepareStackTrace, setInternalPrepareStackTrace } from 'node:internal/errors';
import { SourceMap, type Payload } from 'node:internal/source_map/source_map';

const {
  ArrayPrototypeMap, JSONParse, ObjectFreeze, RegExpPrototypeExec, SafeMap,
  StringPrototypeIncludes, StringPrototypeStartsWith, StringPrototypeSplit,
} = primordials;

interface Options { nodeModules?: boolean; generatedCode?: boolean }
interface Support { enabled: boolean; nodeModules: boolean; generatedCode: boolean }
let support: Support = ObjectFreeze({ __proto__: null, enabled: false, nodeModules: false, generatedCode: false });
const maps = new SafeMap<string, SourceMap | undefined>();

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
  const text = readFileSync(path, 'utf8') as string;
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

function mapFrame(frame: unknown): unknown {
  if (typeof frame !== 'string') return frame;
  const parts = RegExpPrototypeExec(/^(?:(.*) \()?((?:file:)?\/.*):(\d+):(\d+)\)?$/, frame);
  if (!parts) return frame;
  const entry = lookup(parts[2], true)?.findEntry(+parts[3] - 1, +parts[4] - 1);
  if (!entry?.originalSource || entry.originalLine === undefined || entry.originalColumn === undefined) return frame;
  let file = entry.originalSource;
  if (StringPrototypeStartsWith(file, 'file:')) {
    try { file = require('node:url').fileURLToPath(file); } catch { return frame; }
  }
  const location = `${file}:${entry.originalLine + 1}:${entry.originalColumn + 1}`;
  return parts[1] ? `${parts[1]} (${location})` : location;
}
