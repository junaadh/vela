const { getOptionValue } = require('internal/options');
console.log(process.noProcessWarnings, process.noDeprecation,
            process.traceProcessWarnings, process.traceDeprecation,
            getOptionValue('--pending-deprecation'), getOptionValue('--warnings'));
console.log(Error.stackTraceLimit, typeof gc, process.argv.slice(2).join(' '));
process.on('warning', (warning) => console.log(warning.name, warning.message));
process.emitWarning('visible');
process.emitWarning('hidden', 'DeprecationWarning');
gc();
gc({ execution: 'async' }).then(() => console.log('done'));
