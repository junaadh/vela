// What a program sees of signals it sends to itself, one step after the other.
const log = (...values) => console.log(...values);
const send = (signal) => process.kill(process.pid, signal);
const tick = () => new Promise((resolve) => setTimeout(resolve, 30));

process.on("uncaughtException", (error) => log("uncaught", error.message));
(async () => {
  for (const signal of ["SIGINT", "SIGTERM", "SIGHUP", "SIGALRM", "SIGWINCH", "SIGQUIT"]) {
    process.once(signal, function (...args) { log("once", args, this === process); });
    send(signal);
    log("sent", signal, process.listenerCount(signal));
    await tick();
    log("after", process.listenerCount(signal));
  }
  // Two listeners, one removed while the other stays.
  const a = () => log("a"), b = () => log("b");
  process.on("SIGINT", a).on("SIGINT", b);
  send("SIGINT"); await tick();
  process.off("SIGINT", a);
  send("SIGINT"); await tick();
  process.off("SIGINT", b);
  process.on("SIGINT", a);
  send("SIGINT"); await tick();
  process.removeAllListeners("SIGINT");
  // Two names of one signal.
  process.once("SIGABRT", (name) => log(name)).once("SIGIOT", (name) => log(name));
  send("SIGABRT"); await tick();
  // A listener that throws.
  process.once("SIGTERM", () => { throw new Error("from a listener"); });
  send("SIGTERM"); await tick();
  // Signals no one may listen for, and names that are not signals.
  for (const signal of ["SIGKILL", "SIGSTOP"]) {
    try { process.on(signal, a); log("listens"); } catch (e) { log(e.name, e.code, e.errno, e.syscall, e.message, process.listenerCount(signal)); }
  }
  process.on("SIGNOTHING", a).emit("SIGNOTHING");
  process.emit("SIGUSR2");
  // Emitted by hand, with no signal.
  process.once("SIGHUP", (...args) => log("by hand", args));
  process.emit("SIGHUP", 1, 2);
  // Listening does not keep the process running.
  process.on("SIGTERM", a);
  process.on("exit", (code) => log("exit", code));
})();
