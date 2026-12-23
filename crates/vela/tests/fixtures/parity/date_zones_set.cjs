// Assigning process.env.TZ moves dates to that zone at once; formatters keep the one they had.
const before = process.env.TZ;
const lines = [];
const date = new Date(1.72e12);
let kept;
for (const zone of ['Europe/Paris', 'Asia/Tokyo', 'America/New_York', 'America/Sao_Paulo', 'Indian/Maldives', 'Etc/GMT+5', 'UTC', 'US/Pacific', 'Asia/Kathmandu', 'Not/AZone']) {
  process.env.TZ = zone;
  kept ??= new Intl.DateTimeFormat('en-US', { timeStyle: 'long' });
  lines.push([zone, date.toLocaleString(), String(date), date.toTimeString(), date.getHours(), new Date(2024, 0, 1).getTime(), Date.parse('2024-01-01T00:00'), String(new Date(0)), kept.format(date)].join(' | '));
}
for (const descriptor of [{}, { get() {} }, { value: 1 }, { value: 5, writable: true, enumerable: true, configurable: true }]) {
  try {
    Object.defineProperty(process.env, 'VELA_SET', descriptor);
    lines.push(typeof process.env.VELA_SET + process.env.VELA_SET);
  } catch (error) {
    lines.push([error.name, error.code, error.message, Object.keys(error)].join(' '));
  }
}
Object.defineProperty(process.env, 'TZ', { value: 'Asia/Kolkata', writable: true, enumerable: true, configurable: true });
lines.push(date.getHours());
if (before === undefined) delete process.env.TZ;
else process.env.TZ = before;
lines.push('é,b'.split('').join('|'), 'a\0b'.split('').length, 'abc'.split('', 2).length, 'a,b'.split(',') === 'a,b'.split(','));
module.exports = lines.join('\n');
