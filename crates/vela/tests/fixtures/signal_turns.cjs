// When a signal sent to this process is heard: only on a later turn that polls.
// The expected value is Node's output of this file.
const log = (...values) => console.log(...values);

process.once("SIGINT", () => log("int"));
process.once("SIGTERM", () => log("term"));
// Heard in the order they came, not the listeners'.
process.kill(process.pid, "SIGTERM");
process.kill(process.pid, "SIGINT");
setImmediate(() => {
  log("imm");
  process.once("SIGINT", () => log("int2"));
  process.kill(process.pid, "SIGINT");
  setImmediate(() => log("imm2"));
});

let exits = 0;
process.on("beforeExit", () => {
  exits++;
  if (exits === 1) {
    process.once("SIGTERM", () => log("term2"));
    process.kill(process.pid, "SIGTERM");
    setImmediate(() => log("imm3"));
  } else if (exits === 2) {
    process.once("SIGINT", () => log("late"));
    process.kill(process.pid, "SIGINT");
  }
});
process.on("exit", () => log("exit", exits));
