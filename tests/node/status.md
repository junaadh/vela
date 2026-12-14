# Node's test suite under Vela

Node 26.12.1's test/parallel and test/sequential, run by
`crates/vela/tests/node_suite.rs` (see there for how). Written by its report mode.

| | tests |
|---|---|
| total | 5179 |
| pass | 1110 |
| skip | 339 |
| fail | 3730 |

## Commonest failures

| tests | reason | e.g. |
|---|---|---|
| 1041 | error[Error]: '' cannot be required: it is not a JavaScript module | test-assert-partial-deep-equal.js |
| 323 | needs node flags: --expose-internals | test-assert-myers-diff.js |
| 156 | error[AssertionError]: Expected values to be strictly equal: | test-async-hooks-promise-enable-disable.js |
| 155 | error[TypeError]: an object has no method '' | test-async-local-storage-run-scope.js |
| 142 | needs node flags: --experimental-quic --no-warnings | test-quic-address-validation.mjs |
| 130 | error[Error]: Cannot find module: a built-in module Vela has not ported yet | test-blob-file-backed.js |
| 126 | error[AssertionError]: Expected values to be strictly deep-equal: | test-async-hooks-correctly-switch-promise-hook.js |
| 118 | needs node flags: --experimental-quic --experimental-stream-iter --no-warnings | test-quic-callback-error-onstream-async.mjs |
| 109 | error[TypeError]: cannot read properties of undefined (reading '') | test-async-local-storage-http-multiclients.js |
| 109 | needs node flags: --experimental-vfs | test-vfs-access-modes.js |
| 86 | timed out | test-assert-class.js |
| 67 | error[TypeError]: undefined is not a function | test-compile-cache-api-flush.js |
| 54 | exit code 1 | test-async-hooks-enable-disable.js |
| 52 | needs node flags: --expose-gc | test-abort-controller-any-timeout.js |
| 51 | needs node flags: --experimental-stream-iter | test-fs-promises-file-handle-pull.js |
| 46 | error[Error]: Cannot find module '' | test-benchmark-cli.js |
| 44 | needs node flags: --experimental-dtls --no-warnings | test-dtls-alpn-validation.mjs |
| 33 | error: No such file or directory (os error N) | test-benchmark-compare.js |
| 29 | error[AssertionError]: function should not have been called at /Users/moosa.junad/Developer/rust/vela/target/node-suite/test/parallel/test-h | test-http-client-abort-completed-keepalive.js |
| 23 | error[AssertionError]: The expression evaluated to a falsy value: | test-bad-unicode.js |
| 23 | needs node flags: --expose-internals --no-warnings | test-accessor-properties.js |
| 22 | needs node flags: --experimental-bench --no-warnings | test-bench-auto-run.js |
| 22 | needs node flags: --experimental-vm-modules | test-util-inspect-namespace.js |
| 20 | needs node flags: --no-warnings | test-blob-createobjecturl.js |
| 18 | error[AssertionError]: Missing expected exception (TypeError). | test-child-process-exec-abortcontroller-promisified.js |
| 16 | error[AssertionError]: Missing expected exception. | test-c-ares.js |
| 16 | error[Error]: - stderr did not match expectation, checker throws: | test-compile-cache-api-env.js |
| 16 | needs node flags: --permission --allow-fs-read=* | test-permission-child-process-cli.js |
| 14 | AssertionError [ERR_ASSERTION]: Expected values to be strictly equal: | test-cli-options-as-flags.js |
| 14 | TypeError: an object has no method '' | test-process-ref-unref.js |
| 14 | needs node flags: --no-warnings --expose-internals | test-blob.js |
| 13 | TypeError: cannot read properties of undefined (reading '') | test-zlib-zip-coverage.js |
| 12 | error[Error]: write after end | test-http-agent-keepalive.js |
| 12 | needs node flags: --experimental-vfs --expose-internals | test-vfs-invalid-package-json.js |
| 12 | needs node flags: --expose-internals --no-warnings --allow-natives-syntax | test-buffer-isutf8-isascii-fast.js |
| 10 | error[AssertionError]: Test should have aborted but instead exited with exit code N and signal null | test-domain-no-error-handler-abort-on-uncaught-0.js |
| 10 | needs node flags: --permission --allow-fs-read=* --allow-child-process | test-permission-drop-diagnostics-channel.js |
| 8 | needs node flags: --experimental-dtls --no-warnings --expose-internals | test-dtls-accessors.mjs |
| 8 | needs node flags: --inspect=0 --experimental-network-inspection | test-inspector-network-arbitrary-data.js |
| 8 | needs node flags: --pending-deprecation | test-crypto-gcm-explicit-short-tag.js |
| 7 | TypeError [ERR_INVALID_ARG_TYPE]: The "" argument must be of type string. Received function execPath | test-cli-print-promise.mjs |
| 7 | error[ReferenceError]: ReadableStream is not defined | test-readable-from-web-enqueue-then-close.js |
| 7 | error[ReferenceError]: SharedArrayBuffer is not defined | test-buffer-copy.js |
| 7 | error[TypeError]: a class has no method '' | test-module-loading-globalpaths.js |
| 7 | needs node flags: --experimental-web-worker | test-webworker-blob-module-url.js |
| 6 | error: heap limit exceeded | test-crypto-certificate.js |
| 6 | error[AssertionError]: Expected "" to be strictly unequal to: N | test-async-hooks-enable-before-promise-resolve.js |
| 6 | error[AssertionError]: Missing expected exception (Error). | test-child-process-fork-stdio.js |
| 6 | error[Error]: ENOENT: no such file or directory, open '' | test-cli-node-cli-manpage-env-vars.mjs |
| 6 | error[TypeError]: a function has no method '' | test-module-globalpaths-nodepath.js |
| 6 | error[TypeError]: cannot set properties of undefined (setting '') | test-child-process-pipe-dataflow.js |
| 6 | needs node flags: --experimental-shadow-realm | test-shadow-realm-allowed-builtin-modules.js |
| 5 | error[AssertionError]: function should not have been called at file:///Users/moosa.junad/Developer/rust/vela/target/node-suite/test/parallel | test-http-upgrade-server-with-body-and-extras.mjs |
| 5 | error[Error]: foobar | test-domain-ee-implicit.js |
| 5 | error[ReferenceError]: structuredClone is not defined | test-buffer-isascii.js |
| 5 | needs node flags: --abort-on-uncaught-exception | test-process-exception-capture-should-abort-on-uncaught.js |
| 5 | needs node flags: --allow-natives-syntax --expose-internals --no-warnings | test-blocklist-fast-api.js |
| 5 | needs node flags: --expose_gc | test-abortsignal-drop-settled-signals.mjs |
| 5 | needs node flags: --no-use-system-ca | test-tls-get-ca-certificates-worker-no-use-system-ca.js |
| 5 | needs node flags: --permission --allow-fs-read=* --allow-fs-write=* --allow-child-process | test-permission-fs-read-entrypoint.js |

## By module

| module | pass | of |
|---|---|---|
| http | 137 | 429 |
| fs | 189 | 389 |
| http2 | 0 | 290 |
| quic | 0 | 268 |
| tls | 1 | 240 |
| stream | 152 | 232 |
| net | 70 | 174 |
| crypto | 5 | 169 |
| worker | 0 | 152 |
| vfs | 0 | 123 |
| child | 38 | 121 |
| repl | 3 | 109 |
| process | 20 | 104 |
| vm | 0 | 104 |
| zlib | 19 | 90 |
| cluster | 0 | 88 |
| runner | 21 | 85 |
| webcrypto | 0 | 85 |
| debugger | 0 | 83 |
| dgram | 39 | 83 |
| permission | 1 | 80 |
| inspector | 1 | 79 |
| buffer | 45 | 75 |
| diagnostics | 28 | 72 |
| whatwg | 32 | 72 |
| https | 0 | 70 |
| timers | 42 | 61 |
| async | 12 | 56 |
| dtls | 0 | 53 |
| domain | 11 | 50 |
| module | 3 | 38 |
| util | 11 | 37 |
| perf | 6 | 34 |
| dns | 2 | 32 |
| eslint | 0 | 31 |
| internal | 0 | 30 |
| snapshot | 0 | 29 |
| stream2 | 27 | 29 |
| bench | 0 | 28 |
| event | 24 | 28 |
| require | 3 | 25 |
| v8 | 0 | 24 |
| cli | 2 | 23 |
| compile | 0 | 23 |
| sqlite | 0 | 23 |
| console | 17 | 22 |
| readline | 11 | 22 |
| promise | 2 | 20 |
| trace | 0 | 18 |
| fastutf8stream | 0 | 17 |
| path | 13 | 17 |
| performance | 5 | 15 |
| url | 13 | 15 |
| assert | 6 | 14 |
| webstreams | 0 | 14 |
| common | 3 | 13 |
| heap | 0 | 12 |
| watch | 0 | 12 |
| cpu | 0 | 11 |
| pipe | 5 | 11 |
| stdin | 1 | 11 |
| next | 9 | 10 |
| shadow | 0 | 10 |
| errors | 0 | 9 |
| events | 4 | 9 |
| global | 3 | 9 |
| file | 7 | 8 |
| os | 5 | 8 |
| stdout | 5 | 7 |
| webworker | 0 | 7 |
| error | 0 | 6 |
| gc | 0 | 6 |
| node | 0 | 6 |
| eventtarget | 2 | 5 |
| heapdump | 0 | 5 |
| icu | 0 | 5 |
| listen | 0 | 5 |
| readable | 4 | 5 |
| signal | 2 | 5 |
| socket | 1 | 5 |
| stdio | 2 | 5 |
| webstream | 0 | 5 |
| abortsignal | 1 | 4 |
| blob | 0 | 4 |
| cwd | 0 | 4 |
| diagnostic | 0 | 4 |
| inspect | 0 | 4 |
| preload | 0 | 4 |
| promises | 0 | 4 |
| querystring | 3 | 4 |
| source | 0 | 4 |
| stream3 | 4 | 4 |
| string | 3 | 4 |
| uv | 0 | 4 |
| wrap | 0 | 4 |
| benchmark | 0 | 3 |
| blocklist | 0 | 3 |
| debug | 0 | 3 |
| disable | 0 | 3 |
| dotenv | 0 | 3 |
| eval | 0 | 3 |
| filehandle | 1 | 3 |
| microtask | 3 | 3 |
| parse | 0 | 3 |
| performanceobserver | 1 | 3 |
| primordials | 0 | 3 |
| set | 0 | 3 |
| startup | 0 | 3 |
| tcp | 0 | 3 |
| tty | 0 | 3 |
| urlpattern | 0 | 3 |
| warn | 0 | 3 |
| web | 0 | 3 |
| abortcontroller | 0 | 2 |
| als | 0 | 2 |
| config | 0 | 2 |
| dlopen | 0 | 2 |
| domexception | 1 | 2 |
| double | 0 | 2 |
| env | 0 | 2 |
| esm | 0 | 2 |
| eventsource | 1 | 2 |
| exception | 2 | 2 |
| fetch | 0 | 2 |
| force | 0 | 2 |
| handle | 1 | 2 |
| heapsnapshot | 0 | 2 |
| intl | 0 | 2 |
| memory | 0 | 2 |
| messaging | 0 | 2 |
| mime | 0 | 2 |
| no | 0 | 2 |
| npm | 0 | 2 |
| openssl | 0 | 2 |
| outgoing | 2 | 2 |
| queue | 0 | 2 |
| release | 0 | 2 |
| sea | 0 | 2 |
| structuredClone | 0 | 2 |
| sync | 1 | 2 |
| temporal | 0 | 2 |
| throw | 0 | 2 |
| tick | 0 | 2 |
| ttywrap | 1 | 2 |
| uncaught | 2 | 2 |
| unhandled | 0 | 2 |
| websocket | 0 | 2 |
| webstorage | 1 | 2 |
| windows | 0 | 2 |
| abort | 0 | 1 |
| aborted | 0 | 1 |
| accessor | 0 | 1 |
| arm | 1 | 1 |
| asyncresource | 1 | 1 |
| atomics | 0 | 1 |
| bad | 0 | 1 |
| bash | 0 | 1 |
| beforeexit | 1 | 1 |
| binding | 0 | 1 |
| bootstrap | 0 | 1 |
| broadcastchannel | 0 | 1 |
| btoa | 1 | 1 |
| c | 0 | 1 |
| client | 0 | 1 |
| code | 0 | 1 |
| compression | 0 | 1 |
| constants | 0 | 1 |
| corepack | 0 | 1 |
| coverage | 0 | 1 |
| cppheap | 0 | 1 |
| data | 0 | 1 |
| datetime | 0 | 1 |
| delayed | 0 | 1 |
| deprecation | 0 | 1 |
| destroy | 0 | 1 |
| diff | 0 | 1 |
| directory | 0 | 1 |
| dsa | 0 | 1 |
| dummy | 0 | 1 |
| duplex | 1 | 1 |
| emit | 1 | 1 |
| err | 0 | 1 |
| eventemitter | 0 | 1 |
| experimental | 0 | 1 |
| external | 0 | 1 |
| ffi | 0 | 1 |
| fileurltopathbuffer | 0 | 1 |
| finalization | 0 | 1 |
| find | 0 | 1 |
| fixed | 0 | 1 |
| freelist | 0 | 1 |
| freeze | 0 | 1 |
| get | 0 | 1 |
| h2 | 0 | 1 |
| h2leak | 0 | 1 |
| hash | 0 | 1 |
| init | 0 | 1 |
| instanceof | 1 | 1 |
| is | 0 | 1 |
| js | 0 | 1 |
| kill | 1 | 1 |
| macos | 0 | 1 |
| mark | 1 | 1 |
| math | 1 | 1 |
| max | 0 | 1 |
| messagechannel | 0 | 1 |
| messageevent | 0 | 1 |
| messageport | 0 | 1 |
| mock | 1 | 1 |
| navigator | 0 | 1 |
| nodeeventtarget | 0 | 1 |
| options | 0 | 1 |
| package | 0 | 1 |
| pending | 0 | 1 |
| primitive | 0 | 1 |
| priority | 0 | 1 |
| punycode | 0 | 1 |
| quotaexceedederror | 0 | 1 |
| ref | 1 | 1 |
| regression | 1 | 1 |
| resolution | 0 | 1 |
| resource | 0 | 1 |
| safe | 0 | 1 |
| security | 0 | 1 |
| setproctitle | 0 | 1 |
| sigint | 1 | 1 |
| socketaddress | 0 | 1 |
| spawn | 0 | 1 |
| stack | 1 | 1 |
| strace | 0 | 1 |
| streams | 1 | 1 |
| stringbytes | 0 | 1 |
| sys | 0 | 1 |
| testpy | 0 | 1 |
| tojson | 1 | 1 |
| tracing | 0 | 1 |
| tz | 0 | 1 |
| unicode | 0 | 1 |
| utf8 | 1 | 1 |
| validators | 0 | 1 |
| wasm | 0 | 1 |
| weakref | 0 | 1 |
| webapi | 0 | 1 |
| without | 0 | 1 |
| write | 0 | 1 |
| x509 | 0 | 1 |
