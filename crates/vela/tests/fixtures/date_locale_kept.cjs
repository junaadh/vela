// Date's locale methods keep what they last wrote with, and still see every change.
const d = new Date(Date.UTC(2024, 0, 5, 15, 4, 9)), e = new Date(Date.UTC(2023, 6, 14, 3, 0, 1));
for (let i = 0; i < 2; i++) for (const l of ['en-US', 'en-GB', 'en-US', undefined, ['en-GB'], 'en-CA'])
  console.log(String(l), d.toLocaleDateString(l), '|', e.toLocaleDateString(l), '|', d.toLocaleTimeString(l), '|', d.toLocaleString(l));
for (const zone of ['Asia/Tokyo', 'America/New_York', 'UTC']) { process.env.TZ = zone; console.log(zone, d.toLocaleString('en-US'), e.toLocaleTimeString('en-US'), d.toLocaleDateString('en-US')); }
console.log(d.toLocaleDateString('en-US', { month: 'long' }), d.toLocaleDateString('en-US'), d.toLocaleDateString('en-US', undefined), d.toLocaleDateString('en-US', {}));
Object.defineProperty(Intl.DateTimeFormat.prototype, 'format', { get() { return () => 'patched'; } });
console.log(d.toLocaleDateString('en-GB'), d.toLocaleDateString('en-US'), d.toLocaleTimeString('en-GB', { hour: 'numeric' }));
for (const bad of ['x', '', 'en_US', null, 5]) { let r; try { r = d.toLocaleDateString(bad); } catch (x) { r = x.name + ': ' + x.message; } console.log(String(bad), r); }
console.log(new Date(NaN).toLocaleDateString('en-US'), new Date(NaN).toLocaleDateString('x_y'));
