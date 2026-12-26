// Leaves a database open: with the files of its log, or without. Run by `node_cli.rs`.
const { DatabaseSync } = require('node:sqlite');
globalThis.db = new DatabaseSync(process.argv[2]);
db.exec('pragma journal_mode = wal; create table t(a); insert into t values(1)');
if (process.argv[3] === 'exit') process.exit(0);
if (process.argv[3] === 'throw') throw new Error('over');
