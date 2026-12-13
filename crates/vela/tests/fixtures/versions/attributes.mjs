import a from "./a.json" with { type: "json" };
import b from "./a.json" assert { type: "json" };
a.x + b.x;
