const { sep } = require('path');
console.log('preload', module.isPreloading, require('module').prototype.isPreloading);
console.log(module.parent.paths.length === require('module')._nodeModulePaths(process.cwd()).length);
console.log(module.parent.paths[0] === process.cwd() + sep + 'node_modules', typeof sep);
