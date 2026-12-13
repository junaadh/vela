const out: string[] = [];
out.push(typeof [].toSorted, typeof (Promise as any).withResolvers, typeof (Promise as any).try, typeof (Object as any).groupBy, typeof new Set().union, typeof Float16Array);
let args = 0;
JSON.parse("[1]", function () { args = arguments.length; return arguments[1]; });
out.push(String(args));
try { new RegExp("a", "v"); out.push("v ok"); } catch (e) { out.push((e as Error).name); }
out.push(String(/[a]/v.test("a")));
out.join(" ");
