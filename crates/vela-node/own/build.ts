// `vela:build`: what a package's build.ts says of how it is built, and `vela build` reads.

const {
  ArrayIsArray,
  ArrayPrototypeIncludes,
  ArrayPrototypeJoin,
  ArrayPrototypeMap,
  ArrayPrototypePush,
  JSONStringify,
  Number,
  NumberIsFinite,
  ObjectCreate,
  ObjectEntries,
  ObjectKeys,
  RegExpPrototypeExec,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  StringPrototypeTrim,
} = primordials;

/** An option by its default, which says its type; a list is of the texts it can be, the default first. */
export type Option = boolean | number | string | readonly [string, ...string[]];
export type Options = Readonly<Record<string, Option>>;
/** What an option can be when the build runs. */
export type Value<O> =
  O extends readonly (infer Text)[] ? Text
    : O extends boolean ? boolean
      : O extends number ? number
        : O extends string ? string : never;
export type Values<O extends Options> = { readonly [Name in keyof O]: Value<O[Name]> };

export interface Given {
  /** `release` with `--release`. */
  readonly mode: 'dev' | 'release';
  /** The system the build is for. */
  readonly target: { readonly os: string; readonly arch: string };
}

export interface Executable {
  /** The program's main file. As all paths here, from the package's folder. */
  readonly main: string;
  /** Where the executable is written: `dist/` and its name unless given. */
  readonly output?: string;
  /** Files and folders that the program finds by a computed name. */
  readonly include?: readonly string[];
  /** Conditions for the `exports` of packages, here and when the program runs. */
  readonly conditions?: readonly string[];
  /** Options the program always runs with, as in NODE_OPTIONS. */
  readonly nodeOptions?: string;
}

export interface Optimize {
  /** Make machine code when building: in release unless said otherwise. */
  readonly native?: boolean;
}

/** What is built. */
export interface Parts {
  readonly executables?: Readonly<Record<string, Executable>>;
  readonly optimize?: Optimize;
}

export interface Build<O extends Options = Options> extends Parts {
  /** What `--set name=value` can say. The program has the values from `#options`. */
  readonly options?: O;
  /** The parts that depend on the options, the mode or the system. */
  readonly build?: (given: Values<O> & Given) => Parts | Promise<Parts>;
}

/** Says how a package is built: the default export of its build.ts. */
export function defineBuild<const O extends Options = Record<never, never>>(build: Build<O>): Build<O> {
  return build;
}

/** What the command line asks for. */
interface Asked {
  readonly release: boolean;
  /** `name=value`, or the name of an option that is on or off. */
  readonly set: readonly string[];
  /** The executables to make; all if none is named. */
  readonly names: readonly string[];
  readonly target: Given['target'];
}

interface Step {
  name: string;
  main: string;
  output: string;
  include: readonly string[];
  conditions: readonly string[];
  nodeOptions: string | null;
  native: boolean;
}

/** What `vela build` does then. */
export interface Plan {
  /** What is wrong with the build file. Nothing is built if there is any. */
  problems: string[];
  /** The text of `#options`, if there are options. */
  options: string | null;
  executables: Step[];
}

type Fields = Record<string, unknown>;

const isFields = (value: unknown): value is Fields =>
  typeof value === 'object' && value !== null && !ArrayIsArray(value);
const isTexts = (value: unknown): value is string[] => {
  if (!ArrayIsArray(value)) return false;
  for (let i = 0; i < value.length; i++) {
    if (typeof value[i] !== 'string') return false;
  }
  return true;
};
const listed = (names: readonly string[]): string => ArrayPrototypeJoin(names, ', ');

const PARTS = ['executables', 'optimize'];
/** Designed, and refused until they are built, so that none is passed over in silence. */
const LATER = ['steps', 'generate', 'native', 'extends'];
/** Names a module cannot declare, or that the build is given besides the options. */
const TAKEN = /^(?:mode|target|await|break|case|catch|class|const|continue|debugger|default|delete|do|else|enum|export|extends|false|finally|for|function|if|implements|import|in|instanceof|interface|let|new|null|package|private|protected|public|return|static|super|switch|this|throw|true|try|typeof|var|void|while|with|yield|eval|arguments)$/;
const NAME = /^[A-Za-z_$][\w$]*$/;

/** Reads a build file's objects, and keeps what is wrong with them. */
class Reader {
  readonly problems: string[] = [];

  wrong(problem: string): void {
    ArrayPrototypePush(this.problems, problem);
  }

  /** `value` as an object with no fields but `known`. */
  fields(value: unknown, at: string, known: readonly string[]): Fields {
    if (value === undefined) return {};
    if (!isFields(value)) {
      this.wrong(`${at} is not an object`);
      return {};
    }
    const names = ObjectKeys(value);
    for (let i = 0; i < names.length; i++) {
      const name = names[i]!;
      if (ArrayPrototypeIncludes(known, name)) continue;
      this.wrong(at === 'the default export' && ArrayPrototypeIncludes(LATER, name)
        ? `${name}: Vela does not have this part of build files yet`
        : `${at} has no field ${name}: there are ${listed(known)}`);
    }
    return value;
  }

  text(value: unknown, at: string): string {
    if (typeof value === 'string' && value !== '') return value;
    this.wrong(`${at} is not a text`);
    return '';
  }

  texts(value: unknown, at: string): readonly string[] {
    if (value === undefined) return [];
    if (isTexts(value)) return value;
    this.wrong(`${at} is not a list of texts`);
    return [];
  }

  /** The value `text` of the command line gives the option `name`, `undefined` if it cannot. */
  given(name: string, option: Option, text: string | undefined): boolean | number | string | undefined {
    if (typeof option === 'boolean') {
      if (text === undefined || text === 'true') return true;
      if (text === 'false') return false;
      this.wrong(`--set ${name}=${text}: it is true or false`);
      return undefined;
    }
    if (text === undefined) {
      this.wrong(`--set ${name}: give it a value, ${name}=...`);
      return undefined;
    }
    if (typeof option === 'number') {
      const number = Number(text);
      if (StringPrototypeTrim(text) !== '' && NumberIsFinite(number)) return number;
      this.wrong(`--set ${name}=${text}: it is a number`);
      return undefined;
    }
    if (typeof option !== 'string' && !ArrayPrototypeIncludes(option, text)) {
      this.wrong(`--set ${name}=${text}: it is one of ${listed(option)}`);
      return undefined;
    }
    return text;
  }

  /** The options' values and the text of `#options`. */
  options(value: unknown, set: readonly string[]): { values: Record<string, boolean | number | string>; text: string | null } {
    const values: Record<string, boolean | number | string> = ObjectCreate(null);
    const options: Record<string, Option> = ObjectCreate(null);
    if (value !== undefined && !isFields(value)) this.wrong('options is not an object');
    const entries = isFields(value) ? ObjectEntries(value) : [];
    for (let i = 0; i < entries.length; i++) {
      const name = entries[i]![0];
      const option = entries[i]![1];
      if (RegExpPrototypeExec(NAME, name) === null || RegExpPrototypeExec(TAKEN, name) !== null) {
        this.wrong(`options.${name}: an option cannot have this name`);
      } else if (typeof option === 'boolean' || typeof option === 'string' || (typeof option === 'number' && NumberIsFinite(option))) {
        options[name] = option;
        values[name] = option;
      } else if (isTexts(option) && option.length > 0) {
        options[name] = option as [string, ...string[]];
        values[name] = option[0]!;
      } else {
        this.wrong(`options.${name} is not true, false, a number, a text or a list of texts`);
      }
    }
    const names = ObjectKeys(options);
    for (let i = 0; i < set.length; i++) {
      const equals = StringPrototypeIndexOf(set[i]!, '=');
      const name = equals < 0 ? set[i]! : StringPrototypeSlice(set[i]!, 0, equals);
      const option = options[name];
      if (option === undefined) {
        this.wrong(`--set ${name}: ${names.length === 0 ? 'the build file has no options' : `the options are ${listed(names)}`}`);
        continue;
      }
      const given = this.given(name, option, equals < 0 ? undefined : StringPrototypeSlice(set[i]!, equals + 1));
      if (given !== undefined) values[name] = given;
    }
    if (names.length === 0) return { values, text: null };
    const lines = ArrayPrototypeMap(names, (name: string) => {
      const option = options[name]!;
      const type = typeof option === 'object'
        ? ArrayPrototypeJoin(ArrayPrototypeMap(option, (text: string) => JSONStringify(text)), ' | ')
        : typeof option;
      return `export const ${name}: ${type} = ${JSONStringify(values[name])};\n`;
    });
    return { values, text: `// Made by \`vela build\` from the options in build.ts.\n${ArrayPrototypeJoin(lines, '')}` };
  }

  executables(value: unknown, names: readonly string[], native: boolean): Step[] {
    const steps: Step[] = [];
    if (value !== undefined && !isFields(value)) this.wrong('executables is not an object');
    const entries = isFields(value) ? ObjectEntries(value) : [];
    for (let i = 0; i < entries.length; i++) {
      const name = entries[i]![0];
      const at = `executables.${name}`;
      const known = ['main', 'output', 'include', 'conditions', 'nodeOptions'];
      const fields = this.fields(entries[i]![1] ?? null, at, known);
      const step: Step = {
        name,
        main: this.text(fields.main, `${at}.main`),
        output: fields.output === undefined ? `dist/${name}` : this.text(fields.output, `${at}.output`),
        include: this.texts(fields.include, `${at}.include`),
        conditions: this.texts(fields.conditions, `${at}.conditions`),
        nodeOptions: fields.nodeOptions === undefined ? null : this.text(fields.nodeOptions, `${at}.nodeOptions`),
        native,
      };
      for (let j = 0; j < steps.length; j++) {
        if (steps[j]!.output === step.output) this.wrong(`${at} and executables.${steps[j]!.name} have the same output, ${step.output}`);
      }
      ArrayPrototypePush(steps, step);
    }
    const all = ArrayPrototypeMap(steps, (step: Step) => step.name);
    if (all.length === 0) {
      if (this.problems.length === 0) this.wrong('it names no executables');
      return steps;
    }
    if (names.length === 0) return steps;
    const wanted: Step[] = [];
    for (let i = 0; i < names.length; i++) {
      if (!ArrayPrototypeIncludes(all, names[i]!)) this.wrong(`there is no executable ${names[i]}: there are ${listed(all)}`);
    }
    for (let i = 0; i < steps.length; i++) {
      if (ArrayPrototypeIncludes(names, steps[i]!.name)) ArrayPrototypePush(wanted, steps[i]!);
    }
    return wanted;
  }
}

/** What `build`, a build file's default export, comes to: `vela build` asks this. */
export async function plan(build: unknown, asked: Asked): Promise<Plan> {
  const reader = new Reader();
  if (!isFields(build)) {
    return { problems: ['it has no default export made with defineBuild'], options: null, executables: [] };
  }
  const file = reader.fields(build, 'the default export', ['options', 'build', ...PARTS]);
  const options = reader.options(file.options, asked.set);
  const mode = asked.release ? 'release' : 'dev';
  let parts: Fields = { executables: file.executables, optimize: file.optimize };
  if (typeof file.build === 'function') {
    // Not with values that are not the options'.
    if (reader.problems.length > 0) return { problems: reader.problems, options: null, executables: [] };
    const made: unknown = await file.build({ ...options.values, mode, target: asked.target });
    const given = reader.fields(made ?? null, 'what build returns', PARTS);
    for (let i = 0; i < PARTS.length; i++) {
      const name = PARTS[i]!;
      if (given[name] === undefined) continue;
      if (parts[name] !== undefined) reader.wrong(`${name} is there twice: beside build and in what it returns`);
      parts = { ...parts, [name]: given[name] };
    }
  } else if (file.build !== undefined) {
    reader.wrong('build is not a function');
  }
  const optimize = reader.fields(parts.optimize, 'optimize', ['native']);
  if (optimize.native !== undefined && typeof optimize.native !== 'boolean') reader.wrong('optimize.native is not true or false');
  const executables = reader.executables(parts.executables, asked.names, optimize.native === undefined ? asked.release : optimize.native === true);
  return { problems: reader.problems, options: options.text, executables };
}

const exported = { defineBuild, plan };
export { exported as 'module.exports' };
export default exported;
