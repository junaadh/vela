'use strict';
for (const z of ['-00:00', '+00:00', '-0000', '-00', '+00']) for (const o of [{}, { timeZoneName: 'short' }, { timeZoneName: 'long' }, { timeZoneName: 'shortOffset' }, { timeZoneName: 'longOffset' }, { timeZoneName: 'shortGeneric' }, { timeZoneName: 'longGeneric' }, { timeStyle: 'full' }, { timeStyle: 'long' }]) {
  const f = new Intl.DateTimeFormat('en-US', { timeZone: z, ...o });
  console.log(z, JSON.stringify(o), f.format(0), '#', f.formatToParts(0).map((p) => p.type + ':' + p.value).join('|'), f.resolvedOptions().timeZone);
}
