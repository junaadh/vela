//! Shared Clap definitions for direct invocation, vela run and suite directives.
use clap::Args;

#[derive(Args, Default)]
pub struct Loader {
    /// Add a package exports/imports condition.
    #[arg(short = 'C', long = "conditions", value_name = "CONDITION")]
    pub conditions: Vec<String>,
    /// Resolve dependencies through their symbolic links.
    #[arg(long)]
    pub preserve_symlinks: bool,
    /// Preserve the symbolic link to the entry file.
    #[arg(long)]
    pub preserve_symlinks_main: bool,
    /// Take packages from this file, which says where each is, and not from node_modules.
    #[arg(long = "experimental-package-map", value_name = "FILE")]
    pub package_map: Option<std::path::PathBuf>,
    /// Disable native addons.
    #[arg(long)]
    pub no_addons: bool,
}

#[cfg(feature = "node")]
impl Loader {
    /// For Node's library, as `NodeFlags::values`.
    pub fn values(&self) -> Vec<String> {
        let mut values: Vec<String> = Vec::new();
        for condition in &self.conditions {
            values.extend(["--conditions".into(), condition.clone()]);
        }
        if let Some(map) = &self.package_map {
            values.extend(["--experimental-package-map".into(), map.display().to_string()]);
        }
        for (name, given, value) in [
            ("--addons", self.no_addons, "false"),
            ("--preserve-symlinks", self.preserve_symlinks, "true"),
            ("--preserve-symlinks-main", self.preserve_symlinks_main, "true"),
        ] {
            if given {
                values.extend([name.into(), value.into()]);
            }
        }
        values
    }
}

/// Whether a switch is marked as one that does nothing here: it is taken, and not in the help.
#[cfg(feature = "node")]
fn is_idle(marks: &[bool]) -> bool {
    !marks.is_empty()
}

// Declare both spellings together, and say in the help what the one does that is shown. Clap handles ordering, including an
// explicit reversal of a default, before we serialize the bootstrap options.
#[cfg(feature = "node")]
macro_rules! switches {
    ($($on:ident, $off:ident, $key:literal, $help:literal, $hide:literal $(, was $old:literal)? $(, idle $idle:literal)?;)*) => {
        #[derive(Args, Default)]
        pub struct NodeFlags {
            $(
                // On whatever `=value` follows it, as in Node.
                #[doc = $help]
                #[arg(long = $key, aliases = [stringify!($on) $(, $old)?], overrides_with = stringify!($off), hide = is_idle(&[$($idle)?]) || $hide,
                    num_args = 0..=1, require_equals = true, default_missing_value = "", value_name = "VALUE")]
                pub $on: Option<String>,
                #[doc = $help]
                #[arg(long = concat!("no-", $key), aliases = [stringify!($off) $(, concat!("no-", $old))?], overrides_with = stringify!($on), hide = is_idle(&[$($idle)?]) || !$hide,
                    num_args = 0..=1, require_equals = true, default_missing_value = "", value_name = "VALUE")]
                pub $off: Option<String>,
            )*
            /// Set the initial Error.stackTraceLimit.
            #[arg(long, alias = "stack_trace_limit", require_equals = true, value_name = "N", value_parser = stack_limit)]
            pub stack_trace_limit: Option<i32>,
            /// What Math.random starts from, for the same numbers each time.
            #[arg(long, alias = "random_seed", require_equals = true, value_name = "N", allow_hyphen_values = true)]
            pub random_seed: Option<i32>,
            /// How many threads V8 may use: there is none of its pool here.
            #[arg(long, alias = "v8_pool_size", value_name = "N", hide = true, allow_hyphen_values = true)]
            pub v8_pool_size: Option<i32>,
            /// What `Object.prototype.__proto__` is: delete or throw.
            #[arg(long = "disable-proto", alias = "disable_proto", value_name = "MODE")]
            pub disable_proto: Option<String>,
            /// The initial process.title.
            #[arg(long, value_name = "TITLE", value_parser = given::<String>)]
            pub title: Option<String>,
            /// How unhandled promise rejections are reported.
            #[arg(long, alias = "unhandled_rejections", require_equals = true, value_name = "MODE", value_parser = unhandled_rejections_mode)]
            pub unhandled_rejections: Option<String>,
            /// Warn when require() loads an ES module: all, or no-node-modules.
            #[arg(long, alias = "trace_require_module", value_name = "MODE", value_parser = traced_requires)]
            pub trace_require_module: Option<String>,
            /// Maximum HTTP header size in bytes.
            #[arg(long = "max-http-header-size", alias = "max_http_header_size", value_name = "N")]
            pub max_http_header_size: Option<u32>,
            /// The order of the addresses `dns.lookup` gives: verbatim, ipv4first or ipv6first.
            #[arg(long = "dns-result-order", alias = "dns_result_order", value_name = "ORDER")]
            pub dns_result_order: Option<String>,
            /// Write process warnings to a file instead of stderr.
            #[arg(long = "redirect-warnings", alias = "redirect_warnings", value_name = "FILE")]
            pub redirect_warnings: Option<String>,
            /// Do not print warnings of this code or type.
            #[arg(long = "disable-warning", alias = "disable_warning", value_name = "CODE")]
            pub disable_warning: Vec<String>,
            /// Use a module's hooks for the modules loaded, as `module.register` does.
            #[arg(long = "experimental-loader", aliases = ["experimental_loader", "loader"], value_name = "MODULE", value_parser = given::<String>)]
            pub experimental_loader: Vec<String>,
            /// How long one address is tried before the next, in milliseconds.
            #[arg(long = "network-family-autoselection-attempt-timeout", value_name = "MS")]
            pub network_family_autoselection_attempt_timeout: Option<u32>,
            /// The default of tls.DEFAULT_CIPHERS.
            #[arg(long = "tls-cipher-list", alias = "tls_cipher_list", value_name = "CIPHERS")]
            pub tls_cipher_list: Option<String>,
            /// Log the keys of TLS connections to a file.
            #[arg(long = "tls-keylog", alias = "tls_keylog", value_name = "FILE")]
            pub tls_keylog: Option<String>,
            /// Where diagnostic reports are written; the working directory without it.
            #[arg(long = "report-dir", aliases = ["report_dir", "report-directory", "report_directory"], value_name = "FOLDER", value_parser = given::<String>)]
            pub report_dir: Option<String>,
            /// End the program when it still runs after this long (30s, 5m), and say what it was doing.
            #[arg(long = "process-timeout", alias = "process_timeout", value_name = "DURATION")]
            pub process_timeout: Option<String>,
            /// The name of diagnostic reports, or stdout or stderr.
            #[arg(long = "report-filename", alias = "report_filename", value_name = "FILE", value_parser = given::<String>)]
            pub report_filename: Option<String>,
            /// Write a diagnostic report when this signal comes, instead of SIGUSR2.
            #[arg(long = "report-signal", alias = "report_signal", value_name = "SIGNAL", value_parser = given::<String>)]
            pub report_signal: Option<String>,
            /// Write a heap snapshot when this signal comes.
            #[arg(long = "heapsnapshot-signal", alias = "heapsnapshot_signal", value_name = "SIGNAL", value_parser = given::<String>)]
            pub heapsnapshot_signal: Option<String>,
            /// Write this many heap snapshots at most when the heap is full, before that ends the program.
            #[arg(long = "heapsnapshot-near-heap-limit", alias = "heapsnapshot_near_heap_limit", value_name = "N", value_parser = snapshots_near_limit, allow_hyphen_values = true)]
            pub heapsnapshot_near_heap_limit: Option<u32>,
            /// Where heap snapshots are written; the working directory without it.
            #[arg(long = "diagnostic-dir", alias = "diagnostic_dir", value_name = "FOLDER", value_parser = given::<String>)]
            pub diagnostic_dir: Option<String>,
            /// Let a program under --permission read this file or folder, or `*` for all.
            #[arg(long = "allow-fs-read", alias = "allow_fs_read", value_name = "PATH", value_parser = given::<String>)]
            pub allow_fs_read: Vec<String>,
            /// Let a program under --permission write this file or folder, or `*` for all.
            #[arg(long = "allow-fs-write", alias = "allow_fs_write", value_name = "PATH", value_parser = given::<String>)]
            pub allow_fs_write: Vec<String>,
        }

        impl NodeFlags {
            pub fn values(&self) -> Vec<String> {
                let mut values = Vec::new();
                $(
                    if self.$on.is_some() || self.$off.is_some() {
                        values.extend([concat!("--", $key).into(), self.$on.is_some().to_string()]);
                    }
                )*
                if let Some(limit) = self.stack_trace_limit {
                    values.extend(["--stack-trace-limit".into(), limit.to_string()]);
                }
                if let Some(threads) = self.v8_pool_size {
                    values.extend(["--v8-pool-size".into(), threads.to_string()]);
                }
                if let Some(mode) = &self.unhandled_rejections {
                    values.extend(["--unhandled-rejections".into(), mode.clone()]);
                }
                if let Some(mode) = &self.trace_require_module {
                    values.extend(["--trace-require-module".into(), mode.clone()]);
                }
                if let Some(size) = self.max_http_header_size {
                    values.extend(["--max-http-header-size".into(), size.to_string()]);
                }
                if let Some(file) = &self.redirect_warnings {
                    values.extend(["--redirect-warnings".into(), file.clone()]);
                }
                for (name, paths) in [("--allow-fs-read", &self.allow_fs_read), ("--allow-fs-write", &self.allow_fs_write)] {
                    for path in paths {
                        values.extend([name.into(), path.clone()]);
                    }
                }
                for module in &self.experimental_loader {
                    values.extend(["--experimental-loader".into(), module.clone()]);
                }
                if let Some(count) = self.heapsnapshot_near_heap_limit {
                    values.extend(["--heapsnapshot-near-heap-limit".into(), count.to_string()]);
                }
                for code in &self.disable_warning {
                    values.extend(["--disable-warning".into(), code.clone()]);
                }
                if let Some(wait) = self.network_family_autoselection_attempt_timeout {
                    values.extend(["--network-family-autoselection-attempt-timeout".into(), wait.to_string()]);
                }
                if let Some(order) = &self.dns_result_order {
                    values.extend(["--dns-result-order".into(), order.clone()]);
                }
                for (name, value) in [("--tls-cipher-list", &self.tls_cipher_list), ("--tls-keylog", &self.tls_keylog),
                    ("--report-dir", &self.report_dir), ("--report-filename", &self.report_filename), ("--report-signal", &self.report_signal),
                    ("--heapsnapshot-signal", &self.heapsnapshot_signal), ("--diagnostic-dir", &self.diagnostic_dir), ("--process-timeout", &self.process_timeout),
                    ("--title", &self.title),
                    ("--disable-proto", &self.disable_proto)] {
                    if let Some(value) = value {
                        values.extend([name.into(), value.clone()]);
                    }
                }
                values
            }

            /// Two options that Node does not take together.
            pub fn conflict(&self) -> Option<&'static str> {
                let found = [
                    (&self.use_openssl_ca, &self.use_bundled_ca, "either --use-openssl-ca or --use-bundled-ca can be used, not both"),
                    (&self.tls_min_v1_3, &self.tls_max_v1_2, "either --tls-min-v1.3 or --tls-max-v1.2 can be used, not both"),
                    (&self.use_openssl_ca, &self.use_system_ca, "either --use-openssl-ca or --use-system-ca can be used, not both"),
                ];
                if self.report_on_process_timeout.is_some() && self.process_timeout.is_none() {
                    return Some("--report-on-process-timeout must be used with --process-timeout");
                }
                found.into_iter().find(|(one, other, _)| one.is_some() && other.is_some()).map(|(.., message)| message)
            }
        }
    }
}

#[cfg(feature = "node")]
impl NodeFlags {
    /// `require` of an ES module throws, as before Node 22.12.
    pub fn refuses_required_modules(&self) -> bool {
        self.no_require_module.is_some()
    }

    /// The built-ins these flags add.
    pub fn gates(&self) -> vela::Gates {
        vela::Gates::default()
            .with(vela::Gates::STREAM_ITER, self.experimental_stream_iter.is_some())
            .with(vela::Gates::VFS, self.experimental_vfs.is_some())
            .with(vela::Gates::VM_MODULES, self.experimental_vm_modules.is_some())
            .with(vela::Gates::BENCH, self.experimental_bench.is_some())
            .with(vela::Gates::IMPORT_TEXT, self.experimental_import_text.is_some())
            .with(vela::Gates::DEFER, self.js_defer_import_eval.is_some())
            .with(vela::Gates::NO_SQLITE, self.no_experimental_sqlite.is_some())
    }
}

#[cfg(feature = "node")]
switches! {
    enable_source_maps, no_enable_source_maps, "enable-source-maps", "Map stack frames to original source locations.", false;
    warnings, no_warnings, "warnings", "Suppress default warning output.", true;
    deprecation, no_deprecation, "deprecation", "Suppress deprecation warnings.", true;
    trace_warnings, no_trace_warnings, "trace-warnings", "Print warning stacks.", false;
    trace_deprecation, no_trace_deprecation, "trace-deprecation", "Print deprecation stacks.", false;
    throw_deprecation, no_throw_deprecation, "throw-deprecation", "Throw deprecation warnings.", false;
    pending_deprecation, no_pending_deprecation, "pending-deprecation", "Enable pending deprecation warnings.", false;
    expose_gc, no_expose_gc, "expose-gc", "Expose the garbage collector as gc().", false;
    allow_natives_syntax, no_allow_natives_syntax, "allow-natives-syntax", "Let code call functions of the engine as %Name(): those that Node's tests use.", false;
    expose_internals, no_expose_internals, "expose-internals", "Allow imports of internal Node modules.", false;
    experimental_stream_iter, no_experimental_stream_iter, "experimental-stream-iter", "Enable the iterable streams API.", false;
    experimental_bench, no_experimental_bench, "experimental-bench", "Enable the benchmark module and runner.", false;
    experimental_import_text, no_experimental_import_text, "experimental-import-text", "Let import attributes say type: 'text'.", false;
    experimental_sqlite, no_experimental_sqlite, "experimental-sqlite", "Leave out the SQLite module.", true;
    experimental_vfs, no_experimental_vfs, "experimental-vfs", "Enable the virtual file system module.", false;
    permission, no_permission, "permission", "Refuse files, processes, sockets and addons that no --allow- flag grants.", false;
    permission_audit, no_permission_audit, "permission-audit", "Tell of what --permission would refuse, and allow it.", false;
    allow_addons, no_allow_addons, "allow-addons", "Let a program under --permission load native addons.", false;
    allow_child_process, no_allow_child_process, "allow-child-process", "Let a program under --permission start processes.", false;
    allow_ffi, no_allow_ffi, "allow-ffi", "Let a program under --permission use the foreign function interface.", false;
    allow_fs_vfs, no_allow_fs_vfs, "allow-fs-vfs", "Let a program under --permission mount virtual file systems.", false;
    allow_inspector, no_allow_inspector, "allow-inspector", "Let a program under --permission use the inspector.", false;
    allow_net, no_allow_net, "allow-net", "Let a program under --permission use the network.", false;
    allow_openssl_store, no_allow_openssl_store, "allow-openssl-store", "Let a program under --permission load keys from stores.", false;
    allow_wasi, no_allow_wasi, "allow-wasi", "Let a program under --permission use WASI.", false;
    allow_worker, no_allow_worker, "allow-worker", "Let a program under --permission start workers.", false;
    experimental_import_meta_resolve, no_experimental_import_meta_resolve, "experimental-import-meta-resolve", "Let import.meta.resolve take the URL to start from as its second argument.", false;
    experimental_wasm_modules, no_experimental_wasm_modules, "experimental-wasm-modules", "WebAssembly files are modules all the same: nothing to do.", true, idle true;
    entry_url, no_entry_url, "entry-url", "The program is a URL, not a file.", false;
    jitless, no_jitless, "jitless", "Make no machine code: the interpreter runs all JavaScript, and there is no WebAssembly.", false;
    experimental_websocket, no_experimental_websocket, "experimental-websocket", "Leave out the WebSocket global.", true;
    experimental_webstorage, no_experimental_webstorage, "experimental-webstorage", "Leave out the Web Storage globals.", true;
    force_node_api_uncaught_exceptions_policy, no_force_node_api_uncaught_exceptions_policy, "force-node-api-uncaught-exceptions-policy", "Report what thread-safe functions of addons throw as uncaught.", false;
    abort_on_uncaught_exception, no_abort_on_uncaught_exception, "abort-on-uncaught-exception", "Abort instead of exiting on an uncaught exception.", false;
    insecure_http_parser, no_insecure_http_parser, "insecure-http-parser", "Use an HTTP parser that accepts invalid headers.", false;
    use_system_ca, no_use_system_ca, "use-system-ca", "Use the system CA store.", false;
    use_openssl_ca, no_use_openssl_ca, "use-openssl-ca", "Use OpenSSL's default CA store.", false;
    use_bundled_ca, no_use_bundled_ca, "use-bundled-ca", "Use the bundled CA store.", false;
    tls_min_v1_0, no_tls_min_v1_0, "tls-min-v1.0", "Set the default TLS minimum to TLSv1.0.", false;
    tls_min_v1_1, no_tls_min_v1_1, "tls-min-v1.1", "Set the default TLS minimum to TLSv1.1.", false;
    tls_min_v1_2, no_tls_min_v1_2, "tls-min-v1.2", "Set the default TLS minimum to TLSv1.2.", false;
    tls_min_v1_3, no_tls_min_v1_3, "tls-min-v1.3", "Set the default TLS minimum to TLSv1.3.", false;
    tls_max_v1_2, no_tls_max_v1_2, "tls-max-v1.2", "Set the default TLS maximum to TLSv1.2.", false;
    tls_max_v1_3, no_tls_max_v1_3, "tls-max-v1.3", "Set the default TLS maximum to TLSv1.3.", false;
    network_family_autoselection, no_network_family_autoselection, "network-family-autoselection", "Try only the first address of a host, and not both families in turn.", true;
    require_module, no_require_module, "require-module", "Refuse ES modules in require().", true, was "experimental-require-module";
    js_defer_import_eval, no_js_defer_import_eval, "js-defer-import-eval", "V8's flag for import defer.", false;
    js_source_phase_imports, no_js_source_phase_imports, "js-source-phase-imports", "V8's flag for import source, which is always on: nothing to do.", true, idle true;
    harmony_import_attributes, no_harmony_import_attributes, "harmony-import-attributes", "V8's flag for import attributes, which are always on: nothing to do.", true, idle true;
    experimental_web_worker, no_experimental_web_worker, "experimental-web-worker", "Have the browsers' Worker as a global.", false;
    experimental_vm_modules, no_experimental_vm_modules, "experimental-vm-modules", "Have vm.SourceTextModule and vm.SyntheticModule.", false;
    experimental_print_required_tla, no_experimental_print_required_tla, "experimental-print-required-tla", "Show where a module that require() refuses awaits.", false;
    trace_env, no_trace_env, "trace-env", "Print each access to process.env.", false;
    trace_exit, no_trace_exit, "trace-exit", "Show the stack when the program calls process.exit().", false;
    frozen_intrinsics, no_frozen_intrinsics, "frozen-intrinsics", "Freeze the built-in objects and their prototypes.", false;
    disallow_code_generation_from_strings, no_disallow_code_generation_from_strings, "disallow-code-generation-from-strings", "Refuse eval and new Function: an EvalError.", false;
    zero_fill_buffers, no_zero_fill_buffers, "zero-fill-buffers", "Every new Buffer is zeroed: nothing to do.", false, idle true;
    async_context_frame, no_async_context_frame, "async-context-frame", "Node's choice of how async context is kept: nothing to do.", true, idle true;
    concurrent_array_buffer_sweeping, no_concurrent_array_buffer_sweeping, "concurrent-array-buffer-sweeping", "A V8 flag about its collector: nothing to do.", true, idle true;
    concurrent_recompilation, noconcurrent_recompilation, "concurrent-recompilation", "A V8 flag about its compiler: nothing to do.", true, idle true;
    debug_arraybuffer_allocations, no_debug_arraybuffer_allocations, "debug-arraybuffer-allocations", "A Node debug flag: nothing to do.", false, idle true;
    enable_sharedarraybuffer_per_context, no_enable_sharedarraybuffer_per_context, "enable-sharedarraybuffer-per-context", "A V8 flag: nothing to do.", false, idle true;
    gc_interval, no_gc_interval, "gc-interval", "A V8 flag about its collector: nothing to do.", false, idle true;
    maglev, no_maglev, "maglev", "A V8 flag about its compiler: nothing to do.", true, idle true;
    predictable_gc_schedule, no_predictable_gc_schedule, "predictable-gc-schedule", "A V8 flag about its collector: nothing to do.", false, idle true;
    stress_compaction, no_stress_compaction, "stress-compaction", "A V8 flag about its collector: nothing to do.", false, idle true;
    report_compact, no_report_compact, "report-compact", "Write diagnostic reports on one line.", false;
    report_exclude_env, no_report_exclude_env, "report-exclude-env", "Leave the environment out of diagnostic reports.", false;
    report_exclude_network, no_report_exclude_network, "report-exclude-network", "Leave the network interfaces out of diagnostic reports.", false;
    report_on_fatalerror, no_report_on_fatalerror, "report-on-fatalerror", "Write a diagnostic report when the heap is full.", false;
    report_on_process_timeout, no_report_on_process_timeout, "report-on-process-timeout", "Write a diagnostic report when --process-timeout ends the program.", false;
    report_on_signal, no_report_on_signal, "report-on-signal", "Write a diagnostic report when a signal comes.", false;
    report_uncaught_exception, no_report_uncaught_exception, "report-uncaught-exception", "Write a diagnostic report of an uncaught error.", false;
    strip_types, no_strip_types, "strip-types", "Look for no tests in TypeScript files.", true, was "experimental-strip-types";
    test_only, no_test_only, "test-only", "Run only the tests marked with the only option.", false;
    test_force_exit, no_test_force_exit, "test-force-exit", "Exit once every known test has finished.", false;
    test_randomize, no_test_randomize, "test-randomize", "Run tests in a random order.", false;
    test_update_snapshots, no_test_update_snapshots, "test-update-snapshots", "Regenerate the snapshots of tests.", false;
    test_coverage_include_all, no_test_coverage_include_all, "test-coverage-include-all", "Leave files that no test loads out of the coverage.", true;
    experimental_test_coverage, no_experimental_test_coverage, "experimental-test-coverage", "Collect no coverage from the test runner.", true;
    experimental_test_module_mocks, no_experimental_test_module_mocks, "experimental-test-module-mocks", "Leave out module mocks in the test runner.", true;
}

// The options of Node's test runner that take a value, as `internal/options` reads them.
#[cfg(feature = "node")]
macro_rules! test_values {
    (one { $($one:ident: $kind:ty, $one_key:literal, $one_help:literal;)* } list { $($list:ident, $list_key:literal, $list_help:literal;)* }) => {
        #[derive(Args, Default)]
        #[command(next_help_heading = "Test runner")]
        pub struct TestFlags {
            $(
                #[doc = $one_help]
                #[arg(long = $one_key, value_name = "VALUE", value_parser = given::<$kind>)]
                pub $one: Option<$kind>,
            )*
            $(
                #[doc = $list_help]
                #[arg(long = $list_key, value_name = "VALUE", value_parser = given::<String>)]
                pub $list: Vec<String>,
            )*
            /// How the test files are kept apart: `process` or `none`.
            #[arg(long, alias = "experimental-test-isolation", value_name = "MODE", value_parser = test_isolation)]
            pub test_isolation: Option<String>,
        }

        impl TestFlags {
            pub fn values(&self) -> Vec<String> {
                let mut values = Vec::new();
                $(
                    if let Some(value) = &self.$one {
                        values.extend([concat!("--", $one_key).into(), value.to_string()]);
                    }
                )*
                $(
                    for value in &self.$list {
                        values.extend([concat!("--", $list_key).into(), value.clone()]);
                    }
                )*
                if let Some(mode) = &self.test_isolation {
                    values.extend(["--test-isolation".into(), mode.clone()]);
                }
                values
            }
        }
    }
}

#[cfg(feature = "node")]
test_values! {
    one {
        test_concurrency: u64, "test-concurrency", "How many test files run at once.";
        test_timeout: u64, "test-timeout", "Fail tests that take longer, in milliseconds.";
        test_random_seed: i64, "test-random-seed", "The seed of the random test order.";
        test_shard: String, "test-shard", "Run one part of the test files: index/total.";
        test_global_setup: String, "test-global-setup", "A module to run before and after all tests.";
        test_rerun_failures: String, "test-rerun-failures", "Rerun only what failed, by the state kept in this file.";
        test_coverage_branches: u64, "test-coverage-branches", "Minimum percentage of covered branches.";
        test_coverage_functions: u64, "test-coverage-functions", "Minimum percentage of covered functions.";
        test_coverage_lines: u64, "test-coverage-lines", "Minimum percentage of covered lines.";
    }
    list {
        test_name_pattern, "test-name-pattern", "Run the tests whose name matches.";
        test_skip_pattern, "test-skip-pattern", "Skip the tests whose name matches.";
        test_reporter, "test-reporter", "Report test results with spec, tap, dot, junit, lcov or a module.";
        test_reporter_destination, "test-reporter-destination", "Where the reporter of the same position writes.";
        experimental_test_tag_filter, "experimental-test-tag-filter", "Run the tests whose tags match the expression.";
        test_coverage_include, "test-coverage-include", "Files to include in coverage.";
        test_coverage_exclude, "test-coverage-exclude", "Files to exclude from coverage.";
    }
}

/// The options of Node's benchmark runner that take a value.
#[cfg(feature = "node")]
#[derive(Args, Default)]
#[command(next_help_heading = "Benchmark runner")]
pub struct BenchFlags {
    /// How the benchmark files are kept apart: `process` or `none`.
    #[arg(long, value_name = "MODE", value_parser = bench_isolation)]
    pub bench_isolation: Option<String>,
    /// Run the benchmarks whose name matches.
    #[arg(long, value_name = "PATTERN", value_parser = given::<String>)]
    pub bench_name_pattern: Option<String>,
    /// Report benchmark results with spec, json or a module.
    #[arg(long, value_name = "REPORTER", value_parser = given::<String>)]
    pub bench_reporter: Vec<String>,
    /// Where the reporter of the same position writes.
    #[arg(long, value_name = "FILE", value_parser = given::<String>)]
    pub bench_reporter_destination: Vec<String>,
    /// How many samples of each benchmark are measured.
    #[arg(long, value_name = "COUNT", value_parser = |value: &str| count(value, "--bench-samples"))]
    pub bench_samples: Option<u64>,
    /// How many samples are taken, and not reported, before those.
    #[arg(long, value_name = "COUNT", value_parser = |value: &str| count(value, "--bench-warmup"))]
    pub bench_warmup: Option<u64>,
}

#[cfg(feature = "node")]
impl BenchFlags {
    pub fn values(&self) -> Vec<String> {
        let mut values = Vec::new();
        let one = [
            ("--bench-isolation", self.bench_isolation.clone()),
            ("--bench-name-pattern", self.bench_name_pattern.clone()),
            ("--bench-samples", self.bench_samples.map(|count| count.to_string())),
            ("--bench-warmup", self.bench_warmup.map(|count| count.to_string())),
        ];
        for (name, value) in one {
            values.extend(value.into_iter().flat_map(|value| [name.into(), value]));
        }
        for (name, list) in [("--bench-reporter", &self.bench_reporter), ("--bench-reporter-destination", &self.bench_reporter_destination)] {
            values.extend(list.iter().flat_map(|value| [name.into(), value.clone()]));
        }
        values
    }
}

/// A whole number: Node reads these strictly.
#[cfg(feature = "node")]
fn count(value: &str, option: &str) -> Result<u64, String> {
    value.parse().map_err(|_| format!("invalid value for {option}"))
}

#[cfg(feature = "node")]
fn bench_isolation(value: &str) -> Result<String, String> {
    match value {
        "process" | "none" => Ok(value.to_owned()),
        _ => Err("invalid value for --bench-isolation".to_owned()),
    }
}

/// Node takes `--name=` for an option without its value.
#[cfg(feature = "node")]
fn given<T: std::str::FromStr<Err: std::fmt::Display>>(value: &str) -> Result<T, String> {
    if value.is_empty() {
        return Err("requires an argument".to_owned());
    }
    value.parse().map_err(|error: T::Err| error.to_string())
}

#[cfg(feature = "node")]
fn snapshots_near_limit(value: &str) -> Result<u32, String> {
    match value.parse::<i64>() {
        Ok(count) => u32::try_from(count).map_err(|_| "must not be negative".to_owned()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(feature = "node")]
fn traced_requires(value: &str) -> Result<String, String> {
    match value {
        "all" | "no-node-modules" => Ok(value.to_owned()),
        "" => Err("requires an argument".to_owned()),
        _ => Err("invalid value for --trace-require-module".to_owned()),
    }
}

#[cfg(feature = "node")]
fn test_isolation(value: &str) -> Result<String, String> {
    match value {
        "process" | "none" => Ok(value.to_owned()),
        _ => Err("invalid value for --test-isolation".to_owned()),
    }
}

#[cfg(feature = "node")]
fn stack_limit(value: &str) -> Result<i32, String> {
    value
        .parse()
        .map_err(|_| format!("--stack-trace-limit={value} requires an integer"))
}

#[cfg(feature = "node")]
fn unhandled_rejections_mode(value: &str) -> Result<String, String> {
    match value {
        "throw" | "strict" | "warn" | "none" | "warn-with-error-code" => Ok(value.to_owned()),
        _ => Err(format!(
            "--unhandled-rejections={value} must be throw, strict, warn, none, or warn-with-error-code"
        )),
    }
}

/// Node's `ParseNodeOptionsEnvVar`: a space separates, a double quote opens or closes a string
/// (and is dropped), a backslash escapes the next character inside one. The errors end in a
/// newline, as Node's do.
pub fn split_node_options(value: &str) -> Result<Vec<String>, &'static str> {
    let mut tokens: Vec<String> = Vec::new();
    let mut quoted = false;
    let mut fresh = true;
    let mut chars = value.chars();
    while let Some(mut c) = chars.next() {
        if c == '\\' && quoted {
            match chars.next() {
                Some(escaped) => c = escaped,
                None => return Err("invalid value for NODE_OPTIONS (invalid escape)\n"),
            }
        } else if c == ' ' && !quoted {
            fresh = true;
            continue;
        } else if c == '"' {
            quoted = !quoted;
            continue;
        }
        if fresh {
            tokens.push(c.to_string());
        } else if let Some(last) = tokens.last_mut() {
            last.push(c);
        }
        fresh = false;
    }
    if quoted {
        return Err("invalid value for NODE_OPTIONS (unterminated string)\n");
    }
    Ok(tokens)
}

/// The ids of the options Node does not take from `NODE_OPTIONS` (its `kAllowedInEnvvar`
/// marks the others), among those the direct command line has: what evaluates, checks,
/// prints or tests instead of running a program, Vela's own `--errors`, `--env-file`, which
/// Node reads before `NODE_OPTIONS`. `--stack-size` is V8's and not one of the few V8 options Node lets through.
const NOT_IN_ENV: &[&str] = &[
    "node_version", "config_file", "default_config_file", "eval", "print", "print_result", "check", "interactive", "test", "bench", "stack_size", "random_seed",
    "env_file", "env_file_if_exists", "process_timeout", "report_on_process_timeout", "no_report_on_process_timeout",
    "experimental_test_tag_filter", "expose_internals", "no_expose_internals",
    "allow_natives_syntax", "no_allow_natives_syntax", "test_force_exit", "no_test_force_exit", "test_concurrency", "test_timeout", "test_update_snapshots",
    "no_test_update_snapshots", "experimental_test_coverage", "no_experimental_test_coverage",
    "experimental_test_module_mocks", "no_experimental_test_module_mocks",
    "errors", "args",
];

/// What an option takes, as `options_parser::OptionType`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Switch,
    Text,
    List,
    Integer,
    Unsigned,
    NoOp,
    /// One of V8's: a switch, or with a value after `=`.
    V8,
}

/// One of Node's options.
pub struct NodeOption {
    pub name: &'static str,
    pub kind: Kind,
    /// `NODE_OPTIONS` may have it.
    pub in_env: bool,
    /// Its namespace in a `--config-file`, or "".
    pub namespace: &'static str,
}

const fn option(name: &'static str, kind: Kind, in_env: bool, namespace: &'static str) -> NodeOption {
    NodeOption { name, kind, in_env, namespace }
}

/// Node's options that `NODE_OPTIONS` or a namespace of a `--config-file` may have, as its
/// `getCLIOptionsInfo` tells of them. A `no-` form of a switch goes without saying. In `NODE_OPTIONS`
/// those Vela does not have are accepted and ignored.
#[rustfmt::skip]
pub const OPTIONS: &[NodeOption] = {
    use Kind::{Integer, List, NoOp, Switch, Text, Unsigned, V8};
    &[
        option("abort-on-uncaught-exception", V8, true, ""),
        option("addons", Switch, true, ""),
        option("allow-addons", Switch, true, "permission"),
        option("allow-child-process", Switch, true, "permission"),
        option("allow-ffi", Switch, true, "permission"),
        option("allow-fs-read", List, true, "permission"),
        option("allow-fs-vfs", Switch, true, "permission"),
        option("allow-fs-write", List, true, "permission"),
        option("allow-inspector", Switch, true, "permission"),
        option("allow-net", Switch, true, "permission"),
        option("allow-openssl-store", Switch, true, "permission"),
        option("allow-wasi", Switch, true, "permission"),
        option("allow-worker", Switch, true, "permission"),
        option("async-context-frame", Switch, true, ""),
        option("bench", Switch, false, "bench"),
        option("bench-isolation", Text, true, "bench"),
        option("bench-name-pattern", Text, true, "bench"),
        option("bench-reporter", List, true, "bench"),
        option("bench-reporter-destination", List, true, "bench"),
        option("bench-samples", Unsigned, true, "bench"),
        option("bench-warmup", Unsigned, true, "bench"),
        option("conditions", List, true, ""),
        option("cpu-prof", Switch, true, ""),
        option("cpu-prof-dir", Text, true, ""),
        option("cpu-prof-interval", Unsigned, true, ""),
        option("cpu-prof-name", Text, true, ""),
        option("debug-arraybuffer-allocations", Switch, true, ""),
        option("deprecation", Switch, true, ""),
        option("diagnostic-dir", Text, true, ""),
        option("disable-proto", Text, true, ""),
        option("disable-sigusr1", Switch, true, ""),
        option("disable-warning", List, true, ""),
        option("disable-wasm-trap-handler", Switch, true, ""),
        option("disallow-code-generation-from-strings", V8, true, ""),
        option("dns-result-order", Text, true, ""),
        option("enable-etw-stack-walking", V8, true, ""),
        option("enable-fips", Switch, true, ""),
        option("enable-fips-indicator-events", Switch, true, ""),
        option("enable-source-maps", Switch, true, ""),
        option("entry-url", Switch, true, ""),
        option("experimental-abortcontroller", NoOp, true, ""),
        option("experimental-addon-modules", Switch, true, ""),
        option("experimental-bench", Switch, true, ""),
        option("experimental-detect-module", Switch, true, ""),
        option("experimental-dtls", NoOp, true, ""),
        option("experimental-eventsource", Switch, true, ""),
        option("experimental-fetch", NoOp, true, ""),
        option("experimental-ffi", Switch, true, ""),
        option("experimental-global-customevent", NoOp, true, ""),
        option("experimental-global-navigator", Switch, true, ""),
        option("experimental-global-webcrypto", NoOp, true, ""),
        option("experimental-import-meta-resolve", Switch, true, ""),
        option("experimental-import-text", Switch, true, ""),
        option("experimental-json-modules", NoOp, true, ""),
        option("experimental-loader", List, true, ""),
        option("experimental-modules", NoOp, true, ""),
        option("experimental-package-map", Text, true, ""),
        option("experimental-print-required-tla", Switch, true, ""),
        option("experimental-quic", NoOp, true, ""),
        option("experimental-repl-await", Switch, true, ""),
        option("experimental-report", NoOp, true, ""),
        option("experimental-require-module", Switch, true, ""),
        option("experimental-shadow-realm", Switch, true, ""),
        option("experimental-specifier-resolution", NoOp, true, ""),
        option("experimental-sqlite", Switch, true, ""),
        option("experimental-stream-iter", Switch, true, ""),
        option("experimental-test-coverage", Switch, false, "test"),
        option("experimental-test-module-mocks", Switch, false, "test"),
        option("experimental-test-tag-filter", List, false, "test"),
        option("experimental-top-level-await", NoOp, true, ""),
        option("experimental-vfs", Switch, true, ""),
        option("experimental-vm-modules", Switch, true, ""),
        option("experimental-wasi-unstable-preview1", NoOp, true, ""),
        option("experimental-wasm-modules", NoOp, true, ""),
        option("experimental-web-worker", Switch, true, ""),
        option("experimental-websocket", Switch, true, ""),
        option("experimental-webstorage", Switch, true, ""),
        option("experimental-worker", NoOp, true, ""),
        option("expose-gc", V8, true, ""),
        option("extra-info-on-fatal-exception", Switch, true, ""),
        option("force-async-hooks-checks", Switch, true, ""),
        option("force-context-aware", Switch, true, ""),
        option("force-fips", Switch, true, ""),
        option("force-node-api-uncaught-exceptions-policy", Switch, true, ""),
        option("frozen-intrinsics", Switch, true, ""),
        option("global-search-paths", Switch, true, ""),
        option("heap-prof", Switch, true, ""),
        option("heap-prof-dir", Text, true, ""),
        option("heap-prof-interval", Unsigned, true, ""),
        option("heap-prof-name", Text, true, ""),
        option("heapsnapshot-near-heap-limit", Integer, true, ""),
        option("heapsnapshot-signal", Text, true, ""),
        option("http-parser", NoOp, true, ""),
        option("icu-data-dir", Text, true, ""),
        option("import", List, true, ""),
        option("input-type", Text, true, ""),
        option("insecure-http-parser", Switch, true, ""),
        option("inspect", Switch, true, ""),
        option("inspect-brk", Switch, true, ""),
        option("inspect-port", Unsigned, true, ""),
        option("inspect-publish-uid", Text, true, ""),
        option("inspect-wait", Switch, true, ""),
        option("interpreted-frames-native-stack", V8, true, ""),
        option("jitless", V8, true, ""),
        option("localstorage-file", Text, true, ""),
        option("max-heap-size", V8, true, ""),
        option("max-http-header-size", Unsigned, true, ""),
        option("max-old-space-size", V8, true, ""),
        option("max-old-space-size-percentage", Text, true, ""),
        option("max-semi-space-size", V8, true, ""),
        option("napi-modules", NoOp, true, ""),
        option("network-family-autoselection", Switch, true, ""),
        option("network-family-autoselection-attempt-timeout", Unsigned, true, ""),
        option("node-memory-debug", NoOp, true, ""),
        option("node-snapshot", Switch, true, ""),
        option("openssl-config", Text, true, ""),
        option("openssl-legacy-provider", Switch, true, ""),
        option("openssl-shared-config", Switch, true, ""),
        option("pending-deprecation", Switch, true, ""),
        option("perf-basic-prof", V8, true, ""),
        option("perf-basic-prof-only-functions", V8, true, ""),
        option("perf-prof", V8, true, ""),
        option("perf-prof-unwinding-info", V8, true, ""),
        option("permission", Switch, true, "permission"),
        option("permission-audit", Switch, true, ""),
        option("preserve-symlinks", Switch, true, ""),
        option("preserve-symlinks-main", Switch, true, ""),
        option("redirect-warnings", Text, true, ""),
        option("report-compact", Switch, true, ""),
        option("report-dir", Text, true, ""),
        option("report-exclude-env", Switch, true, ""),
        option("report-exclude-network", Switch, true, ""),
        option("report-filename", Text, true, ""),
        option("report-on-fatalerror", Switch, true, ""),
        option("report-on-signal", Switch, true, ""),
        option("report-signal", Text, true, ""),
        option("report-uncaught-exception", Switch, true, ""),
        option("require", List, true, ""),
        option("require-module", Switch, true, ""),
        option("secure-heap", Integer, true, ""),
        option("secure-heap-min", Integer, true, ""),
        option("snapshot-blob", Text, true, ""),
        option("stack-trace-limit", Integer, true, ""),
        option("strip-types", Switch, true, ""),
        option("test", Switch, false, "test"),
        option("test-concurrency", Unsigned, false, "test"),
        option("test-coverage-branches", Unsigned, true, "test"),
        option("test-coverage-exclude", List, true, "test"),
        option("test-coverage-functions", Unsigned, true, "test"),
        option("test-coverage-include", List, true, "test"),
        option("test-coverage-include-all", Switch, true, "test"),
        option("test-coverage-lines", Unsigned, true, "test"),
        option("test-force-exit", Switch, false, "test"),
        option("test-global-setup", Text, true, "test"),
        option("test-isolation", Text, true, "test"),
        option("test-name-pattern", List, true, "test"),
        option("test-only", Switch, true, "test"),
        option("test-random-seed", Unsigned, true, "test"),
        option("test-randomize", Switch, true, "test"),
        option("test-reporter", List, true, "test"),
        option("test-reporter-destination", List, true, "test"),
        option("test-rerun-failures", Text, true, "test"),
        option("test-shard", Text, true, "test"),
        option("test-skip-pattern", List, true, "test"),
        option("test-timeout", Unsigned, false, "test"),
        option("test-update-snapshots", Switch, false, "test"),
        option("throw-deprecation", Switch, true, ""),
        option("title", Text, true, ""),
        option("tls-cipher-list", Text, true, ""),
        option("tls-keylog", Text, true, ""),
        option("tls-max-v1.2", Switch, true, ""),
        option("tls-max-v1.3", Switch, true, ""),
        option("tls-min-v1.0", Switch, true, ""),
        option("tls-min-v1.1", Switch, true, ""),
        option("tls-min-v1.2", Switch, true, ""),
        option("tls-min-v1.3", Switch, true, ""),
        option("trace-deprecation", Switch, true, ""),
        option("trace-env", Switch, true, ""),
        option("trace-env-js-stack", Switch, true, ""),
        option("trace-env-native-stack", Switch, true, ""),
        option("trace-event-categories", Text, true, ""),
        option("trace-event-file-pattern", Text, true, ""),
        option("trace-exit", Switch, true, ""),
        option("trace-promises", Switch, true, ""),
        option("trace-require-module", Text, true, ""),
        option("trace-sigint", Switch, true, ""),
        option("trace-sync-io", Switch, true, ""),
        option("trace-tls", Switch, true, ""),
        option("trace-uncaught", Switch, true, ""),
        option("trace-warnings", Switch, true, ""),
        option("track-heap-objects", Switch, true, ""),
        option("unhandled-rejections", Text, true, ""),
        option("use-bundled-ca", Switch, true, ""),
        option("use-env-proxy", Switch, true, ""),
        option("use-largepages", Text, true, ""),
        option("use-openssl-ca", Switch, true, ""),
        option("use-system-ca", Switch, true, ""),
        option("v8-pool-size", Integer, true, ""),
        option("verify-base-objects", Switch, true, ""),
        option("warnings", Switch, true, ""),
        option("watch", Switch, true, "watch"),
        option("watch-kill-signal", Text, true, "watch"),
        option("watch-path", List, true, "watch"),
        option("watch-preserve-output", Switch, true, "watch"),
        option("worker-snapshot", Switch, true, ""),
        option("zero-fill-buffers", Switch, true, ""),
    ]
};

/// Other names of theirs.
const OTHER_NAMES: &[(&str, Kind)] = &[
    ("debug-port", Kind::Unsigned), ("enable-network-family-autoselection", Kind::Switch),
    ("es-module-specifier-resolution", Kind::NoOp), ("experimental-strip-types", Kind::Switch),
    ("experimental-test-isolation", Kind::Text), ("report-directory", Kind::Text), ("trace-events-enabled", Kind::Switch),
    ("webstorage", Kind::Switch),
];

/// Those of them that limit what a program can do: ignoring one is not left unsaid.
const UNPROTECTED: &[&str] = &["frozen-intrinsics"];

/// How many of the tokens after `option`, which the command line does not have, belong to it:
/// `None` if Node does not take it from `NODE_OPTIONS` either.
fn ignored(option: &str, next: Option<&String>) -> Option<Result<usize, String>> {
    let (name, joined) = match option.strip_prefix("--")?.split_once('=') {
        Some((name, _)) => (name, true),
        None => (&option[2..], false),
    };
    let kind = |name: &str| {
        let found = OPTIONS.iter().find(|option| option.name == name && option.in_env).map(|option| option.kind);
        found.or_else(|| OTHER_NAMES.iter().find(|(other, _)| *other == name).map(|(_, kind)| *kind))
    };
    let takes = |kind| matches!(kind, Kind::Text | Kind::List | Kind::Integer | Kind::Unsigned);
    if kind(name).is_some_and(takes) {
        return Some(match next {
            _ if joined => Ok(0),
            Some(value) if !value.starts_with('-') => Ok(1),
            _ => Err(format!("{option} requires an argument")),
        });
    }
    if UNPROTECTED.contains(&name) {
        eprintln!("warning: --{name} in NODE_OPTIONS has no effect: the program runs without that protection");
    }
    if kind(name).is_some() {
        return Some(Ok(0));
    }
    match kind(name.strip_prefix("no-")?)? {
        kind if takes(kind) => Some(Err(format!("{option} is an invalid negation because it is not a boolean option"))),
        _ => Some(Ok(0)),
    }
}

/// Node reads `_` as `-` in the name of a long option.
fn dashed(token: &str) -> String {
    if !token.starts_with("--") {
        return token.to_owned();
    }
    let (name, value) = token.split_at(token.find('=').unwrap_or(token.len()));
    format!("{}{value}", name.replace('_', "-"))
}

/// Whether `token` (`--long`, `--long=value`, `-s`) names `arg`.
fn names(arg: &clap::Arg, token: &str) -> bool {
    if let Some(long) = token.strip_prefix("--") {
        let long = long.split('=').next().unwrap_or(long);
        let is = |name: &str| name == long;
        arg.get_long().is_some_and(&is) || arg.get_all_aliases().is_some_and(|aliases| aliases.into_iter().any(&is))
    } else {
        token.chars().nth(1).is_some_and(|short| {
            arg.get_short() == Some(short) || arg.get_all_short_aliases().is_some_and(|aliases| aliases.contains(&short))
        })
    }
}

fn first_line(error: &clap::Error) -> String {
    let text = error.render().to_string();
    text.lines().next().unwrap_or_default().trim_start_matches("error: ").to_owned()
}

/// The command-line spelling of what `NODE_OPTIONS` holds, to go before the real arguments.
/// `parser` is the direct command line's own, so the one set of definitions says what is an
/// option, what it takes and how it combines. Errors are Node's message, without the
/// program name.
pub fn env_arguments(value: &str, parser: fn() -> clap::Command) -> Result<Vec<String>, String> {
    arguments(&split_node_options(value).map_err(str::to_owned)?, true, parser)
}

/// The same of `tokens`, which are apart. `in_env`: only what `NODE_OPTIONS` may have.
pub fn arguments(tokens: &[String], in_env: bool, parser: fn() -> clap::Command) -> Result<Vec<String>, String> {
    let mut accepted = Vec::new();
    if tokens.is_empty() {
        return Ok(accepted);
    }
    let mut parser = parser();
    let mut at = 0;
    while at < tokens.len() {
        let token = &tokens[at];
        at += 1;
        // Node stops reading at a script or the lone `-`, and says nothing of what follows.
        if token != "--" && (token == "-" || !token.starts_with('-')) {
            break;
        }
        let not_allowed = || {
            if !in_env {
                return format!("bad option: {token}");
            }
            // Node names a long option up to and with its `=`.
            let end = token.find('=').filter(|_| token.starts_with("--")).map_or(token.len(), |equals| equals + 1);
            format!("{} is not allowed in NODE_OPTIONS", &token[..end])
        };
        // Node takes no value attached to a short option.
        if token == "--" || (!token.starts_with("--") && token.chars().count() != 2) {
            return Err(not_allowed());
        }
        let spelling = dashed(token);
        let found = parser
            .get_arguments()
            .find(|arg| names(arg, &spelling))
            .map(|arg| {
                let allowed = !in_env || !NOT_IN_ENV.contains(&arg.get_id().as_str());
                (allowed, arg.is_require_equals_set(), arg.get_id() == "unhandled_rejections")
            });
        let Some((allowed, require_equals, rejections)) = found else {
            at += ignored(&spelling, tokens.get(at)).ok_or_else(not_allowed)??;
            continue;
        };
        if !allowed {
            return Err(not_allowed());
        }
        let token = &spelling;
        let missing = || format!("{token} requires an argument");
        let invalid = |error: &clap::Error| {
            if rejections { "invalid value for --unhandled-rejections".to_owned() } else { first_line(error) }
        };
        // `--name=` with nothing after it is a missing value, unless the parser requires `=`.
        if token.ends_with('=') && !require_equals {
            return Err(missing());
        }
        let Err(alone) = parser.try_get_matches_from_mut([token]) else {
            accepted.push(token.clone());
            continue;
        };
        if token.contains('=') {
            return Err(invalid(&alone));
        }
        // An option that takes a value, given separately: Node takes the next one for it,
        // unless that is an option itself.
        let Some(value) = tokens.get(at).filter(|value| !value.starts_with('-')) else {
            return Err(missing());
        };
        at += 1;
        // The command line may want the two joined.
        let spelled = if require_equals { vec![format!("{token}={value}")] } else { vec![token.clone(), value.clone()] };
        match parser.try_get_matches_from_mut(&spelled) {
            Ok(_) => accepted.extend(spelled),
            Err(error) => return Err(invalid(&error)),
        }
    }
    Ok(accepted)
}

/// Where the options are in `args`, a command line for `parser`: what comes before the script, without
/// the values that are apart.
pub fn options(args: &[String], parser: &mut clap::Command) -> Vec<usize> {
    let mut places = Vec::new();
    let mut at = 0;
    while let Some(arg) = args.get(at).filter(|arg| arg.starts_with('-') && !matches!(arg.as_str(), "-" | "--")) {
        places.push(at);
        at += 1;
        let Some(value) = args.get(at) else { break };
        let apart = if matches!(arg.as_str(), "-p" | "--print") {
            !value.starts_with('-')
        } else {
            parser.try_get_matches_from_mut([arg]).is_err() && parser.try_get_matches_from_mut([arg, value]).is_ok()
        };
        at += usize::from(apart);
    }
    places
}

/// `args` with Node's `-p` spelled as the parser has it: `-pe` if the next argument is the code, which
/// is so unless that is an option.
pub fn with_print(args: &[String], parser: fn() -> clap::Command) -> Vec<String> {
    let mut args = args.to_vec();
    if args.iter().any(|arg| matches!(arg.as_str(), "-p" | "--print")) {
        for at in options(&args, &mut parser()) {
            if matches!(args[at].as_str(), "-p" | "--print") {
                let code = args.get(at + 1).is_some_and(|next| !next.starts_with('-'));
                args[at] = if code { "-pe" } else { "-p" }.to_owned();
            }
        }
    }
    args
}

/// Common parser for preserving the spelling of forwarded options.
#[cfg(feature = "node")]
pub fn loader_options() -> clap::Command {
    Loader::augment_args(
        clap::Command::new("flags")
            .disable_help_flag(true)
            .no_binary_name(true)
            .args_override_self(true),
    )
}

/// The suite must never count syntax checks or supervisor invocations as tests.
#[cfg(test)]
#[cfg(feature = "node")]
pub fn runtime_options() -> clap::Command {
    NodeFlags::augment_args(loader_options())
}
