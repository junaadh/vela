// `node:sqlite` beyond what Node's own tests see. The expected output is Node's.
'use strict';
const sqlite = require('node:sqlite');
const { DatabaseSync, constants } = sqlite;
const { inspect } = require('node:util');
const show = (name, value) => console.log(name, inspect(value, { depth: 4 }));
const fails = (name, f) => {
  try { show(name, f()); } catch (e) {
    show(name, [Object.prototype.toString.call(e), e.name, e.code, e.message, e.errcode, e.errstr, Object.keys(e)]);
  }
};

show('exports', Object.keys(sqlite));
fails('plain call', () => DatabaseSync(':memory:'));
fails('illegal', () => new sqlite.StatementSync());
fails('receiver', () => DatabaseSync.prototype.exec.call({}, ''));
for (const path of [undefined, 1, 'a' + String.fromCharCode(0) + 'b', new URL('http://a/b'), { href: 'nonsense' }]) {
  fails('path ' + typeof path, () => new DatabaseSync(path));
}
fails('open failure', () => new DatabaseSync('/nowhere/at/all.db'));

const db = new DatabaseSync(':memory:');
show('own', Object.getOwnPropertyDescriptors(db).isOpen);
show('type', db[Symbol.for('sqlite-type')]);
// Builds of SQLite differ in how many variables they let a statement have.
db.limits.variableNumber = 9;
show('limits', db.limits);
db.limits.attach = 3;
show('limit set', [db.limits.attach, Object.keys(db.limits).length, 'attach' in db.limits, db.limits === db.limits]);
fails('limit', () => { db.limits.length = -1; });
fails('limit', () => { db.limits.length = 'x'; });

db.exec('create table t(id integer primary key, name text, score real, raw blob)');
const insert = db.prepare('insert into t(name, score, raw) values(?, ?, ?)');
show('run', insert.run('\u{e9}\u{1f600}', 1.5, new Uint8Array([1, 2, 3])));
show('run', insert.run('lone \u{d800}', -1e300, new Uint16Array([1, 2])));
show('run', insert.run(null, undefined, new DataView(new ArrayBuffer(3), 1)));
const all = db.prepare('select * from t');
show('all', all.all());
show('columns', all.columns());
show('row prototype', Object.getPrototypeOf(all.get()));
show('duplicates', db.prepare('select 1 as a, 2 as b, 3 as a').get());
show('numeric names', db.prepare('select 1 as "2", 2 as "1", 3 as b').get());
show('no rows', [db.prepare('select 1 where 0').get(), db.prepare('select 1 where 0').all()]);
fails('constraint', () => db.exec('insert into t(id) values(1)'));
fails('syntax', () => db.prepare('selec 1'));
fails('empty', () => db.prepare('-- nothing'));
fails('bind', () => insert.run({}, 1, 2));
fails('bind', () => insert.run(Symbol('a'), 1, 2));
fails('bind', () => insert.run(2n ** 64n, 1, 2));
fails('too many', () => insert.run(1, 2, 3, 4));
fails('large', () => db.prepare('select 9007199254740993 as n').get());
const big = db.prepare('select 9007199254740993 as n, 1.5 as r');
big.setReadBigInts(true);
show('big', big.get());

const named = db.prepare('select $a as a, :b as b, @c as c');
show('named', named.get({ a: 1, ':b': 2, c: 3 }));
show('named again', named.get({ $a: 1 }));
fails('unknown', () => named.get({ z: 1 }));
fails('conflict', () => db.prepare('select $a, :a').get({ a: 1 }));
const order = [];
named.get({ get a() { order.push('a'); return 1; }, get b() { order.push('b'); return 2; } });
show('getters', order);
show('proxy', named.get(new Proxy({ a: 1 }, { ownKeys(t) { order.push('keys'); return Reflect.ownKeys(t); } })));
show('expanded', [named.expandedSQL, named.sourceSQL]);

const iterator = all.iterate();
show('iterator', [iterator, Object.prototype.toString.call(iterator), iterator[Symbol.iterator]() === iterator]);
show('next', iterator.next().value.id);
all.get();
fails('invalidated', () => iterator.next());
for (const row of all.iterate()) { show('first', row.id); break; }
show('helpers', all.iterate().map((row) => row.id).toArray());

db.function('js', { varargs: true }, (...args) => args.length);
db.function('boom', () => { throw new RangeError('from js'); });
db.function('odd', () => ({}));
show('function', db.prepare('select js(1, 2, 3) as n, js() as m').get());
fails('function throws', () => db.prepare('select boom()').get());
fails('function result', () => db.prepare('select odd()').get());
db.function('nested', (n) => db.prepare('select ? + 1 as n').get(n).n);
show('nested', db.prepare('select nested(nested(1)) as n').get());
db.aggregate('joined', { start: () => [], step: (list, name) => [...list, name], result: (list) => list.join('+') });
show('aggregate', db.prepare('select joined(id) as j from t').get());
db.aggregate('sums', { start: 0, step: (a, b) => a + b, inverse: (a, b) => a - b });
show('window', db.prepare('select sums(id) over (order by id rows between 1 preceding and current row) as s from t').all());

const ended = [];
db.createModule('upto', {
  columns: [{ name: 'value', type: 'INTEGER' }, { name: 'top', type: 'INTEGER', hidden: true }],
  *rows(top) { try { for (let i = 1; i <= top; i++) yield [i]; } finally { ended.push(top); } },
});
show('module', db.prepare('select value from upto(5) where value > 2').all());
show('module limit', [db.prepare('select value from upto(1000000) limit 2').all(), ended]);

db.setAuthorizer((action, a, b) => action === constants.SQLITE_READ && b === 'score' ? constants.SQLITE_IGNORE : constants.SQLITE_OK);
show('ignored', db.prepare('select id, score from t where id = 1').get());
db.setAuthorizer(() => constants.SQLITE_DENY);
fails('denied', () => db.prepare('select 1'));
db.setAuthorizer(() => 'yes');
fails('authorizer result', () => db.prepare('select 1'));
db.setAuthorizer(null);

const session = db.createSession({ table: 't' });
db.exec("update t set name = 'changed' where id = 1");
const changes = session.changeset();
const other = new DatabaseSync(':memory:');
other.exec('create table t(id integer primary key, name text, score real, raw blob)');
show('changeset', [changes.length, session.patchset().length, other.applyChangeset(changes)]);
show('changeset skipped', other.applyChangeset(changes, { onConflict: () => constants.SQLITE_CHANGESET_OMIT }));
fails('changeset misuse', () => other.applyChangeset(changes, { onConflict: () => 77 }));
session.close();
fails('session closed', () => session.changeset());

const sql = db.createTagStore(2);
show('tags', [sql.get`select ${1} as a, ${'x'} as b`, sql.all`select id from t where id > ${1}`, sql.size, sql.capacity, sql.db === db]);
const copy = new DatabaseSync(':memory:');
copy.deserialize(db.serialize());
show('serialized', copy.prepare('select count(*) as n from t').get());

const { channel } = require('node:diagnostics_channel');
const heard = [];
const listener = (message) => heard.push([message.sql, message.database === db, typeof message.duration, Object.keys(message)]);
channel('sqlite.db.query').subscribe(listener);
all.get();
db.exec('select 7');
channel('sqlite.db.query').unsubscribe(listener);
db.exec('select 8');
show('channel', heard);

const kept = db.prepare('select 1');
db.close();
fails('closed', () => db.exec(''));
fails('finalized', () => kept.get());
fails('closed twice', () => db.close());
show('dispose', db[Symbol.dispose]());
db.open();
show('reopened', [db.isOpen, db.limits.attach, db.prepare('select count(*) as n from sqlite_schema').get()]);

(async () => {
  const progress = [];
  const target = require('node:path').join(process.argv[2], 'copy.db');
  copy.exec('create table more as with recursive c(x) as (select 1 union all select x + 1 from c limit 20000) select x from c');
  const pages = await sqlite.backup(copy, target, { rate: 20, progress: (p) => progress.push(p) });
  show('backup', [pages > 20, progress.length === Math.ceil(pages / 20) - 1, Object.keys(progress[0])]);
  show('copied', new DatabaseSync(target, { readOnly: true }).prepare('select count(*) as n from more').get());
  fails('read only', () => new DatabaseSync(target, { readOnly: true }).exec('delete from more'));
  await sqlite.backup(copy, '/nowhere/at/all.db').catch((e) => show('backup fails', [e.code, e.message, e.errcode]));
  await sqlite.backup(copy, target, { rate: 1, progress() { throw new Error('enough'); } }).catch((e) => show('progress throws', e.message));
})();
