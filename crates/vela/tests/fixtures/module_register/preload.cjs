const { register } = require('node:module');
register('./second.mjs', require('node:url').pathToFileURL(__filename));
