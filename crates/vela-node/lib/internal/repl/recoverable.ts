// Ported from Node.js v26.12.1, lib/repl.js (MIT: see crates/vela-node/LICENSE).
// `Recoverable` lives here so `internal/repl/await` can throw it without loading `repl`.

const { SyntaxError } = primordials;

/** A syntax error the REPL treats as unfinished input. */
export class Recoverable extends SyntaxError {
  err: unknown;

  constructor(err: unknown) {
    super();
    this.err = err;
  }
}
