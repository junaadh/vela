// Built-ins the VM does itself, from the entry file and from one `require` loads, which
// calls them from a program of its own.
import { createRequire } from "node:module";
createRequire(import.meta.url)("./direct_calls.cjs");
