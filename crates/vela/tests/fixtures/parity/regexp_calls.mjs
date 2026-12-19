// A file `require` loads calls the built-ins from a program of its own.
import { createRequire } from "node:module";
createRequire(import.meta.url)("./regexp_calls.cjs");
