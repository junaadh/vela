const url = require('node:url');
const querystring = require('node:querystring');
const parsed = new URL('http://user@host:8/p/q?a=1&a=2#f', 'http://base');
console.log(parsed.host, parsed.searchParams.getAll('a'), url.format(parsed, { auth: false }));
console.log(url.parse('http://x/y?z=1', true).query.z, url.pathToFileURL('/a b').href, url.fileURLToPath('file:///tmp/x'));
console.log(querystring.stringify({ a: [1, 2] }), querystring.parse('b=%20'));
console.log(new URLPattern({ pathname: '/:id' }).exec('http://x/7').pathname.groups.id);
