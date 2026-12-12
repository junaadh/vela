import { version } from "./lib";
let caught = version + ":";
try {
  // @ts-expect-error: imports are read-only
  version = "2";
} catch (e) {
  caught += (e as Error).name;
}
caught;
