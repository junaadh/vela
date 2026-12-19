// Whole files read by path and by descriptor, as text and as bytes.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "vela-read-"));
const out = [];
const line = (name, f) => {
  let value;
  try { value = JSON.stringify(f()); } catch (error) { value = [error.name, error.code, error.syscall, error.errno, "path" in error, error.message.replaceAll(dir, "DIR")].join(" "); }
  out.push(name + ": " + value);
};
const sum = (bytes) => { let n = 0; for (const b of bytes) n = (n * 31 + b) % 1000003; return [bytes.length, n]; };
const contents = {
  empty: "",
  ascii: "plain text\n",
  accents: "h" + String.fromCharCode(233) + "llo " + String.fromCharCode(255),
  wide: String.fromCodePoint(20320, 22909, 32, 128512),
  broken: Buffer.from([0x61, 0xff, 0xc3, 0x28, 0xe2, 0x82, 0x62, 0xf0, 0x9f]),
  marked: Buffer.from([0xef, 0xbb, 0xbf, 0x78]),
  block: "x".repeat(65536),
  large: Buffer.from(Array.from({ length: 200001 }, (_, i) => i % 251)),
};
for (const [name, data] of Object.entries(contents)) {
  const file = path.join(dir, name);
  fs.writeFileSync(file, data);
  line(name, () => {
    const text = fs.readFileSync(file, "utf8");
    const fd = fs.openSync(file);
    const first = Buffer.alloc(3);
    const read = fs.readSync(fd, first);
    const rest = fs.readFileSync(fd, "utf8");
    const none = fs.readFileSync(fd).length;
    fs.closeSync(fd);
    return [sum(Buffer.from(text)), text.slice(0, 12), sum(fs.readFileSync(file)), read, sum(Buffer.from(rest)), none];
  });
}
line("not a file", () => fs.readFileSync("/dev/null", "utf8"));
line("directory", () => fs.readFileSync(dir, "utf8"));
line("directory bytes", () => fs.readFileSync(dir));
line("directory to write", () => fs.readFileSync(dir, { encoding: "utf8", flag: "r+" }));
line("missing", () => fs.readFileSync(path.join(dir, "missing"), "utf8"));
line("closed", () => { const fd = fs.openSync(path.join(dir, "ascii")); fs.closeSync(fd); return fs.readFileSync(fd, "utf8"); });
fs.rmSync(dir, { recursive: true });
out.join("\n");
