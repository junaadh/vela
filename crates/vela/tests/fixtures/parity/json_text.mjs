// JSON text stored in one byte a unit and in two reads the same.
const out = [];
const t = (name, f) => {
  let shown;
  try {
    const value = f();
    shown = Object.is(value, -0) ? "-0" : typeof value === "string" || (typeof value === "object" && value !== null) ? JSON.stringify(value) : String(value);
  } catch (error) {
    shown = error.name;
  }
  out.push(name + " => " + shown);
};
const wide = "\u{7A1}", cases = [
  "{}", "[]", "[1,-0,0,-12,1.5,-2e3,1E-2,123456789012345,1234567890123456789,1e400]", "[true,false,null]", ' \t\n[ 1 , {"a" : 2 } ] ', '""', '"é"', '"aé\\u00e9\\n\\u07a1b"',
  '{"é":1,"\\u00e9":2,"a\\tb":3,"__proto__":4,"1":5,"0":6}', '{"a":{"b":[{"c":"\\ud83d\\ude00"}]}}', '"\\ud83d"', '{"long name of a property, é":"long value, é, that takes no short form"}',
  "", " ", "{", "[1,]", "{,}", '{"a"}', "01", "1.", "-", "+1", ".5", "1e", "nul", "truex", '"a', '"\\x"', '"\\u12"', '"\t"', "[1] x", "é", "\xa01", "'a'", '{"a":1 "b":2}',
];
for (const text of cases) {
  t(text, () => [JSON.parse(text)]);
  t(text + " wide", () => JSON.parse('["' + wide + '",' + text + "]").slice(1));
  t(text + " reviver", () => { const seen = []; JSON.parse(text, (k, v, c) => { seen.push([k, c.source]); return v; }); return seen; });
}
t("converted", () => [JSON.parse(12), JSON.parse(null), JSON.parse({ toString: () => "[1]" }), JSON.parse("xx[1]é".slice(2, 5))]);
t("undefined", () => JSON.parse(undefined));
out.join("\n");
