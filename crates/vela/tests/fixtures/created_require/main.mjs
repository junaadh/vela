import { createRequire } from 'node:module';
import one from 'one';

// `import` and `require` of one package in one file may find two files.
const require = createRequire(import.meta.url);
console.log(one, require('one'), require.resolve('one').split('/').pop());
// Another file's `require` finds what is beside that one.
const theirs = createRequire(new URL('./other/file.js', import.meta.url));
console.log(theirs('one').default, theirs('./own.mjs').default, theirs.resolve('one').split('/').slice(-4).join('/'));
