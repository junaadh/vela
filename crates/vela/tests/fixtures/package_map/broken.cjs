// With a map that cannot be read as its map: what is wrong is said once.
const { basename } = require('node:path');
const map = basename(process.argv[2] ?? '');
const show = (error) => {
  const { name, code, cause } = error;
  console.log(name, code, error.message.split('\n')[0].replaceAll(__dirname + '/', ''));
  if (cause) console.log(' ', cause.name, cause.message.replaceAll(__dirname + '/', ''));
};
process.on('warning', ({ name, message }) => console.log(name, message));
console.log(map);
try { require('x'); } catch (error) { show(error); }
try { require('x'); } catch (error) { show(error); }
import('x').catch(show);
