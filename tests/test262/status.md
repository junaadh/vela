# test262 under Vela

TC39's test262 at the commit in `tests/test262/fetch.sh`, run by
`crates/vela/tests/test262.rs` (see there for how). Written by its report mode.

| | tests |
|---|---|
| total | 52505 |
| pass | 44052 |
| skip | 1125 |
| fail or not run | 7328 |

## Commonest failures under test/intl402/DateTimeFormat (last report)

| tests | reason | e.g. |
|---|---|---|
| 9 | runtime TestNError: Expected SameValue(«», «») to be true | intl402/DateTimeFormat/prototype/formatRange/to-datetime-formattable-with-different-arg-kinds.js |
| 4 | runtime RangeError: Mismatched calendars. | intl402/DateTimeFormat/prototype/format/temporal-objects-not-overlapping-options.js |
| 2 | runtime TestNError: Expected true but got false | intl402/DateTimeFormat/intl-legacy-constructed-symbol.js |
| 2 | runtime TestNError: formatting a PlainDate should work | intl402/DateTimeFormat/prototype/format/temporal-objects-format-with-era.js |
| 2 | runtime TestNError: minDate includes year | intl402/DateTimeFormat/prototype/format/temporal-objects-no-time-clip.js |
| 2 | runtime TestNError: relatedYear component of N-N-NTN:NZ formatted in chinese is missing Expected SameValue(«», «») to be false | intl402/DateTimeFormat/prototype/formatRangeToParts/chinese-calendar-dates.js |
| 2 | runtime TestNError: relatedYear component of N-N-NTN:NZ formatted in dangi is missing Expected SameValue(«», «») to be false | intl402/DateTimeFormat/prototype/formatRangeToParts/dangi-calendar-dates.js |
| 2 | runtime TestNError: source for entry N Expected SameValue(«», «») to be true | intl402/DateTimeFormat/prototype/formatRangeToParts/en-US.js |
| 2 | runtime TestNError: weekday part should be a valid weekday name, got: undefined | intl402/DateTimeFormat/prototype/formatRangeToParts/temporal-objects-no-time-clip-weekday.js |
| 1 | runtime TestNError: Expected [Object {type: "", value: "", source: ""}, Object {type: "", value: "", source: ""}, Object {type: "", value: " | intl402/DateTimeFormat/prototype/formatRangeToParts/temporal-objects-resolved-time-zone.js |
| 1 | runtime TestNError: German weekday without year Expected SameValue(«», «») to be true | intl402/DateTimeFormat/prototype/format/german-weekday-no-year.js |
| 1 | runtime TestNError: Only hc Unicode extension value is present. (With hour option.) Expected SameValue(«», «») to be true | intl402/DateTimeFormat/prototype/resolvedOptions/resolved-locale-with-hc-unicode.js |
| 1 | runtime TestNError: Resolved calendar Expected SameValue(«», «») to be true | intl402/DateTimeFormat/prototype/resolvedOptions/calendar.js |
| 1 | runtime TestNError: Resolved locale for locale=en-u-ca-isoN with calendar=invalid Expected SameValue(«», «») to be true | intl402/DateTimeFormat/prototype/resolvedOptions/resolved-calendar-unicode-extensions-and-options.js |
| 1 | runtime TestNError: Resolved locale for locale=en-u-hc-hN with hourCycle=hN Expected SameValue(«», «») to be true | intl402/DateTimeFormat/prototype/resolvedOptions/resolved-hour-cycle-unicode-extensions-and-options.js |
| 1 | runtime TestNError: Resolved locale for locale=en-u-nu-arab with numberingSystem=invalid Expected SameValue(«», «») to be true | intl402/DateTimeFormat/prototype/resolvedOptions/resolved-numbering-system-unicode-extensions-and-options.js |
| 1 | runtime TestNError: Result for full with {} Expected SameValue(«», «») to be true | intl402/DateTimeFormat/prototype/format/timedatestyle-en.js |
| 1 | runtime TestNError: Time zone created from string "" Expected SameValue(«», «») to be true | intl402/DateTimeFormat/timezone-case-insensitive.js |
| 1 | runtime TestNError: Time zone name Australia/Canberra should be preserved and not canonicalized to Australia/Sydney Expected SameValue(«», « | intl402/DateTimeFormat/canonicalize-timezone.js |
| 1 | runtime TestNError: Time zone name Etc/GMT should be preserved and not canonicalized to '' Expected SameValue(«», «») to be true | intl402/DateTimeFormat/canonicalize-utc-timezone.js |
| 1 | runtime TestNError: actual[N].type should be yearName Expected SameValue(«», «») to be true | intl402/DateTimeFormat/prototype/formatToParts/related-year-zh.js |
| 1 | runtime TestNError: calendar ID is canonicalized (option) Expected SameValue(«», «») to be true | intl402/DateTimeFormat/canonicalize-calendar.js |
| 1 | runtime TestNError: chinese calendar date should have year part Expected SameValue(«», «») to be false | intl402/DateTimeFormat/prototype/formatToParts/lunisolar-leap-months.js |
| 1 | runtime TestNError: date = N-N-N[u-ca=buddhist], year Expected SameValue(«», «») to be true | intl402/DateTimeFormat/prototype/formatToParts/compare-to-temporal.js |
| 1 | runtime TestNError: date = N-N-N[u-ca=chinese], monthCode Expected SameValue(«», «») to be true | intl402/DateTimeFormat/prototype/formatToParts/compare-to-temporal-lunisolar.js |
| 1 | runtime TestNError: dateResult includes min year | intl402/DateTimeFormat/prototype/formatRange/temporal-objects-no-time-clip.js |
| 1 | runtime TestNError: en-US-u-nu-arab: display without fractionalSecondDigits Expected SameValue(«», «») to be true | intl402/DateTimeFormat/prototype/format/numbering-system.js |
| 1 | runtime TestNError: formatRange with extreme dates should include weekday names, got: undefined, undefined NaN, NaN | intl402/DateTimeFormat/prototype/formatRange/temporal-objects-no-time-clip-weekday.js |
| 1 | runtime TestNError: islamic-civil eras (Anno Domini,Anno Domini) should be unique Expected SameValue(«», «») to be true | intl402/DateTimeFormat/prototype/formatToParts/era.js |
| 1 | runtime TestNError: max date should include day N in Arabic-Indic digits, got: NaN/NaN/NaN | intl402/DateTimeFormat/prototype/format/temporal-objects-no-time-clip-non-latin-numerals.js |
| 1 | runtime TestNError: min date formatted with weekday should include a weekday name, got: undefined, undefined NaN, NaN | intl402/DateTimeFormat/prototype/format/temporal-objects-no-time-clip-weekday.js |
| 1 | runtime TestNError: plain datetimes Expected SameValue(«», «») to be true | intl402/DateTimeFormat/prototype/formatRange/temporal-objects-resolved-time-zone.js |
| 1 | runtime TestNError: return value of Intl.DateTimeFormat constructor Expected SameValue(«», «») to be true | intl402/DateTimeFormat/intl-legacy-constructed-symbol-property.js |
| 1 | runtime TypeError: Cannot read properties of undefined (reading '') | intl402/DateTimeFormat/prototype/formatRangeToParts/temporal-objects-no-time-clip.js |
| 1 | runtime TypeError: Method Intl.DateTimeFormat.prototype.resolvedOptions called on incompatible receiver [object Intl.DateTimeFormat] | intl402/DateTimeFormat/intl-legacy-constructed-symbol-on-unwrap.js |
| 1 | runtime TypeError: undefined is not a constructor | intl402/DateTimeFormat/proto-from-ctor-realm.js |

## By area

| area | pass | skip | of |
|---|---|---|---|
| annexB/built-ins | 84 | 35 | 229 |
| annexB/language | 524 | 26 | 845 |
| built-ins/AbstractModuleSource | 0 | 8 | 8 |
| built-ins/AggregateError | 21 | 0 | 25 |
| built-ins/Array | 2861 | 0 | 3094 |
| built-ins/ArrayBuffer | 144 | 29 | 222 |
| built-ins/ArrayIteratorPrototype | 26 | 0 | 28 |
| built-ins/AsyncDisposableStack | 99 | 0 | 104 |
| built-ins/AsyncFromSyncIteratorPrototype | 38 | 0 | 38 |
| built-ins/AsyncFunction | 16 | 0 | 18 |
| built-ins/AsyncGeneratorFunction | 9 | 0 | 23 |
| built-ins/AsyncGeneratorPrototype | 48 | 0 | 48 |
| built-ins/AsyncIteratorPrototype | 4 | 0 | 13 |
| built-ins/Atomics | 187 | 9 | 398 |
| built-ins/BigInt | 74 | 0 | 77 |
| built-ins/Boolean | 50 | 0 | 51 |
| built-ins/DataView | 534 | 11 | 560 |
| built-ins/Date | 608 | 0 | 614 |
| built-ins/DisposableStack | 91 | 0 | 93 |
| built-ins/Error | 54 | 35 | 93 |
| built-ins/FinalizationRegistry | 31 | 0 | 47 |
| built-ins/Function | 406 | 0 | 509 |
| built-ins/GeneratorFunction | 9 | 0 | 23 |
| built-ins/GeneratorPrototype | 61 | 0 | 61 |
| built-ins/Infinity | 6 | 0 | 6 |
| built-ins/Iterator | 12 | 226 | 723 |
| built-ins/JSON | 162 | 0 | 166 |
| built-ins/Map | 173 | 0 | 207 |
| built-ins/MapIteratorPrototype | 5 | 0 | 11 |
| built-ins/Math | 305 | 10 | 327 |
| built-ins/NaN | 6 | 0 | 6 |
| built-ins/NativeErrors | 70 | 0 | 94 |
| built-ins/Number | 334 | 0 | 340 |
| built-ins/Object | 3145 | 0 | 3415 |
| built-ins/Promise | 638 | 89 | 736 |
| built-ins/Proxy | 245 | 1 | 311 |
| built-ins/Reflect | 134 | 0 | 153 |
| built-ins/RegExp | 1865 | 0 | 1897 |
| built-ins/RegExpStringIteratorPrototype | 16 | 0 | 17 |
| built-ins/Set | 376 | 0 | 384 |
| built-ins/SetIteratorPrototype | 5 | 0 | 11 |
| built-ins/ShadowRealm | 0 | 64 | 64 |
| built-ins/SharedArrayBuffer | 100 | 0 | 105 |
| built-ins/String | 1102 | 0 | 1238 |
| built-ins/StringIteratorPrototype | 6 | 0 | 7 |
| built-ins/SuppressedError | 18 | 0 | 22 |
| built-ins/Symbol | 78 | 0 | 98 |
| built-ins/Temporal | 4601 | 0 | 4628 |
| built-ins/ThrowTypeError | 11 | 0 | 14 |
| built-ins/TypedArray | 1306 | 8 | 1453 |
| built-ins/TypedArrayConstructors | 633 | 8 | 744 |
| built-ins/Uint8Array | 8 | 2 | 70 |
| built-ins/WeakMap | 111 | 0 | 141 |
| built-ins/WeakRef | 24 | 0 | 29 |
| built-ins/WeakSet | 82 | 0 | 85 |
| built-ins/decodeURI | 52 | 0 | 55 |
| built-ins/decodeURIComponent | 53 | 0 | 56 |
| built-ins/encodeURI | 28 | 0 | 31 |
| built-ins/encodeURIComponent | 28 | 0 | 31 |
| built-ins/eval | 7 | 0 | 10 |
| built-ins/global | 27 | 0 | 29 |
| built-ins/isFinite | 12 | 0 | 15 |
| built-ins/isNaN | 12 | 0 | 15 |
| built-ins/parseFloat | 51 | 0 | 54 |
| built-ins/parseInt | 49 | 0 | 55 |
| built-ins/undefined | 8 | 0 | 8 |
| intl402/Array | 1 | 0 | 2 |
| intl402/BigInt | 7 | 0 | 11 |
| intl402/Collator | 30 | 0 | 66 |
| intl402/Date | 10 | 0 | 12 |
| intl402/DateTimeFormat | 194 | 0 | 248 |
| intl402/DisplayNames | 4 | 0 | 57 |
| intl402/DurationFormat | 102 | 0 | 110 |
| intl402/FallbackSymbol | 0 | 0 | 2 |
| intl402/Intl | 1 | 0 | 66 |
| intl402/ListFormat | 53 | 0 | 81 |
| intl402/Locale | 0 | 0 | 191 |
| intl402/Number | 4 | 0 | 7 |
| intl402/NumberFormat | 87 | 0 | 253 |
| intl402/PluralRules | 2 | 0 | 58 |
| intl402/RelativeTimeFormat | 0 | 0 | 80 |
| intl402/Segmenter | 48 | 0 | 79 |
| intl402/String | 8 | 0 | 19 |
| intl402/Temporal | 2047 | 0 | 2071 |
| intl402/TypedArray | 1 | 0 | 1 |
| intl402/constructors-string-and-single-element-array.js | 1 | 0 | 1 |
| intl402/constructors-taint-Object-prototype-2.js | 1 | 0 | 1 |
| intl402/constructors-taint-Object-prototype.js | 1 | 0 | 1 |
| intl402/default-locale-is-canonicalized.js | 1 | 0 | 1 |
| intl402/default-locale-is-supported.js | 0 | 0 | 1 |
| intl402/fallback-locales-are-supported.js | 1 | 0 | 1 |
| intl402/language-tags-canonicalized.js | 0 | 0 | 1 |
| intl402/language-tags-invalid.js | 0 | 0 | 1 |
| intl402/language-tags-valid.js | 1 | 0 | 1 |
| intl402/language-tags-with-underscore.js | 0 | 0 | 1 |
| intl402/supportedLocalesOf-consistent-with-resolvedOptions.js | 0 | 0 | 1 |
| intl402/supportedLocalesOf-default-locale-and-zxx-locale.js | 0 | 0 | 1 |
| intl402/supportedLocalesOf-duplicate-elements-removed.js | 0 | 0 | 1 |
| intl402/supportedLocalesOf-empty-and-undefined.js | 0 | 0 | 1 |
| intl402/supportedLocalesOf-locales-arg-coered-to-object.js | 0 | 0 | 1 |
| intl402/supportedLocalesOf-locales-arg-empty-array.js | 0 | 0 | 1 |
| intl402/supportedLocalesOf-returned-array-elements-are-not-frozen.js | 0 | 0 | 1 |
| intl402/supportedLocalesOf-taint-Array-2.js | 0 | 0 | 1 |
| intl402/supportedLocalesOf-taint-Array.js | 0 | 0 | 1 |
| intl402/supportedLocalesOf-test-option-localeMatcher.js | 0 | 0 | 1 |
| intl402/supportedLocalesOf-throws-if-element-not-string-or-object.js | 1 | 0 | 1 |
| intl402/supportedLocalesOf-unicode-extensions-ignored.js | 0 | 0 | 1 |
| language/arguments-object | 258 | 0 | 263 |
| language/asi | 98 | 0 | 102 |
| language/block-scope | 102 | 0 | 145 |
| language/comments | 49 | 0 | 52 |
| language/computed-property-names | 44 | 0 | 48 |
| language/destructuring | 15 | 0 | 19 |
| language/directive-prologue | 46 | 0 | 62 |
| language/eval-code | 210 | 0 | 347 |
| language/export | 3 | 0 | 3 |
| language/expressions | 8931 | 415 | 11241 |
| language/function-code | 204 | 0 | 217 |
| language/future-reserved-words | 55 | 0 | 55 |
| language/global-code | 31 | 0 | 42 |
| language/identifier-resolution | 8 | 0 | 14 |
| language/identifiers | 229 | 0 | 268 |
| language/import | 16 | 113 | 129 |
| language/keywords | 25 | 0 | 25 |
| language/line-terminators | 31 | 0 | 41 |
| language/literals | 518 | 0 | 536 |
| language/module-code | 561 | 4 | 601 |
| language/punctuators | 11 | 0 | 11 |
| language/reserved-words | 26 | 0 | 27 |
| language/rest-parameters | 21 | 0 | 21 |
| language/source-text | 1 | 0 | 1 |
| language/statementList | 80 | 0 | 80 |
| language/statements | 7819 | 32 | 9457 |
| language/types | 104 | 0 | 113 |
| language/white-space | 67 | 0 | 67 |
