// Ported from Node.js v26.12.1, lib/internal/util/colors.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types and ES module exports in place of `module.exports`.

type InternalTTY = typeof import('node:internal/tty');

let internalTTy: InternalTTY | undefined;
function lazyInternalTTY(): InternalTTY {
  internalTTy ??= require('node:internal/tty') as InternalTTY;
  return internalTTy;
}

/** The escape codes for the colors stderr takes, or empty strings when it takes none. */
interface Colors {
  blue: string;
  green: string;
  white: string;
  /** Set by the first `refresh`, which runs when the module loads. */
  yellow?: string;
  red: string;
  gray: string;
  clear: string;
  reset: string;
  hasColors: boolean;
  shouldColorize(stream: VelaWriteStream | null | undefined): boolean | undefined;
  refresh(): void;
}

const colors: Colors = {
  blue: '',
  green: '',
  white: '',
  red: '',
  gray: '',
  clear: '',
  reset: '',
  hasColors: false,
  shouldColorize(stream: VelaWriteStream | null | undefined): boolean | undefined {
    if (process.env.FORCE_COLOR !== undefined) {
      return lazyInternalTTY().getColorDepth() > 2;
    }
    return stream?.isTTY && (
      typeof stream.getColorDepth === 'function' ?
        stream.getColorDepth() > 2 : true);
  },
  refresh(): void {
    if (colors.shouldColorize(process.stderr)) {
      colors.blue = '\u001b[34m';
      colors.green = '\u001b[32m';
      colors.white = '\u001b[39m';
      colors.yellow = '\u001b[33m';
      colors.red = '\u001b[31m';
      colors.gray = '\u001b[90m';
      colors.clear = '\u001bc';
      colors.reset = '\u001b[0m';
      colors.hasColors = true;
    } else {
      colors.blue = '';
      colors.green = '';
      colors.white = '';
      colors.yellow = '';
      colors.red = '';
      colors.gray = '';
      colors.clear = '';
      colors.reset = '';
      colors.hasColors = false;
    }
  },
};

colors.refresh();

// Vela: Node's `module.exports` is this object, which `refresh` changes; so only the object
// is exported, as the default and `"module.exports"` export.
export type { Colors };
export default colors;
export { colors as 'module.exports' };
