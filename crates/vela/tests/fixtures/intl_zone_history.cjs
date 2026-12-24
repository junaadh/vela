'use strict';
// What a zone is called depends on the instant: its names hold only while ICU has a metazone for
// it (the offset, seconds and all, otherwise), a zone changes metazone, and its generic name is
// its place's or the metazone's standard one at times.
const styles = ['short', 'long', 'shortOffset', 'longOffset', 'shortGeneric', 'longGeneric'];
const zones = [
  'Europe/Amsterdam', 'America/New_York', 'US/Eastern', 'Asia/Kolkata', 'Africa/Monrovia', 'Europe/Dublin',
  'Asia/Tokyo', 'Europe/Lisbon', 'Europe/London', 'Asia/Karachi', 'America/Anchorage', 'Africa/Bissau',
  'Pacific/Midway', 'Africa/Casablanca', 'Africa/Khartoum', 'America/Cancun', 'America/Boise',
  'Asia/Almaty', 'Africa/Cairo', 'UTC', '+00:00',
];
// The last two are the week when Cancun and the zone that names its metazone differ, and a
// millisecond either side of nothing in particular.
const times = [-3e12, -2e12, -1.2e12, -7e11, -1, 0, 6.3593099e10, 6.35931e10, 1e11, 1.6e11, 1.7e12, 1.72e12, 9.73e11, 9.417e11];
for (const z of zones) {
  // One formatter of each kind for all the instants, in an order that goes back and forth: what
  // it keeps of one instant must not show at another.
  const made = styles.map((timeZoneName) => new Intl.DateTimeFormat('en-US', { timeZone: z, timeZoneName, hour: 'numeric', minute: 'numeric' }));
  const long = new Intl.DateTimeFormat('en-US', { timeZone: z, dateStyle: 'short', timeStyle: 'long' });
  const full = new Intl.DateTimeFormat('en-US', { timeZone: z, dateStyle: 'full', timeStyle: 'full' });
  for (const t of times) {
    const row = [];
    for (const f of made) row.push(f.format(t), f.formatToParts(t).find((p) => p.type === 'timeZoneName').value);
    console.log(z, t, long.format(t), '#', full.format(t), '#', row.join(' | '));
  }
  console.log(z, times.toReversed().map((t) => made.map((f) => f.format(t)).join(' ')).join(' / '));
}
