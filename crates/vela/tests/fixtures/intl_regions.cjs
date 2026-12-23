const t = Date.UTC(2024, 8, 5, 0, 4, 9), u = Date.UTC(2024, 8, 5, 15, 4, 9);
for (const l of ['en-GB', 'en-IE', 'en-ZA', 'en-AU', 'en-CA', 'en-NZ', 'en-IN']) {
  for (const o of [{ hour: 'numeric', minute: 'numeric', second: 'numeric' }, { hour: 'numeric', minute: 'numeric' }, { hour: 'numeric', minute: '2-digit' }, { hour: 'numeric' }, { hour: '2-digit', minute: '2-digit' }, { hour: 'numeric', minute: 'numeric', second: 'numeric', fractionalSecondDigits: 3 }, { month: 'short', day: 'numeric' }, { dateStyle: 'medium' }, { dateStyle: 'full', timeStyle: 'long' }, { weekday: 'short', hour: 'numeric', minute: 'numeric' }, { month: 'short', day: 'numeric', hour: 'numeric', minute: 'numeric' }, { year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric' }]) {
    const f = new Intl.DateTimeFormat(l, { timeZone: 'UTC', ...o });
    console.log(l, JSON.stringify(o), f.format(t), '|', f.format(u), '|', f.formatToParts(t).map((p) => p.value).join('') === f.format(t));
  }
  const d = new Date(t);
  console.log(l, d.toLocaleTimeString(l, { timeZone: 'UTC' }), '|', d.toLocaleString(l, { timeZone: 'UTC' }), '|', d.toLocaleDateString(l, { timeZone: 'UTC' }), '|', d.toLocaleTimeString(l, { timeZone: 'UTC', hour: 'numeric', minute: 'numeric' }), '|', d.toLocaleTimeString(l, { timeZone: 'UTC', hour12: true }), '|', d.toLocaleTimeString(l, { timeZone: 'UTC', timeStyle: 'short' }));
}