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
    /// Disable native addons.
    #[arg(long)]
    pub no_addons: bool,
}

// Declare both spellings together. Clap handles ordering, including an
// explicit reversal of a default, before we serialize the bootstrap options.
#[cfg(feature = "node")]
macro_rules! switches {
    ($($on:ident, $off:ident, $key:literal, $help:literal, $hide:literal;)*) => {
        #[derive(Args, Default)]
        pub struct NodeFlags {
            $(
                // On whatever `=value` follows it, as in Node.
                #[doc = $help]
                #[arg(long, alias = stringify!($on), overrides_with = stringify!($off), hide = $hide,
                    num_args = 0..=1, require_equals = true, default_missing_value = "", value_name = "VALUE")]
                pub $on: Option<String>,
                #[doc = $help]
                #[arg(long, alias = stringify!($off), overrides_with = stringify!($on), hide = !$hide,
                    num_args = 0..=1, require_equals = true, default_missing_value = "", value_name = "VALUE")]
                pub $off: Option<String>,
            )*
            /// Set the initial Error.stackTraceLimit.
            #[arg(long, alias = "stack_trace_limit", require_equals = true, value_name = "N", value_parser = stack_limit)]
            pub stack_trace_limit: Option<i32>,
            /// How unhandled promise rejections are reported.
            #[arg(long, alias = "unhandled_rejections", require_equals = true, value_name = "MODE", value_parser = unhandled_rejections_mode)]
            pub unhandled_rejections: Option<String>,
            /// Maximum HTTP header size in bytes.
            #[arg(long = "max-http-header-size", alias = "max_http_header_size", value_name = "N")]
            pub max_http_header_size: Option<u32>,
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
                if let Some(mode) = &self.unhandled_rejections {
                    values.extend(["--unhandled-rejections".into(), mode.clone()]);
                }
                if let Some(size) = self.max_http_header_size {
                    values.extend(["--max-http-header-size".into(), size.to_string()]);
                }
                values
            }
        }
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
    expose_internals, no_expose_internals, "expose-internals", "Allow imports of internal Node modules.", false;
    experimental_websocket, no_experimental_websocket, "experimental-websocket", "Provide the WebSocket global.", true;
    experimental_webstorage, no_experimental_webstorage, "experimental-webstorage", "Provide the Web Storage globals.", true;
    force_node_api_uncaught_exceptions_policy, no_force_node_api_uncaught_exceptions_policy, "force-node-api-uncaught-exceptions-policy", "Report what thread-safe functions of addons throw as uncaught.", false;
    insecure_http_parser, no_insecure_http_parser, "insecure-http-parser", "Use an HTTP parser that accepts invalid headers.", false;
    use_system_ca, no_use_system_ca, "use-system-ca", "Use the system CA store.", false;
    use_openssl_ca, no_use_openssl_ca, "use-openssl-ca", "Use OpenSSL's default CA store.", false;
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
