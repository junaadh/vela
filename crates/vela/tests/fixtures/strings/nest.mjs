// Text put around a long string, over and over: short ones, long ones and ones past 2^24
// units, a byte a unit and two. What was made before must read as it did.
function sum(text) {
  let hash = text.length;
  for (let i = 0; i < text.length; i += 97) hash = (hash * 31 + text.charCodeAt(i)) % 1000000007;
  return [text.length, hash, text.slice(0, 24), text.slice(-24)].join('|');
}
function nest(levels, size, mark) {
  let inner = mark.repeat(size);
  const kept = [];
  for (let level = levels; level > 0; level--) {
    const indent = ' '.repeat(level % 50);
    inner = `{${level};${indent}next: ${inner};${indent}}`;
    if (level % 3 === 0) inner = `${level}:${inner}`;
    if (level % 7 === 0) inner = `${inner},${level}`;
    if (level % 40 === 0) kept.push(inner);
  }
  // Twice around the same long string: only one of them can have its room.
  const [a, b] = [`a ${inner} a`, `b ${inner} b`];
  return [inner, ...kept, a, b].map(sum).join(' / ');
}
console.log(nest(400, 70000, 'x'));
console.log(nest(200, 70000, String.fromCharCode(0x786)));
console.log(nest(90, (1 << 24) - 2000, 'y'));
