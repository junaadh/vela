// No name from the prelude: async functions still bring it in.
const out = [];
async function f() {
  await 1;
  out.push("f");
  return 2;
}
const g = async () => {
  out.push("g " + (await f()));
};
g();
module.exports = out;
