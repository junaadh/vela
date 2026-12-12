import { log } from "./log.mjs"; import "./z.mjs"; import "./w.mjs";
log.push("main");
await Promise.all([1, 2]);
log.push("main after");
"done";
log;
