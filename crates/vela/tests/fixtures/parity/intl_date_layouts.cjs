// Every mix of date fields, alone and beside several times, and zones in and out of daylight
// time: each is one pattern, and format and formatToParts have to agree on it.
const time = Date.UTC(2003, 3, 5, 6, 7, 8, 9);
const times = [
  {},
  { hour: 'numeric' },
  { hour: 'numeric', minute: 'numeric', second: 'numeric', timeZoneName: 'short' },
  { hour: 'numeric', second: 'numeric', timeZoneName: 'short' },
  { timeZoneName: 'long' },
  { minute: 'numeric', second: 'numeric', fractionalSecondDigits: 2 },
];
const lines = [];
const show = (options, at) => {
  const format = new Intl.DateTimeFormat('en-US', { timeZone: 'UTC', ...options });
  const text = format.format(at);
  const parts = format.formatToParts(at).map((part) => part.value).join('');
  lines.push(text === parts ? text : text + ' but parts ' + parts);
};
for (const weekday of [undefined, 'long', 'narrow'])
  for (const year of [undefined, 'numeric', '2-digit'])
    for (const month of [undefined, 'numeric', '2-digit', 'long', 'short', 'narrow'])
      for (const day of [undefined, 'numeric', '2-digit'])
        if (weekday || year || month || day) for (const rest of times) show({ weekday, year, month, day, ...rest }, time);
for (const hourCycle of ['h11', 'h12', 'h23', 'h24'])
  for (const hour of [0, 11, 12, 23]) show({ hourCycle, timeStyle: 'medium' }, Date.UTC(2024, 0, 1, hour, 5));
for (const timeZone of ['America/New_York', 'asia/kolkata', 'Europe/London', 'Australia/Lord_Howe', '+05:30', 'Etc/GMT+5', 'US/Pacific', 'Asia/Kathmandu'])
  for (const timeZoneName of ['short', 'long', 'shortOffset', 'longOffset', 'shortGeneric', 'longGeneric'])
    for (const month of [0, 6]) show({ timeZone, timeZoneName, dateStyle: undefined, hour: 'numeric' }, Date.UTC(2025, month, 15, 12));
for (const at of [-62135596800001, -8.64e15, 8.64e15, 253402300800000, -1]) show({ dateStyle: 'short', timeStyle: 'short' }, at);
for (const id of ['asia/kolkata', 'us/eastern', 'Asia/Kathmandu', 'EST', 'Greenwich', 'Europe/Kyiv']) lines.push(new Intl.DateTimeFormat('en-US', { timeZone: id }).resolvedOptions().timeZone);
module.exports = lines.join('\n');
