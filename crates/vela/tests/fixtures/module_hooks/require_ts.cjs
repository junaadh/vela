console.log(require('./r1.ts'), require('./r2.mts'), require('./r3.cts'), require('./' + 'r1.ts'));
try { require('./' + 'r4.cts'); } catch (e) { console.log(e.name, e.message.split('\n')[0]); }
 try { require('./' + 'r5.cjs'); } catch (e) { console.log(e.name, e.message.split('\n')[0]); }
