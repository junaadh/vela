// A rejection from an async function that nothing handles ends the run.
async function f() {
  await null;
  throw new TypeError("async bad");
}
f();
module.exports = [];
