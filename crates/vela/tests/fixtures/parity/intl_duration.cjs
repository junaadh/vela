// Intl.DurationFormat texts, parts, and option errors for en-US.
const lines = [];
const log = (...values) => lines.push(values.map(String).join(' '));
const q = (v) => JSON.stringify(v);
const t = (name, f) => {
  try { log(name, q(f())); }
  catch (e) { log(name, '!', e.name, e.message); }
};

t('keys', () => Reflect.ownKeys(Intl).map(String));
t('locale', () => new Intl.DurationFormat().resolvedOptions().locale);
t('resolved', () => new Intl.DurationFormat('en-US').resolvedOptions());
t('digital resolved', () => new Intl.DurationFormat('en-US', { style: 'digital' }).resolvedOptions());
t('long', () => new Intl.DurationFormat('en-US', { style: 'long' }).format({ hours: 1, minutes: 2, seconds: 3 }));
t('short', () => new Intl.DurationFormat('en-US').format({ hours: 1, minutes: 2, seconds: 3 }));
t('narrow', () => new Intl.DurationFormat('en-US', { style: 'narrow' }).format({ hours: 1, minutes: 2, seconds: 3 }));
t('digital', () => new Intl.DurationFormat('en-US', { style: 'digital' }).format({ hours: 1, minutes: 2, seconds: 3 }));
t('digital zero', () => new Intl.DurationFormat('en-US', { style: 'digital' }).format({ hours: 0, minutes: 0, seconds: 0 }));
t('digital ms', () => new Intl.DurationFormat('en-US', { style: 'digital' }).format({ hours: 1, minutes: 2, seconds: 3, milliseconds: 4 }));
t('all units', () => new Intl.DurationFormat('en-US').format({ years: 1, months: 2, weeks: 3, days: 4, hours: 5, minutes: 6, seconds: 7, milliseconds: 8, microseconds: 9, nanoseconds: 10 }));
t('negative', () => new Intl.DurationFormat('en-US').format({ hours: -1, minutes: -2, seconds: -3 }));
t('parts', () => new Intl.DurationFormat('en-US').formatToParts({ hours: 1, minutes: 2 }));
t('parts digital', () => new Intl.DurationFormat('en-US', { style: 'digital' }).formatToParts({ minutes: 1, seconds: 2, milliseconds: 3 }));
t('always', () => new Intl.DurationFormat('en-US', { hoursDisplay: 'always' }).format({ minutes: 2 }));
t('hours numeric', () => new Intl.DurationFormat('en-US', { hours: '2-digit' }).format({ hours: 1, minutes: 2 }));
t('ms numeric', () => new Intl.DurationFormat('en-US', { milliseconds: 'numeric' }).format({ milliseconds: 1 }));
t('string', () => new Intl.DurationFormat('en-US').format('P1Y2M3W4DT5H6M7.00800901S'));
t('string digital', () => new Intl.DurationFormat('en-US', { style: 'digital' }).format('PT1H2M3S'));
t('supported', () => Intl.DurationFormat.supportedLocalesOf(['en', 'EN-us', 'xx']));
t('empty', () => new Intl.DurationFormat('en-US').format({}));
t('mixed', () => new Intl.DurationFormat('en-US').format({ hours: 1, minutes: -2 }));
t('fraction field', () => new Intl.DurationFormat('en-US').format({ seconds: 1.5 }));
t('bad style', () => new Intl.DurationFormat('en-US', { style: 'digital', minutes: 'short' }));
t('no new', () => Intl.DurationFormat());
t('tag', () => Object.prototype.toString.call(new Intl.DurationFormat()));

module.exports = lines.join('\n');
