// `vela:build_workspace`: which packages `vela build` builds, and in what order.

import { existsSync, globSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { dirname, join, matchesGlob, relative, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { isWorkspace, load, OPTIMIZE, plan, programs } from 'vela:build';
import type { Dependency, Workspace } from 'vela:build';

const {
  ArrayIsArray,
  ArrayPrototypeFilter,
  ArrayPrototypeIncludes,
  ArrayPrototypeJoin,
  ArrayPrototypeMap,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ArrayPrototypeSome,
  ArrayPrototypeSort,
  JSONParse,
  JSONStringify,
  ObjectEntries,
  ObjectKeys,
  RegExpPrototypeExec,
  SafeMap,
  SafeSet,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeStartsWith,
  StringPrototypeTrim,
} = primordials;

/** What `cli/build.rs` asks first. */
interface Request {
  /** Where the answer is written. */
  readonly answer: string;
  /** The workspace's folder, if the package built is in one. */
  readonly workspace: string | null;
  /** The package around the working directory that has something to build. */
  readonly here: string | null;
  /** The names of `-p`. */
  readonly packages: readonly string[];
  /** All packages of the workspace. */
  readonly all: boolean;
  /** What the command line asks of the build files. */
  readonly names: readonly string[];
  readonly steps: readonly string[];
  readonly set: readonly string[];
  readonly release: boolean;
  readonly prepare: boolean;
}

interface Package {
  readonly name: string;
  readonly folder: string;
  /** The build file, or the `package.json` whose `bin` is all there is to build. */
  readonly build: string;
  /** Asked for, and not only depended on. */
  asked: boolean;
  /** Another of these depends on it. */
  depended: boolean;
  /** The direct dependencies that have a build file, by their places before this one. */
  readonly dependencies: { name: string; index: number }[];
}

interface Answer {
  problems: string[];
  /** More than one package was asked for. */
  several: boolean;
  workspace: Workspace;
  /** Each after those it depends on. */
  packages: Package[];
}

interface Manifest {
  name?: unknown;
  dependencies?: unknown;
  workspaces?: unknown;
  vela?: { build?: unknown; trustedDependencies?: unknown };
}

/** A package that is depended on, or asked for. */
interface Node {
  readonly name: string;
  readonly folder: string;
  readonly build: string | null;
  readonly after: Node[];
}

const answer: Answer = { problems: [], several: false, workspace: {}, packages: [] };
const manifests = new SafeMap<string, Manifest | null>();

function wrong(problem: string): void {
  ArrayPrototypePush(answer.problems, problem);
}

/** The `package.json` of a folder, `null` if it has none. */
function manifest(folder: string): Manifest | null {
  let made = manifests.get(folder);
  if (made === undefined) {
    const path = join(folder, 'package.json');
    made = null;
    if (existsSync(path)) {
      try {
        const value: unknown = JSONParse(readFileSync(path, 'utf8') as string);
        if (typeof value === 'object' && value !== null) made = value as Manifest;
      } catch (error) {
        wrong(`${path}: ${(error as Error).message}`);
      }
    }
    manifests.set(folder, made);
  }
  return made;
}

const nameOf = (folder: string): string => {
  const name = manifest(folder)?.name;
  return typeof name === 'string' ? name : folder;
};

/** Whether a package has something to build when that is asked for: a build file, or a `bin` of TypeScript. */
const builds = (folder: string): boolean =>
  manifest(folder)?.vela?.build !== undefined || ObjectKeys(programs(manifest(folder))).length > 0;

/** The build file of a package, `null` if it names none. */
function buildOf(folder: string): string | null {
  const build = manifest(folder)?.vela?.build;
  if (build === undefined) return null;
  const path = join(folder, 'package.json');
  if (typeof build !== 'string') {
    wrong(`${path}: vela.build is not the path of a build file`);
    return null;
  }
  const file = resolve(folder, build);
  if (!existsSync(file)) {
    wrong(`no file ${file}, which package.json names as vela.build`);
    return null;
  }
  return file;
}

const unquoted = (text: string): string => {
  const trimmed = StringPrototypeTrim(text);
  const quoted = RegExpPrototypeExec(/^(?:'([^']*)'|"([^"]*)"|([^#'"]*?))\s*(?:#.*)?$/, trimmed);
  return quoted === null ? trimmed : quoted[1] ?? quoted[2] ?? quoted[3]!;
};

/** The `packages` of a `pnpm-workspace.yaml`: a list, of lines that begin with `-` or in brackets. */
function pnpmPatterns(text: string): string[] {
  const patterns: string[] = [];
  const lines = StringPrototypeSplit(text, '\n');
  let listing = false;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!;
    const key = RegExpPrototypeExec(/^([^\s#-][^:]*):(.*)$/, line);
    if (key !== null) {
      listing = key[1] === 'packages';
      const inline = listing ? RegExpPrototypeExec(/^\s*\[(.*)\]/, key[2]!) : null;
      if (inline !== null) {
        const items = StringPrototypeSplit(inline[1]!, ',');
        for (let j = 0; j < items.length; j++) {
          if (StringPrototypeTrim(items[j]!) !== '') ArrayPrototypePush(patterns, unquoted(items[j]!));
        }
      }
      continue;
    }
    const item = RegExpPrototypeExec(/^\s*-\s+(.*)$/, line);
    if (listing && item !== null) ArrayPrototypePush(patterns, unquoted(item[1]!));
  }
  return patterns;
}

/** The folders of the packages of the workspace of `root`, sorted. */
function members(root: string): string[] {
  const pnpm = join(root, 'pnpm-workspace.yaml');
  let patterns: string[] = [];
  if (existsSync(pnpm)) {
    patterns = pnpmPatterns(readFileSync(pnpm, 'utf8') as string);
  } else {
    let said = manifest(root)?.workspaces;
    if (typeof said === 'object' && said !== null && !ArrayIsArray(said)) said = (said as { packages?: unknown }).packages;
    if (ArrayIsArray(said)) patterns = ArrayPrototypeFilter(said as unknown[], (one: unknown) => typeof one === 'string') as string[];
    else wrong(`${join(root, 'package.json')}: workspaces is not a list of folders`);
  }
  const plain = (pattern: string): string => {
    let made = pattern;
    if (StringPrototypeStartsWith(made, './')) made = StringPrototypeSlice(made, 2);
    while (made !== '' && made[made.length - 1] === '/') made = StringPrototypeSlice(made, 0, -1);
    return made;
  };
  const excluded: string[] = [];
  const found = new SafeSet<string>();
  for (let i = 0; i < patterns.length; i++) {
    if (patterns[i]![0] === '!') ArrayPrototypePush(excluded, plain(StringPrototypeSlice(patterns[i]!, 1)));
  }
  for (let i = 0; i < patterns.length; i++) {
    if (patterns[i]![0] === '!') continue;
    const manifests = globSync(`${plain(patterns[i]!)}/package.json`, {
      cwd: root, exclude: (path: string) => RegExpPrototypeExec(/(?:^|\/)node_modules(?:\/|$)/, path) !== null,
    }) as string[];
    for (let j = 0; j < manifests.length; j++) {
      const folder = dirname(manifests[j]!);
      if (folder !== '.' && !ArrayPrototypeSome(excluded, (pattern: string) => matchesGlob(folder, pattern))) {
        found.add(realpathSync(join(root, folder)));
      }
    }
  }
  return ArrayPrototypeSort([...found]);
}

/** Where Node finds the package `name` from `folder`, its links followed. */
function installed(folder: string, name: string): string | undefined {
  for (let at = folder; ; at = dirname(at)) {
    const path = join(at, 'node_modules', name);
    if (existsSync(join(path, 'package.json'))) return realpathSync(path);
    if (dirname(at) === at) return undefined;
  }
}

const nodes = new SafeMap<string, Node>();
/** The names of the workspace's packages. */
const named = new SafeSet<string>();

/** The package of `folder` and all it depends on. */
function node(folder: string): Node {
  let made = nodes.get(folder);
  if (made !== undefined) return made;
  made = { name: nameOf(folder), folder, build: buildOf(folder), after: [] };
  nodes.set(folder, made);
  const dependencies = manifest(folder)?.dependencies;
  const names = typeof dependencies === 'object' && dependencies !== null ? ObjectKeys(dependencies) : [];
  for (let i = 0; i < names.length; i++) {
    const found = installed(folder, names[i]!);
    // One that is not installed is for the program to miss, unless it is the workspace's own.
    if (found === undefined && named.has(names[i]!)) {
      wrong(`${made.name} depends on ${names[i]}, a package of the workspace, which is not installed in node_modules: `
        + "run the package manager's install");
    }
    if (found !== undefined && found !== folder) ArrayPrototypePush(made.after, node(found));
  }
  return made;
}

/** The packages in an order that has each after its dependencies; a circle with a build file is wrong. */
function ordered(roots: readonly Node[]): Node[] {
  const index = new SafeMap<Node, number>();
  const low = new SafeMap<Node, number>();
  const stack: Node[] = [];
  const open = new SafeSet<Node>();
  const order: Node[] = [];
  let count = 0;
  const visit = (at: Node): void => {
    index.set(at, count);
    low.set(at, count);
    count++;
    ArrayPrototypePush(stack, at);
    open.add(at);
    for (let i = 0; i < at.after.length; i++) {
      const next = at.after[i]!;
      if (!index.has(next)) {
        visit(next);
        if (low.get(next)! < low.get(at)!) low.set(at, low.get(next)!);
      } else if (open.has(next) && index.get(next)! < low.get(at)!) {
        low.set(at, index.get(next)!);
      }
    }
    if (low.get(at) !== index.get(at)) return;
    const circle: Node[] = [];
    let last: Node;
    do {
      last = stack[stack.length - 1]!;
      stack.length--;
      open.delete(last);
      ArrayPrototypePush(circle, last);
      ArrayPrototypePush(order, last);
    } while (last !== at);
    // Packages of npm can depend on one another, which matters when one is built.
    if (circle.length > 1 && ArrayPrototypeSome(circle, (member: Node) => member.build !== null)) {
      const names = ArrayPrototypeSort(ArrayPrototypeMap(circle, (member: Node) => member.name));
      wrong(`${ArrayPrototypeJoin(names, ', ')} depend on one another in a circle`);
    }
  };
  for (let i = 0; i < roots.length; i++) {
    if (!index.has(roots[i]!)) visit(roots[i]!);
  }
  return order;
}

/** Reads what the root's build file says for the workspace: whether the root is a package too. */
async function shared(root: string): Promise<boolean> {
  const file = buildOf(root);
  if (file === null) return false;
  const before = process.cwd();
  process.chdir(root);
  const made = await import(pathToFileURL(file).href) as { default?: unknown; workspace?: unknown };
  process.chdir(before);
  const only = isWorkspace(made.default);
  const said = only ? made.default : made.workspace;
  if (said === undefined) return true;
  const at = `${file}: defineWorkspace`;
  if (!isWorkspace(said)) {
    wrong(`${file}: workspace is not made with defineWorkspace`);
    return !only;
  }
  const workspace = said as Record<string, unknown>;
  const fields = ObjectKeys(workspace);
  for (let i = 0; i < fields.length; i++) {
    if (fields[i] !== 'options' && fields[i] !== 'defaults') wrong(`${at} has no field ${fields[i]}: there are options, defaults`);
  }
  const object = (value: unknown, name: string): [string, unknown][] => {
    if (value === undefined) return [];
    if (typeof value === 'object' && value !== null && !ArrayIsArray(value)) return ObjectEntries(value as Record<string, unknown>);
    wrong(`${at}: ${name} is not an object`);
    return [];
  };
  const options = object(workspace.options, 'options');
  for (let i = 0; i < options.length; i++) {
    const type = typeof options[i]![1];
    if (type !== 'boolean' && type !== 'number' && type !== 'string') {
      wrong(`${at}: options.${options[i]![0]} is not a value: true, false, a number or a text`);
    }
  }
  const defaults = object(workspace.defaults, 'defaults');
  for (let i = 0; i < defaults.length; i++) {
    if (!ArrayPrototypeIncludes(OPTIMIZE, defaults[i]![0])) {
      wrong(`${at}: defaults has no field ${defaults[i]![0]}: there are ${ArrayPrototypeJoin(OPTIMIZE, ', ')}`);
    }
  }
  answer.workspace = workspace as Workspace;
  return !only;
}

/** The folders that may run a build file from outside the workspace: those that Node finds for the names
 * in the root's `trustedDependencies` from the root and from its packages. What a package calls itself, and
 * a copy that only another dependency finds, count for nothing. */
function trustedFolders(root: string, folders: readonly string[]): SafeSet<string> {
  const trusted = new SafeSet<string>();
  const names = manifest(root)?.vela?.trustedDependencies;
  if (!ArrayIsArray(names)) return trusted;
  const from = [root, ...folders];
  for (let i = 0; i < (names as unknown[]).length; i++) {
    const name = (names as unknown[])[i];
    if (typeof name !== 'string') continue;
    for (let j = 0; j < from.length; j++) {
      const found = installed(from[j]!, name);
      if (found !== undefined) trusted.add(found);
    }
  }
  return trusted;
}

async function discover(request: Request): Promise<void> {
  const here = request.here === null ? null : realpathSync(request.here);
  const root = request.workspace === null ? here! : realpathSync(request.workspace);
  const inWorkspace = request.workspace !== null;
  const folders = inWorkspace ? members(root) : [];
  if (inWorkspace && (await shared(root) || builds(root))) folders[folders.length] = root;
  if (!inWorkspace) folders[0] = root;
  else for (let i = 0; i < folders.length; i++) named.add(nameOf(folders[i]!));
  const withBuild = ArrayPrototypeFilter(folders, builds);

  let asked: string[] = [];
  if (request.packages.length > 0) {
    for (let i = 0; i < request.packages.length; i++) {
      const name = request.packages[i]!;
      const found = ArrayPrototypeFilter(folders, (folder: string) => nameOf(folder) === name);
      if (found.length === 0) wrong(`there is no package ${name}: there are ${ArrayPrototypeJoin(ArrayPrototypeMap(folders, nameOf), ', ')}`);
      else if (!builds(found[0]!)) wrong(`${name} names no build file, and has no bin of TypeScript`);
      else ArrayPrototypePush(asked, found[0]!);
    }
  } else if (request.all) {
    asked = withBuild;
    if (asked.length === 0) wrong('no package of the workspace names a build file, or has a bin of TypeScript');
  } else {
    ArrayPrototypePush(asked, here!);
  }
  if (answer.problems.length > 0) return;

  const order = ordered(ArrayPrototypeMap(asked, node));
  if (answer.problems.length > 0) return;
  const trusted = trustedFolders(root, folders);
  const places = new SafeMap<Node, number>();
  for (let i = 0; i < order.length; i++) {
    const at = order[i]!;
    const isAsked = ArrayPrototypeIncludes(asked, at.folder);
    // The programs of a dependency are not made, and a `bin` is nothing else.
    const build = at.build ?? (isAsked ? join(at.folder, 'package.json') : null);
    if (build === null) continue;
    if (!isAsked && !ArrayPrototypeIncludes(folders, at.folder) && !trusted.has(at.folder)) {
      // The name to allow is the one it is installed by, which its folder ends with.
      const parts = StringPrototypeSplit(at.folder, '/node_modules/');
      const as = parts.length > 1 ? parts[parts.length - 1]! : at.name;
      wrong(`${at.name} (${relative(root, at.folder)}) is a dependency from outside the workspace with a build file, `
        + 'which would run: allow it in '
        + `${join(root, 'package.json')} with "vela": { "trustedDependencies": [${JSONStringify(as)}] }`);
    }
    const dependencies: Package['dependencies'] = [];
    for (let j = 0; j < at.after.length; j++) {
      const index = places.get(at.after[j]!);
      if (index !== undefined) ArrayPrototypePush(dependencies, { name: at.after[j]!.name, index });
    }
    for (let j = 0; j < dependencies.length; j++) answer.packages[dependencies[j]!.index]!.depended = true;
    places.set(at, answer.packages.length);
    ArrayPrototypePush(answer.packages, {
      name: at.name, folder: at.folder, build, asked: isAsked, depended: false, dependencies,
    });
  }
  answer.several = ArrayPrototypeFilter(answer.packages, (one: Package) => one.asked).length > 1;
}

/** Plans all the packages and does nothing, so that what is wrong in any is told before anything runs. */
async function plans(request: Request, root: string): Promise<void> {
  const before = process.cwd();
  const used = new SafeSet<string>();
  const steps: (readonly string[] | null)[] = [];
  const target = { os: process.platform, arch: process.arch };
  for (let i = 0; i < answer.packages.length; i++) {
    const at = answer.packages[i]!;
    const name = relative(root, at.build);
    process.chdir(at.folder);
    const dependencies: Dependency[] = ArrayPrototypeMap(at.dependencies, (dependency: Package['dependencies'][number]) =>
      ({ name: dependency.name, steps: steps[dependency.index]!, request: '' }));
    let known: readonly string[] | null = null;
    try {
      // What is asked for is for the packages that are asked for, as in `cli/build.rs`.
      const made = await plan(await load(at.build), {
        file: at.build,
        release: request.release,
        prepare: request.prepare,
        set: at.asked ? request.set : [],
        names: at.asked ? request.names : [],
        steps: at.asked ? request.steps : [],
        dependency: !at.asked,
        depended: at.depended,
        several: answer.several,
        workspace: answer.workspace,
        dependencies,
        target,
      });
      for (let j = 0; j < made.problems.length; j++) wrong(`${name}: ${made.problems[j]}`);
      if (made.problems.length === 0) known = made.steps;
      for (let j = 0; j < made.used.length; j++) used.add(made.used[j]!);
    } catch (error) {
      wrong(`${name}: ${(error as Error).stack ?? error}`);
    }
    ArrayPrototypePush(steps, known);
  }
  process.chdir(before);
  // With several, one need not have what another does. A package that is wrong may yet have it.
  if (!answer.several || answer.problems.length > 0) return;
  const unmatched = (what: string, values: readonly string[]): void => {
    for (let i = 0; i < values.length; i++) {
      if (!used.has(values[i]!)) wrong(`there is no ${what} ${values[i]} in the packages that are built`);
    }
  };
  unmatched('executable', request.names);
  unmatched('step', request.steps);
  unmatched('option of --set', request.set);
}

/** Writes what there is to build to `request.answer`. */
export async function main(request: Request): Promise<void> {
  await discover(request);
  // One package is planned by the `vela` that builds it, before that does anything.
  if (answer.problems.length === 0 && answer.packages.length > 1) {
    await plans(request, realpathSync(request.workspace ?? request.here!));
  }
  writeFileSync(request.answer, JSONStringify(answer));
}

const exported = { main };
export { exported as 'module.exports' };
export default exported;
