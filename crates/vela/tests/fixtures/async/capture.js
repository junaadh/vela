const log = [];
function make() {
  return async function capture(skip) {
    await 0;
    await 0;
    const error = {};
    Error.captureStackTrace(error, skip);
    log.push(error.stack.includes("at async caller ") ? "caller" : "empty");
  };
}
const a = make();
const b = make();
async function caller() {
  await a(a);
  await a(b);
  await b(b);
}
caller();
module.exports = log;
