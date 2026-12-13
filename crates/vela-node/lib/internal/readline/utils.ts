// Ported from Node.js v26.12.1, lib/internal/readline/utils.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.
// So far `CSI`, which `node:internal/readline/callbacks` uses; the key decoding and the
// rest come with the readline modules.

const kEscape = '\x1b';

// The tag that writes a Control Sequence Introducer and its parameters; its properties
// are the sequences readline writes most.
function CSI(strings: TemplateStringsArray, ...args: unknown[]): string {
  let ret = `${kEscape}[`;
  for (let n = 0; n < strings.length; n++) {
    ret += strings[n];
    if (n < args.length)
      ret += args[n];
  }
  return ret;
}

CSI.kEscape = kEscape;
CSI.kClearToLineBeginning = CSI`1K`;
CSI.kClearToLineEnd = CSI`0K`;
CSI.kClearLine = CSI`2K`;
CSI.kClearScreenDown = CSI`0J`;

export {
  CSI,
};
