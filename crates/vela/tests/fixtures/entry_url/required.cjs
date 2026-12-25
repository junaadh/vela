module.exports = require.main === module;
if (require.main === module) console.log('main', process.argv.slice(1));
