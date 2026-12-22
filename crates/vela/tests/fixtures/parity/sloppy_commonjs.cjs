// Loads a .js file that says nothing of its module system, so Node's detection makes it
// sloppy CommonJS, and gives back what it found.
require('./sloppy_commonjs.js');
module.exports = globalThis.__sloppyResult;
