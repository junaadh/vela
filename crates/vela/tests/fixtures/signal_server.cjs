// Closes its server on a signal, then has nothing left to do.
const server = require("http").createServer((_, response) => response.end("x"));
for (const signal of ["SIGTERM", "SIGINT"]) {
  process.once(signal, () => {
    console.log("got", signal);
    server.close((error) => console.log("closed", error));
  });
}
process.on("exit", (code) => console.log("exit", code));
server.listen(0, "127.0.0.1", () => console.log("up"));
