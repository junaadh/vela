// en-US Intl.NumberFormat and Number/BigInt toLocaleString.
const log = [];
const t = (name, f) => {
  try {
    const value = f();
    log.push(name + " => " + JSON.stringify(value, (k, x) => (typeof x === "bigint" ? x + "n" : x)));
  } catch (error) {
    log.push(name + " => ! " + error.name + " " + error.message);
  }
};
const nf = (o, l) => new Intl.NumberFormat(l === undefined ? "en-US" : l, o);
const fmt = (o, v) => nf(o).format(v);

t("decimal", () => [0, -0, 1.005, 1234.5678, 1234567.5, NaN, Infinity, -Infinity].map((v) => fmt({}, v)));
t("percent", () => [fmt({ style: "percent" }, 1.005), fmt({ style: "percent", maximumFractionDigits: 2 }, 1.005)]);
t("compact", () => [999, 1000, 1499, 999999, 1e15, 55.55].map((v) => fmt({ notation: "compact" }, v)));
t("compact long", () => fmt({ notation: "compact", compactDisplay: "long" }, 1500000));
t("scientific", () => [fmt({ notation: "scientific" }, 1234.5678), fmt({ notation: "engineering" }, 0.00012345)]);
t("currency", () => ["USD", "JPY", "KWD", "CHF"].map((c) => fmt({ style: "currency", currency: c }, -1234.5)));
t("currency name", () => [fmt({ style: "currency", currency: "USD", currencyDisplay: "name" }, 1), fmt({ style: "currency", currency: "JPY", currencyDisplay: "name" }, 1)]);
t("accounting", () => fmt({ style: "currency", currency: "USD", currencySign: "accounting" }, -1));
t("unit", () => [fmt({ style: "unit", unit: "kilometer", unitDisplay: "long" }, 2), fmt({ style: "unit", unit: "byte", unitDisplay: "narrow" }, 1.5)]);
t("sign", () => ["auto", "never", "always", "exceptZero", "negative"].map((signDisplay) => fmt({ signDisplay }, -0)));
t("rounding", () => [1.25, 1.35, 2.5].map((v) => fmt({ roundingMode: "halfEven", maximumFractionDigits: 1 }, v)));
t("exact", () => [fmt({ maximumFractionDigits: 2 }, 1.005), fmt({ maximumFractionDigits: 20 }, "12345678901234567890.123456789"), fmt({}, 10n ** 30n)]);
t("digits", () => [fmt({ minimumIntegerDigits: 3 }, 5.5), fmt({ maximumSignificantDigits: 3 }, 1234567), fmt({ roundingIncrement: 5, minimumFractionDigits: 2, maximumFractionDigits: 2 }, 1.234)]);
t("grouping", () => [fmt({ useGrouping: "min2" }, 1234), fmt({ useGrouping: false }, 1234), nf({ useGrouping: true }).resolvedOptions().useGrouping]);
t("parts", () => nf({}).formatToParts(-1234.5));
t("range", () => [nf({}).formatRange(1, 2), nf({}).formatRange(1, 1), nf({}).formatRange(-1, 1)]);
t("resolved", () => nf({ style: "currency", currency: "usd" }).resolvedOptions());
t("locale", () => [new Intl.NumberFormat("en-US").resolvedOptions().locale, new Intl.NumberFormat("xx").resolvedOptions().locale]);
t("call", () => [Intl.NumberFormat("en-US").format(1000), Intl.NumberFormat() instanceof Intl.NumberFormat]);
t("bound", () => { const f = nf({}).format; return [f(1000), f.name, f.length, nf({}).format === nf({}).format]; });
t("supported", () => Intl.NumberFormat.supportedLocalesOf(["EN-us", "en", "xx"]));
t("toLocaleString", () => [(1234567.5).toLocaleString(), (0.5).toLocaleString(undefined, { style: "percent" }), 123456789012345678901234567890n.toLocaleString()]);
t("patched Intl", () => { const o = Intl.NumberFormat; Intl.NumberFormat = 1; try { return (1000).toLocaleString(); } finally { Intl.NumberFormat = o; } });
t("bad currency", () => nf({ style: "currency" }));
t("bad unit", () => nf({ style: "unit", unit: "parsec" }));
log.join("\n");
