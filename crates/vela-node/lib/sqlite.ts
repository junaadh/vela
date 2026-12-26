// Ported from Node.js v26.12.1, lib/sqlite.js (MIT: see crates/vela-node/LICENSE).

import { Database, Statement, Session, constants, backup } from 'node:internal/sqlite';

const sqlite = {
  Database,
  // DEP0210: Documentation-only deprecation, kept for backward
  // compatibility with the class's pre-rename name.
  DatabaseSync: Database,
  Statement,
  // DEP0211: Documentation-only deprecation, kept for backward
  // compatibility with the class's pre-rename name.
  StatementSync: Statement,
  Session,
  constants,
  backup,
};

export { Database, Database as DatabaseSync, Statement, Statement as StatementSync, Session, constants, backup };
export default sqlite;
export { sqlite as 'module.exports' };
