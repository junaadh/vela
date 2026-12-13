// node:path through import: default, names, and the namespace.
import path, { join, sep, posix } from "node:path";
import * as ns from "path";
[path.join === join, sep, posix === path.posix, typeof ns.default, ns.join === join, ns.basename("/x/y.z")].join();
