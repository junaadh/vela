// en-US Intl.DateTimeFormat and Date toLocale*. Only UTC, +05:00 and Etc/GMT
// zones, so the host IANA lookup is not required.
const log = [];
const t = (name, f) => {
  try {
    log.push(name + " => " + JSON.stringify(f()));
  } catch (error) {
    log.push(name + " => ! " + error.name + " " + error.message);
  }
};
const d = new Date(Date.UTC(2026, 0, 5, 14, 7, 9, 45));
const d2 = new Date(Date.UTC(2026, 6, 23, 0, 30, 0, 0));
const f = (o) => new Intl.DateTimeFormat("en-US", Object.assign({ timeZone: "UTC" }, o));

t("default", () => [d, d2].map((x) => f({}).format(x)));
t("styles", () => ["full", "long", "medium", "short"].map((s) => [f({ dateStyle: s }).format(d), f({ timeStyle: s }).format(d), f({ dateStyle: s, timeStyle: s }).format(d)]));
t("date fields", () => [
  f({ day: "numeric" }).format(d),
  f({ month: "long", day: "numeric" }).format(d),
  f({ year: "2-digit" }).format(d),
  f({ year: "2-digit", month: "short" }).format(d),
  f({ weekday: "long", year: "numeric", month: "long", day: "numeric" }).format(d),
  f({ year: "numeric", day: "numeric" }).format(d),
]);
t("era", () => [f({ era: "short" }).format(d), f({ era: "long", year: "numeric" }).format(new Date(Date.UTC(-5, 2, 1)))]);
t("time fields", () => [
  f({ hour: "numeric" }).format(d),
  f({ hour: "numeric", minute: "numeric" }).format(d),
  f({ hour: "numeric", minute: "numeric", second: "numeric" }).format(d),
  f({ minute: "numeric", second: "numeric" }).format(d),
  f({ hour: "numeric", second: "numeric" }).format(d),
]);
t("fraction", () => [1, 2, 3].map((n) => f({ hour: "numeric", minute: "2-digit", second: "2-digit", fractionalSecondDigits: n }).format(d)));
t("hourCycle", () => ["h11", "h12", "h23", "h24"].map((hourCycle) => f({ hour: "numeric", minute: "numeric", hourCycle }).format(new Date(Date.UTC(2026, 0, 1, 0, 5)))));
t("hour12", () => [true, false].map((hour12) => f({ hour: "numeric", minute: "numeric", hour12, hourCycle: "h11" }).format(new Date(Date.UTC(2026, 0, 1, 0, 5)))));
t("zones", () => ["UTC", "etc/utc", "GMT", "+05:00", "+05", "-0330", "Etc/GMT+5"].map((timeZone) => [
  new Intl.DateTimeFormat("en-US", { timeZone }).resolvedOptions().timeZone,
  new Intl.DateTimeFormat("en-US", { timeZone, timeZoneName: "short" }).format(d),
  new Intl.DateTimeFormat("en-US", { timeZone, timeZoneName: "longOffset" }).format(d),
]));
t("parts", () => f({}).formatToParts(d));
t("range", () => [f({}).formatRange(d, d), f({}).formatRange(d, new Date(+d + 86400000)), f({ month: "long", day: "numeric", year: "numeric" }).formatRange(d, new Date(Date.UTC(2026, 0, 9))), f({ hour: "numeric", minute: "numeric" }).formatRange(d, new Date(+d + 3600000))]);
t("resolved", () => [f({}).resolvedOptions(), f({ dateStyle: "full" }).resolvedOptions(), f({ timeStyle: "short" }).resolvedOptions()]);
t("read order", () => {
  const seen = [];
  new Intl.DateTimeFormat("en-US", new Proxy({ timeZone: "UTC" }, { get(o, k) { seen.push(String(k)); return o[k]; } }));
  return seen;
});
t("bad", () => [{ weekday: "x" }, { timeZone: "Nowhere/City" }, { timeZone: "+24:00" }, { dateStyle: "short", year: "numeric" }, { fractionalSecondDigits: 0 }].map((o) => { try { new Intl.DateTimeFormat("en-US", o); return "ok"; } catch (e) { return e.name + " " + e.message; } }));
t("format values", () => [f({}).format(null), f({}).format(0), (() => { try { return f({}).format(NaN); } catch (e) { return e.name + " " + e.message; } })()]);
t("toLocale", () => [d.toLocaleString(undefined, { timeZone: "UTC" }), d.toLocaleDateString(undefined, { timeZone: "UTC" }), d.toLocaleTimeString(undefined, { timeZone: "UTC" }), d.toLocaleDateString("en-US", { timeZone: "UTC", month: "long" })]);
t("invalid date", () => new Date(NaN).toLocaleString());
t("call", () => [Intl.DateTimeFormat("en-US", { timeZone: "UTC" }).format(d), Intl.DateTimeFormat() instanceof Intl.DateTimeFormat]);
t("bound", () => { const x = f({}); return [x.format === x.format, x.format.name, x.format.length]; });
t("supported", () => Intl.DateTimeFormat.supportedLocalesOf(["EN-us", "en", "xx"]));
t("shape", () => { const p = Object.getOwnPropertyDescriptor(Intl.DateTimeFormat.prototype, "format"); return [Intl.DateTimeFormat.length, p.get.name, Object.prototype.toString.call(f({}))]; });
log.join("\n");
