// A checksum of every bit of 8000 results of each function of `Math`: ordinary numbers and
// random bit patterns (huge, tiny, NaN). Node's on ARM, whose build merges `a * b + c`.
const names = "acos acosh asin asinh atan atanh cbrt cos cosh exp expm1 log log1p log2 log10 sin sinh sqrt tan tanh atan2 hypot fround f16round".split(" ");
const value = new Float64Array(1);
const words = new Uint32Array(value.buffer);
const lines = [];
for (const name of names) {
  let seed = 12345;
  const next = () => (seed = (seed * 48271) % 2147483647);
  const input = (i) => {
    const part = next() / 2147483647;
    if (i % 4 === 0) return part * 2 - 1;
    if (i % 4 === 1) return part * 40 - 20;
    if (i % 4 === 2) return part * 1e6;
    words[0] = next() * 2;
    words[1] = next() * 2 + (i & 1);
    return value[0];
  };
  let sum = 0;
  for (let i = 0; i < 8000; i++) {
    const x = input(i);
    const y = Math[name](x, name === "atan2" || name === "hypot" ? input(i + 1) : undefined);
    value[0] = y !== y ? 0.5 : y;
    sum = (Math.imul(sum, 31) + words[0]) | 0;
    sum = (Math.imul(sum, 31) + words[1]) | 0;
  }
  lines.push(name + " " + sum);
}
lines.join("\n");
