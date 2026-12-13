function g(a) { const [x, ...rest] = a; return x + ':' + rest + ' ' + Math.max(...a) + ' ' + [...a, 3].length; }
g([1,2]);
