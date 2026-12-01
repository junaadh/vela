import { add, label } from "./add.ts";
import { capture } from "example";

capture(add("v", 3));
capture(label("release", "!"));
capture("number fallback: " + label(2, 3));
add(20, 22);
