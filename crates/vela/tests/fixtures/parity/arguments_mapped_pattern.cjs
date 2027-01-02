const out = [];
function assigned(a) { [arguments[0]] = [5]; return [arguments[0], a]; }
function object(a, b) { ({ x: arguments[0], y: arguments[1] } = { x: 'x', y: 'y' }); return [a, b]; }
function walked(a) { for (arguments[0] of [7, 8]) {} return a; }
function keyed(a) { for (arguments[0] in { k: 1 }) {} return a; }
function rest(a) { [...arguments[0]] = [1, 2]; return a; }
function past(a, b) { [arguments[1]] = [2]; return [b, arguments[1], arguments.length]; }
for (const f of [assigned, object, walked, keyed, rest, past]) out.push(JSON.stringify(f(1)), JSON.stringify(f(1, 2)), JSON.stringify(f()));
module.exports = out.join('\n');
