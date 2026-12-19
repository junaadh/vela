// The array methods that call a function for each element, from the entry file and from
// one `require` loads, which calls them from a program of its own.
import { createRequire } from "node:module";
createRequire(import.meta.url)("./each_element.cjs");
