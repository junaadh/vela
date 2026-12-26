'use strict';
// The flags of a pattern that is refused, in the order V8 shows them.
const show = (value) => console.log(JSON.stringify(value));
for (const flags of ['gd', 'yg', 'vmsig', 'gg', 'gz']) {
  for (const source of ['(', '(?<a>x)(?<a>y)', 'a']) {
    try { new RegExp(source, flags); show('made'); } catch (error) { show([error.name, error.message]); }
  }
}
