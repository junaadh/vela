const date = new Date(0);
console.log(new Intl.DateTimeFormat('en-GB', { timeZone: 'UTC', dateStyle: 'full' }).format(date));
console.log(new Intl.NumberFormat('de-DE', { style: 'currency', currency: 'EUR' }).format(1234.5));
console.log(new Intl.Collator('sv').compare('a', 'b'), new Intl.PluralRules('en').select(1));
console.log(new Intl.RelativeTimeFormat('en').format(-1, 'day'), new Intl.ListFormat('en').format(['a', 'b']));
console.log([...new Intl.Segmenter('en', { granularity: 'word' }).segment('a b')].length);
console.log((1234567.8).toLocaleString('en-US'), date.toLocaleDateString('fr-FR', { timeZone: 'UTC' }));
