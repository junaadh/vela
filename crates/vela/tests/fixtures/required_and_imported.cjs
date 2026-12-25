// A built-in that a file both requires and imports: `import()` gives every member by name.
const util = require('util');

import('util').then((ns) => console.log(ns.default === util, typeof ns.MIMEType, ns.MIMEType === util.MIMEType, typeof ns.aborted));
