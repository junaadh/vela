// `vela:build_run`: does what a build file says, in the `vela` that evaluated it.

import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, globSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { dirname, isAbsolute, join, relative, resolve } from 'node:path';
import { declarable, plan } from 'vela:build';
import type { Asked, Generator, Plan, StepGiven, Task } from 'vela:build';
import { takeDependencies } from 'vela:node/process';

const {
  ArrayIsArray,
  ArrayPrototypeFilter,
  ArrayPrototypeJoin,
  ArrayPrototypeMap,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ArrayPrototypeSort,
  Error,
  JSONParse,
  JSONStringify,
  NumberIsFinite,
  ObjectEntries,
  ObjectGetPrototypeOf,
  ObjectKeys,
  ObjectPrototype,
  RegExpPrototypeExec,
  SafeMap,
  SafeSet,
  String,
  StringPrototypeIncludes,
  StringPrototypeSlice,
  StringPrototypeStartsWith,
  encodeURIComponent,
} = primordials;

/** What `cli/build.rs` asks. */
export interface Request extends Asked {
  /** The build file. */
  readonly file: string;
  readonly version: string;
  /** PATH of a step: the package's `node_modules/.bin` folders first. */
  readonly path: string;
}

/** And is told. */
export interface Outcome {
  readonly problems: readonly string[];
  readonly code: number;
}

/** A file and the hash of its content. */
type Hashed = [string, string];
/** What a function read, to see whether it would read the same. */
type Read = { read: string; hash: string } | { glob: readonly string[]; found: Hashed[] };

/** What is kept of a step that ran, in `.vela/cache`. */
interface Kept {
  key: string;
  reads: Read[];
  outputs: Hashed[];
  /** What a step that needs this one puts in its own key. */
  stamp: string;
}

/** A step or executable that could not be done, and why. */
class Failed extends Error {
  readonly code: number;
  constructor(message: string, code = 1) {
    super(message);
    this.code = code;
  }
}

const MAGIC = /[*?[{]/;

const hash = (content: string | Uint8Array): string => createHash('sha256').update(content).digest('hex') as string;

/** A file's hash, or a text that is none. */
const hashed = (path: string): string => {
  try {
    return hash(readFileSync(path) as Uint8Array);
  } catch {
    return 'absent';
  }
};

const isFolder = (path: string): boolean => statSync(path, { throwIfNoEntry: false })?.isDirectory() === true;

/** The files of a folder, and of those in it. */
function inside(folder: string, files: SafeSet<string>): void {
  const names = readdirSync(folder) as string[];
  for (let i = 0; i < names.length; i++) {
    const name = names[i]!;
    if (name === 'node_modules' || name === '.vela' || name === '.git') continue;
    const path = join(folder, name);
    if (isFolder(path)) inside(path, files);
    else files.add(path);
  }
}

/** What matches `pattern`, a path or a glob. */
function matches(pattern: string): string[] {
  if (RegExpPrototypeExec(MAGIC, pattern) === null) return existsSync(pattern) ? [relative('.', pattern) || '.'] : [];
  const dependencies = StringPrototypeIncludes(pattern, 'node_modules');
  return globSync(pattern, { exclude: (path: string) => !dependencies && StringPrototypeIncludes(path, 'node_modules') }) as string[];
}

/** The files that the patterns name, sorted: a folder stands for all in it. */
function files(patterns: readonly string[]): string[] {
  const found = new SafeSet<string>();
  for (let i = 0; i < patterns.length; i++) {
    const paths = matches(patterns[i]!);
    for (let j = 0; j < paths.length; j++) {
      if (isFolder(paths[j]!)) inside(paths[j]!, found);
      else found.add(paths[j]!);
    }
  }
  return ArrayPrototypeSort([...found]);
}

const withHashes = (paths: readonly string[]): Hashed[] =>
  ArrayPrototypeMap(paths, (path: string): Hashed => [path, hashed(path)]);

/** `glob` and `read` of a function of the build file, which tell `seen` of what they read. */
function reading(seen: (read: Read) => void, own: SafeSet<string>): Pick<StepGiven, 'glob' | 'read'> {
  return {
    glob: async (pattern) => {
      const patterns = typeof pattern === 'string' ? [pattern] : pattern;
      const found = files(patterns);
      seen({ glob: patterns, found: withHashes(ArrayPrototypeFilter(found, (path: string) => !own.has(path))) });
      return found;
    },
    read: async (path) => {
      const content = readFileSync(path, 'utf8') as string;
      seen({ read: path, hash: hashed(path) });
      return content;
    },
  };
}

/** Whether a function would read what it read before. */
function unchanged(reads: readonly Read[], own: SafeSet<string>): boolean {
  for (let i = 0; i < reads.length; i++) {
    const read = reads[i]!;
    if ('read' in read) {
      if (hashed(read.read) !== read.hash) return false;
    } else {
      const found = withHashes(ArrayPrototypeFilter(files(read.glob), (path: string) => !own.has(path)));
      if (JSONStringify(found) !== JSONStringify(read.found)) return false;
    }
  }
  return true;
}

/** Writes a module in a folder git does not see. One that is as it was stays, so that nothing which
 * watches it runs again. */
function generated(name: string, text: string): void {
  const path = `.vela/gen/${name}.ts`;
  if (existsSync(path) && readFileSync(path, 'utf8') === text) return;
  own(dirname(path));
  writeFileSync(path, text);
}

/** Makes a folder of `.vela`. */
function own(folder: string): void {
  mkdirSync(folder, { recursive: true });
  if (!existsSync('.vela/.gitignore')) writeFileSync('.vela/.gitignore', '*\n');
}

/** Why `value` is not JSON, from `at`: `undefined` if it is. */
function notJson(value: unknown, at: string, above: SafeSet<object>): string | undefined {
  if (value === null || typeof value === 'boolean' || typeof value === 'string') return undefined;
  if (typeof value === 'number') return NumberIsFinite(value) ? undefined : at;
  if (typeof value !== 'object' || above.has(value)) return at;
  const list = ArrayIsArray(value);
  const prototype = ObjectGetPrototypeOf(value);
  if (!list && prototype !== ObjectPrototype && prototype !== null) return at;
  above.add(value);
  const keys = list ? undefined : ObjectKeys(value);
  const length = keys === undefined ? (value as unknown[]).length : keys.length;
  for (let i = 0; i < length; i++) {
    const key = keys === undefined ? i : keys[i]!;
    const wrong = notJson((value as Record<string, unknown>)[key], keys === undefined ? `${at}[${key}]` : `${at}.${key}`, above);
    if (wrong !== undefined) return wrong;
  }
  above.delete(value);
  return undefined;
}

async function generate(name: string, make: Generator, given: StepGiven): Promise<void> {
  const at = `generate['${name}']`;
  let made: unknown;
  try {
    made = await make(given);
  } catch (error) {
    throw new Failed(`${at}: ${describe(error)}`);
  }
  if (typeof made !== 'object' || made === null || ArrayIsArray(made)) throw new Failed(`${at} did not return an object`);
  const entries = ObjectEntries(made as Record<string, unknown>);
  let text = '// Made by `vela build` from generate in build.ts.\n';
  for (let i = 0; i < entries.length; i++) {
    const field = entries[i]![0];
    if (!declarable(field)) throw new Failed(`${at}.${field}: a module cannot export this name`);
    const wrong = notJson(entries[i]![1], `${at}.${field}`, new SafeSet());
    if (wrong !== undefined) throw new Failed(`${wrong} is not a JSON value`);
    text += `export const ${field} = ${JSONStringify(entries[i]![1])};\n`;
  }
  generated(StringPrototypeSlice(name, 1), entries.length === 0 ? `${text}export {};\n` : text);
}

const describe = (error: unknown): string =>
  error instanceof Error ? String(error.stack ?? error.message) : String(error);

/** The variables a step sees. */
function environment(names: readonly string[], path: string): Record<string, string> {
  const seen: Record<string, string> = { PATH: path };
  const all = ['HOME', 'TMPDIR', ...names];
  for (let i = 0; i < all.length; i++) {
    const value = process.env[all[i]!];
    if (value !== undefined && all[i] !== 'PATH') seen[all[i]!] = value;
  }
  return seen;
}

/** Runs `action` with no variables but `seen`. */
async function withOnly(seen: Record<string, string>, action: () => unknown): Promise<void> {
  const all = { ...process.env };
  const set = (values: Record<string, string | undefined>): void => {
    const there = ObjectKeys(process.env);
    for (let i = 0; i < there.length; i++) delete process.env[there[i]!];
    const entries = ObjectEntries(values);
    for (let i = 0; i < entries.length; i++) process.env[entries[i]![0]] = entries[i]![1];
  };
  set(seen);
  try {
    await action();
  } finally {
    set(all);
  }
}

/** Runs a command in the package's folder, its output with the build's. */
function command(program: string, args: readonly string[], env: Record<string, string | undefined>, at: string): void {
  const ran = spawnSync(program, args, { env, stdio: 'inherit' });
  if (ran.error !== undefined) throw new Failed(`${at}: cannot run ${program}: ${ran.error.message}`);
  if (ran.signal !== null) throw new Failed(`${at}: ${program} was ended by ${ran.signal}`);
  if (ran.status !== 0) throw new Failed(`${at}: ${program} ended with code ${ran.status}`);
}

/** One run of the plan. */
class Run {
  /** The build file and the files it imports: part of what a function is. */
  readonly sources: Hashed[];
  /** The files loaded since, by functions. */
  readonly later: string[] = [];
  private readonly known = new SafeSet<string>();
  /** By task, what a step that needs it puts in its key. */
  readonly stamps = new SafeMap<Task, string>();

  constructor(readonly request: Request, readonly plan: Plan) {
    this.known.add(resolve(request.file));
    this.loaded();
    this.sources = withHashes(ArrayPrototypeSort([...this.known]));
    this.later.length = 0;
  }

  /** Takes note of the files loaded since the last time, and gives those of this run's functions. */
  loaded(): string[] {
    const made = `${resolve('.vela')}/`;
    const loaded = takeDependencies();
    for (let i = 0; i < loaded.length; i++) {
      const path = loaded[i]!;
      if (!isAbsolute(path) || StringPrototypeStartsWith(path, made) || this.known.has(path)) continue;
      this.known.add(path);
      ArrayPrototypePush(this.later, path);
    }
    return this.later;
  }

  given(seen: (read: Read) => void, written: SafeSet<string>): StepGiven {
    return { ...reading(seen, written), ...this.plan.given, options: this.plan.values };
  }

  async step(task: Task & { kind: 'step' }): Promise<void> {
    const at = `steps.${task.name}`;
    const kept = `.vela/cache/${encodeURIComponent(task.name)}.json`;
    const run = task.run;
    const written = new SafeSet<string>(files(task.outputs));
    const env = environment(task.env, this.request.path);
    const key = hash(JSONStringify([
      this.request.version,
      typeof run === 'function'
        ? [this.sources, this.plan.given, this.plan.values]
        : run,
      task.outputs,
      withHashes(ArrayPrototypeFilter(files(task.inputs), (path: string) => !written.has(path))),
      ArrayPrototypeMap(task.env, (name: string) => [name, env[name] ?? null]),
      ArrayPrototypeMap(task.after, (other: Task) => [other.name, this.stamps.get(other)]),
    ]));

    // A step that says nothing of what it writes cannot be seen to have done it.
    if (task.outputs.length > 0 && existsSync(kept)) {
      let before: Kept | undefined;
      try {
        before = JSONParse(readFileSync(kept, 'utf8') as string) as Kept;
      } catch {
        // Cut short, so the step runs.
      }
      if (before?.key === key && unchanged(before.reads, written)
        && JSONStringify(before.outputs) === JSONStringify(withHashes(files(task.outputs)))) {
        process.stdout.write(`${task.name}: skipped, nothing changed\n`);
        this.stamps.set(task, before.stamp);
        return;
      }
    }
    rmSync(kept, { force: true });

    const reads: Read[] = [];
    if (typeof run === 'function') {
      try {
        await withOnly(env, () => run(this.given((read) => ArrayPrototypePush(reads, read), written)));
      } catch (error) {
        throw new Failed(`${at}: ${describe(error)}`);
      }
      // A module is loaded once, so each may use what an earlier one loaded.
      const loaded = this.loaded();
      for (let i = 0; i < loaded.length; i++) ArrayPrototypePush(reads, { read: loaded[i]!, hash: hashed(loaded[i]!) });
    } else {
      command(run[0]!, ArrayPrototypeSlice(run, 1), env, at);
    }

    for (let i = 0; i < task.outputs.length; i++) {
      if (matches(task.outputs[i]!).length === 0) throw new Failed(`${at} did not write ${task.outputs[i]}`);
    }
    const stamp = hash(JSONStringify([key, reads]));
    this.stamps.set(task, stamp);
    if (task.outputs.length === 0) return;
    own('.vela/cache');
    const record: Kept = { key, reads, outputs: withHashes(files(task.outputs)), stamp };
    writeFileSync(kept, JSONStringify(record));
  }

  executable(task: Task & { kind: 'executable' }): void {
    mkdirSync(dirname(task.output), { recursive: true });
    const args = ['build', '--output', task.output];
    for (let i = 0; i < task.include.length; i++) ArrayPrototypePush(args, `--include=${task.include[i]}`);
    for (let i = 0; i < task.conditions.length; i++) ArrayPrototypePush(args, `--conditions=${task.conditions[i]}`);
    if (task.nodeOptions !== null) ArrayPrototypePush(args, `--node-options=${task.nodeOptions}`);
    if (task.native) ArrayPrototypePush(args, '--native');
    if (task.whole) ArrayPrototypePush(args, '--link-whole');
    // A path, and so not the name of an executable, whatever is there.
    ArrayPrototypePush(args, '--', isAbsolute(task.main) ? task.main : `./${task.main}`);
    const ran = spawnSync(process.execPath, args, { stdio: 'inherit' });
    // It said why.
    if (ran.status !== 0) throw new Failed('', ran.status ?? 1);
    this.stamps.set(task, hashed(task.output));
  }

  native(task: Task & { kind: 'native' }): void {
    const { name, types, module, optimize } = task;
    const ran = spawnSync(process.execPath, ['native-module', JSONStringify({ name, types, module, ...optimize })], { stdio: 'inherit' });
    // It said why.
    if (ran.status !== 0) throw new Failed('', ran.status ?? 1);
    // The module names its functions and its library, which changes with what is in it.
    const folder = `.vela/native/${StringPrototypeSlice(name, 1)}`;
    this.stamps.set(task, hash(JSONStringify(withHashes(files([`${folder}/lib*`, `.vela/gen/${StringPrototypeSlice(name, 1)}.js`])))));
  }

  async all(): Promise<void> {
    own('.vela/gen');
    const { tasks, generate: modules, generateAt, options } = this.plan;
    if (options !== null) generated('options', options);
    for (let i = 0; i <= tasks.length; i++) {
      if (i === generateAt) {
        for (let j = 0; j < modules.length; j++) {
          await generate(modules[j]![0], modules[j]![1], this.given(() => {}, new SafeSet()));
        }
      }
      const task = tasks[i];
      if (task === undefined) break;
      if (task.kind === 'step') await this.step(task);
      else if (task.kind === 'native') this.native(task);
      else this.executable(task);
    }
  }
}

/** Does what `build`, the default export of the build file, says and `request` asks for. */
export async function run(build: unknown, request: Request): Promise<Outcome> {
  // Not for what is started from here.
  delete process.env.WATCH_REPORT_DEPENDENCIES;
  const made = await plan(build, request);
  if (made.problems.length > 0) return { problems: made.problems, code: 1 };
  try {
    await new Run(request, made).all();
  } catch (error) {
    if (!(error instanceof Failed)) throw error;
    return { problems: error.message === '' ? [] : [error.message], code: error.code };
  }
  return { problems: [], code: 0 };
}

const exported = { run };
export { exported as 'module.exports' };
export default exported;
