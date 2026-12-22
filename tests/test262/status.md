# test262 under Vela

TC39's test262 at the commit in `tests/test262/fetch.sh`, run by
`crates/vela/tests/test262.rs` (see there for how). Written by its report mode.

| | tests |
|---|---|
| total | 52505 |
| pass | 37132 |
| skip | 1125 |
| fail or not run | 14248 |

## Commonest failures under test/ (last report)

| tests | reason | e.g. |
|---|---|---|
| 6208 | runtime ReferenceError: Temporal is not defined | built-ins/Temporal/Duration/basic.js |
| 932 | runtime TestNError: Expected SameValue(«», «») to be true | annexB/built-ins/RegExp/prototype/compile/pattern-regexp-flags-defined.js |
| 560 | runtime TypeError: cannot read properties of undefined (reading '') | built-ins/AggregateError/proto-from-ctor-realm.js |
| 504 | runtime TestNError: Expected a TypeError to be thrown but no exception was thrown at all | built-ins/Array/prototype/entries/resizable-buffer.js |
| 459 | TestNError: TestNError: Expected SameValue(«», «») to be true | language/expressions/async-generator/dstr/ary-ptrn-elem-id-init-fn-name-arrow.js |
| 444 | runtime TestNError: Expected a TestNError to be thrown but no exception was thrown at all | built-ins/JSON/parse/reviver-array-define-prop-err.js |
| 383 | runtime TypeError: an object has no method '' | annexB/built-ins/RegExp/prototype/Symbol.split/Symbol.match-getter-recompiles-source.js |
| 369 | expected SyntaxError at parse, got string: TestN: This statement should not be evaluated. at runtime | language/asi/S7.9_A6.2_T5.js |
| 331 | runtime ReferenceError: Iterator is not defined | built-ins/Iterator/concat/completed-after-abrupt-completion.js |
| 288 | runtime SyntaxError: Strict mode code may not include a with statement (<eval>.js:N:N) | built-ins/Proxy/has/call-with.js |
| 190 | runtime SyntaxError: Declaration is not allowed (<eval>.js:N:N) | annexB/language/eval-code/direct/func-if-decl-else-decl-a-eval-func-block-scoping.js |
| 186 | runtime TestNError: Expected a ReferenceError to be thrown but no exception was thrown at all | built-ins/Function/internals/Construct/derived-this-uninitialized.js |
| 176 | Error: Cannot find module '' imported from /Users/moosa.junad/Developer/rust/vela/target/testN/<eval>.js | language/expressions/dynamic-import/assignment-expression/cover-parenthesized-expr.js |
| 139 | runtime TypeError: attributes on array elements are unsupported | built-ins/Array/length/define-own-prop-length-no-value-order.js |
| 119 | runtime TestNError: Calling as constructor Expected a TypeError but got a ReferenceError | built-ins/Temporal/Duration/compare/not-a-constructor.js |
| 119 | runtime TypeError: Cannot convert undefined or null to object | annexB/built-ins/RegExp/prototype/compile/length.js |
| 112 | harness atomicsHelper.js: TypeError: cannot read properties of undefined (reading '') | built-ins/Atomics/notify/bigint/notify-all-on-loc.js |
| 85 | runtime SyntaxError: `` is already declared in this scope (<eval>.js:N:N) | built-ins/Function/15.3.2.1-11-1.js |
| 67 | runtime TestNError: Expected a TypeError but got a ReferenceError | built-ins/Iterator/concat/arguments-checked-in-order.js |
| 66 | runtime TestNError: Expected a TestNError but got a TypeError | annexB/built-ins/RegExp/prototype/compile/flags-to-string-err.js |
| 58 | runtime TestNError: Expected a RangeError but got a ReferenceError | built-ins/Temporal/Duration/from/argument-object-invalid.js |
| 45 | runtime TestNError: The value of `` is "" Expected SameValue(«», «») to be true | built-ins/Atomics/waitAsync/bad-range.js |
| 42 | Error: Cannot find package '' imported from /Users/moosa.junad/Developer/rust/vela/target/testN/ | language/expressions/dynamic-import/assignment-expression/additive-expr.js |
| 39 | runtime SyntaxError: `` is already declared in this scope | annexB/language/function-code/block-decl-func-skip-arguments.js |
| 38 | synthesized code parses: Error { error: (N..N, ExpectedSemiForExprStmt { expr: N..N }) } | language/identifiers/start-zwj-escaped.js |
| 36 | runtime TestNError: length descriptor value should be N; length value should be N | built-ins/Array/length.js |
| 33 | runtime ReferenceError: f is not defined | annexB/language/eval-code/direct/func-block-decl-eval-func-block-scoping.js |
| 32 | runtime EvalError: Code generation from strings disallowed for this context | built-ins/AsyncGeneratorFunction/has-instance.js |
| 32 | runtime SyntaxError: super outside a derived class (<eval>.js:N:N) | language/computed-property-names/object/accessor/getter-super.js |
| 31 | runtime TypeError: undefined is not a function | annexB/language/eval-code/direct/func-block-decl-eval-func-existing-fn-no-init.js |
| 29 | runtime SyntaxError: Invalid access to super (<eval>.js:N:N) | language/eval-code/direct/super-prop-method.js |
| 28 | runtime TestNError: isConstructor invoked with a non-function value | annexB/built-ins/String/prototype/anchor/not-a-constructor.js |
| 24 | runtime TestNError: Expected a SyntaxError to be thrown but no exception was thrown at all | language/eval-code/direct/export.js |
| 24 | runtime TestNError: should not be called | built-ins/String/prototype/match/cstm-matcher-on-bigint-primitive.js |
| 23 | timed out | built-ins/Array/fromAsync/asyncitems-arraylike-too-long.js |
| 21 | error: typed copy out of bounds | built-ins/TypedArray/prototype/copyWithin/coerced-target-start-end-shrink.js |
| 20 | runtime SyntaxError: Expected '', got '' (<eval>.js:N:N) | annexB/language/statements/for-in/nonstrict-initializer.js |
| 19 | runtime TestNError: Expected a RangeError but got a TypeError | built-ins/ArrayBuffer/prototype/transfer/new-length-excessive.js |
| 19 | runtime TestNError: Expected a TypeError to be thrown but no exception was thrown at all (Testing with BigIntNArray and makeResizableArrayBu | built-ins/TypedArray/prototype/entries/BigInt/detached-buffer.js |
| 19 | runtime TestNError: Expected a TypeError to be thrown but no exception was thrown at all (Testing with FloatNArray and makeResizableArrayBuf | built-ins/TypedArray/prototype/entries/detached-buffer.js |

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
| built-ins/Date | 600 | 0 | 614 |
| built-ins/DisposableStack | 91 | 0 | 93 |
| built-ins/Error | 54 | 35 | 93 |
| built-ins/FinalizationRegistry | 31 | 0 | 47 |
| built-ins/Function | 406 | 0 | 509 |
| built-ins/GeneratorFunction | 9 | 0 | 23 |
| built-ins/GeneratorPrototype | 61 | 0 | 61 |
| built-ins/Infinity | 6 | 0 | 6 |
| built-ins/Iterator | 12 | 226 | 723 |
| built-ins/JSON | 149 | 0 | 166 |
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
| built-ins/Temporal | 0 | 0 | 4628 |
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
| intl402/DateTimeFormat | 45 | 0 | 248 |
| intl402/DisplayNames | 4 | 0 | 57 |
| intl402/DurationFormat | 0 | 0 | 110 |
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
| intl402/Temporal | 0 | 0 | 2071 |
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
