function Boom(): never {
  throw new Error("boom");
}
let where = "";
try {
  (<Boom />).type();
} catch (e) {
  where = String((e as Error).stack).split("\n")[1].trim();
}
where.slice(0, where.indexOf("(") + 1) + where.slice(where.lastIndexOf("stack.tsx"));
