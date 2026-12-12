import { add, Vec } from "./math.js";
import { twice } from "./util.js";
import { half } from "./util";
import { version } from "./lib";
import type { Shape } from "./types";
import { Point } from "./types";
import { triple } from "./more.mts";
import legacy from "./legacy.mjs";

const p: Point = { x: 3, y: 4 };
const s: Shape = { area: () => 1 };
"" + [add(1, 2), new Vec(p.x, p.y).len(), twice(5), half(9), version, s.area(), triple(2), legacy(), add("a", "b")].join();
