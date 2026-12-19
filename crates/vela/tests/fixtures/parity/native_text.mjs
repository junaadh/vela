// Regular expressions, `replace`, `split` and `Date`, from the entry file and from one
// `require` loads.
import { createRequire } from "node:module";
createRequire(import.meta.url)("./native_text.cjs");
