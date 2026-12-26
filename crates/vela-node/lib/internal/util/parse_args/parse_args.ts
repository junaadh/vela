// Node's `util.parseArgs` implementation for Vela.

const { ArrayIsArray, Map, ObjectCreate, ObjectKeys, ObjectPrototype, TypeError } = primordials;

interface ParseArgsOptionConfig {
  type: 'string' | 'boolean';
  multiple?: boolean;
  short?: string;
  default?: string | boolean | string[] | boolean[];
}

interface ParseArgsConfig {
  args?: string[];
  options?: Record<string, ParseArgsOptionConfig>;
  strict?: boolean;
  allowPositionals?: boolean;
  tokens?: boolean;
  allowNegative?: boolean;
}

interface OptionToken {
  kind: 'option';
  name: string;
  rawName: string;
  index: number;
  value: string | undefined;
  inlineValue: boolean | undefined;
}

interface PositionalToken {
  kind: 'positional';
  index: number;
  value: string;
}

interface OptionTerminatorToken {
  kind: 'option-terminator';
  index: number;
}

type Token = OptionToken | PositionalToken | OptionTerminatorToken;

export function parseArgs(config: ParseArgsConfig = {}): {
  values: Record<string, unknown>;
  positionals: string[];
  tokens?: Token[];
} {
  const args = config.args ?? process.argv.slice(2);
  const options = config.options ?? {};
  const strict = config.strict ?? true;
  const allowPositionals = config.allowPositionals ?? !strict;
  const returnTokens = config.tokens ?? false;
  const allowNegative = config.allowNegative ?? false;

  const shortToLong = new Map<string, string>();
  const optKeys = ObjectKeys(options);
  for (let i = 0; i < optKeys.length; i++) {
    const longName = optKeys[i];
    const cfg = options[longName];
    if (cfg && typeof cfg.short === 'string') {
      shortToLong.set(cfg.short, longName);
    }
  }

  const values: Record<string, unknown> = ObjectCreate(null);
  const positionals: string[] = [];
  const tokens: Token[] = [];

  const setOption = (name: string, val: string | boolean): void => {
    const cfg = options[name];
    if (cfg?.multiple) {
      let arr = values[name] as unknown[] | undefined;
      if (!ArrayIsArray(arr)) {
        arr = [];
        values[name] = arr;
      }
      arr.push(val);
    } else {
      values[name] = val;
    }
  };

  let i = 0;
  let terminated = false;
  while (i < args.length) {
    const arg = args[i];
    if (terminated) {
      positionals.push(arg);
      if (returnTokens) tokens.push({ kind: 'positional', index: i, value: arg });
      i++;
      continue;
    }
    if (arg === '--') {
      terminated = true;
      if (returnTokens) tokens.push({ kind: 'option-terminator', index: i });
      i++;
      continue;
    }
    if (arg.startsWith('--') && arg.length > 2) {
      const eq = arg.indexOf('=');
      let rawName = eq >= 0 ? arg.slice(0, eq) : arg;
      let name = rawName.slice(2);
      const hasInline = eq >= 0;
      const inlineVal = hasInline ? arg.slice(eq + 1) : undefined;
      let negated = false;
      if (allowNegative && name.startsWith('no-') && !ObjectPrototype.hasOwnProperty.call(options, name)) {
        const base = name.slice(3);
        if (options[base]?.type === 'boolean') {
          name = base;
          negated = true;
        }
      }
      const cfg = options[name];
      if (!cfg) {
        if (strict) {
          const err = new TypeError(`Unknown option '${rawName}'`) as TypeError & { code?: string };
          err.code = 'ERR_PARSE_ARGS_UNKNOWN_OPTION';
          throw err;
        }
        const val = hasInline ? inlineVal! : true;
        setOption(name, val);
        if (returnTokens) {
          tokens.push({ kind: 'option', name, rawName, index: i, value: hasInline ? inlineVal : undefined, inlineValue: hasInline ? true : undefined });
        }
        i++;
        continue;
      }
      if (cfg.type === 'boolean') {
        setOption(name, !negated);
        if (returnTokens) {
          tokens.push({ kind: 'option', name, rawName, index: i, value: undefined, inlineValue: undefined });
        }
        i++;
      } else {
        let val: string;
        if (hasInline) {
          val = inlineVal!;
          if (returnTokens) tokens.push({ kind: 'option', name, rawName, index: i, value: val, inlineValue: true });
          i++;
        } else if (i + 1 < args.length) {
          val = args[i + 1];
          if (returnTokens) tokens.push({ kind: 'option', name, rawName, index: i, value: val, inlineValue: false });
          i += 2;
        } else if (strict) {
          const err = new TypeError(`Option '${rawName}' argument missing`) as TypeError & { code?: string };
          err.code = 'ERR_PARSE_ARGS_INVALID_OPTION_VALUE';
          throw err;
        } else {
          val = '';
          i++;
        }
        setOption(name, val);
      }
      continue;
    }
    if (arg.startsWith('-') && arg.length > 1) {
      const shorts = arg.slice(1);
      for (let j = 0; j < shorts.length; j++) {
        const ch = shorts[j];
        const rawName = '-' + ch;
        const name = shortToLong.get(ch) ?? ch;
        const cfg = options[name];
        if (!cfg) {
          if (strict) {
            const err = new TypeError(`Unknown option '${rawName}'`) as TypeError & { code?: string };
            err.code = 'ERR_PARSE_ARGS_UNKNOWN_OPTION';
            throw err;
          }
          setOption(name, true);
          if (returnTokens) tokens.push({ kind: 'option', name, rawName, index: i, value: undefined, inlineValue: undefined });
          continue;
        }
        if (cfg.type === 'boolean') {
          setOption(name, true);
          if (returnTokens) tokens.push({ kind: 'option', name, rawName, index: i, value: undefined, inlineValue: undefined });
        } else {
          const rest = shorts.slice(j + 1);
          if (rest.length > 0) {
            setOption(name, rest);
            if (returnTokens) tokens.push({ kind: 'option', name, rawName, index: i, value: rest, inlineValue: true });
            break;
          } else if (i + 1 < args.length) {
            const val = args[i + 1];
            setOption(name, val);
            if (returnTokens) tokens.push({ kind: 'option', name, rawName, index: i, value: val, inlineValue: false });
            i++;
            break;
          } else if (strict) {
            const err = new TypeError(`Option '${rawName}' argument missing`) as TypeError & { code?: string };
            err.code = 'ERR_PARSE_ARGS_INVALID_OPTION_VALUE';
            throw err;
          }
        }
      }
      i++;
      continue;
    }
    if (!allowPositionals && strict) {
      const err = new TypeError(`Unexpected argument '${arg}'`) as TypeError & { code?: string };
      err.code = 'ERR_PARSE_ARGS_UNEXPECTED_POSITIONAL';
      throw err;
    }
    positionals.push(arg);
    if (returnTokens) tokens.push({ kind: 'positional', index: i, value: arg });
    i++;
  }

  for (let k = 0; k < optKeys.length; k++) {
    const longName = optKeys[k];
    const cfg = options[longName];
    if (cfg && cfg.default !== undefined && values[longName] === undefined) {
      values[longName] = cfg.default;
    }
  }

  return returnTokens ? { values, positionals, tokens } : { values, positionals };
}

export default { parseArgs };
