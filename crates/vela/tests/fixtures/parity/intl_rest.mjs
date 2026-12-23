// Remaining en-US Intl services, localeCompare, and an ASCII sort.
const log = [];
const t = (name, f) => {
  try {
    const value = f();
    log.push(name + " => " + JSON.stringify(value, (k, x) => (x === undefined ? "<undefined>" : typeof x === "bigint" ? x + "n" : x)));
  } catch (error) {
    log.push(name + " => ! " + error.name + " " + error.message);
  }
};
const sign = (x) => (x > 0 ? 1 : x < 0 ? -1 : 0);

t("keys", () => Reflect.ownKeys(Intl).map(String).filter((k) => k !== "DurationFormat"));
t("plural", () => {
  const p = new Intl.PluralRules("en-US");
  return [p.select(1), p.select(2), p.select(1.5), p.resolvedOptions(), new Intl.PluralRules("en-US", { type: "ordinal" }).select(1)];
});
t("plural range", () => new Intl.PluralRules("en-US").selectRange(1, 2));
t("rtf", () => {
  const r = new Intl.RelativeTimeFormat("en-US", { numeric: "auto" });
  return [r.format(-1, "day"), r.format(0, "second"), r.format(1.5, "hour"), r.formatToParts(2, "day"), r.resolvedOptions()];
});
t("list", () => {
  const l = new Intl.ListFormat("en-US");
  return [l.format(["a", "b", "c"]), l.formatToParts(["a", "b"]), new Intl.ListFormat("en-GB").format(["a", "b", "c"]), new Intl.ListFormat("en-US", { type: "unit", style: "narrow" }).format(["a", "b"])];
});
t("collator", () => {
  const c = new Intl.Collator("en-US");
  return [sign(c.compare("a", "A")), sign(c.compare("a1", "a10")), c.resolvedOptions(), c.compare.name, c.compare.length];
});
t("ascii sort", () => ["b", "A", "a", "10", "2", "_", "-", "ä", "a"].sort((a, b) => a.localeCompare(b)));
t("numeric sort", () => ["file10.txt", "file2.txt", "file1.txt"].sort(new Intl.Collator("en-US", { numeric: true }).compare));
t("localeCompare", () => ["undefined".localeCompare(), sign("a".localeCompare("B")), String.prototype.localeCompare.call(12, "12")]);
t("locale", () => {
  const l = new Intl.Locale("EN-latn-us");
  return [l.toString(), l.language, l.region, l.maximize().toString(), new Intl.Locale("iw").toString(), Intl.getCanonicalLocales(["EN-us", "iw"])];
});
t("names", () => {
  const d = new Intl.DisplayNames("en-US", { type: "region" });
  return [d.of("US"), d.of("GB"), d.of("ZZ"), new Intl.DisplayNames("en-US", { type: "language" }).of("en-US")];
});
t("segment", () => [...new Intl.Segmenter("en-US", { granularity: "word" }).segment("can't stop")].map((p) => [p.segment, p.isWordLike]));
t("supported", () => [Intl.supportedValuesOf("calendar").length, Intl.PluralRules.supportedLocalesOf(["en", "EN-us", "xx"])]);
t("bad plural", () => new Intl.PluralRules("en_US"));
t("bad localeCompare", () => "a".localeCompare("b", "en_US"));
log.join("\n");
