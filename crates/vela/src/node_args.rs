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
                #[doc = $help]
                #[arg(long, alias = stringify!($on), overrides_with = stringify!($off), hide = $hide)]
                pub $on: bool,
                #[doc = $help]
                #[arg(long, alias = stringify!($off), overrides_with = stringify!($on), hide = !$hide)]
                pub $off: bool,
            )*
            /// Set the initial Error.stackTraceLimit.
            #[arg(long, alias = "stack_trace_limit", require_equals = true, value_name = "N", value_parser = stack_limit)]
            pub stack_trace_limit: Option<i32>,
        }

        impl NodeFlags {
            pub fn values(&self) -> Vec<String> {
                let mut values = Vec::new();
                $(
                    if self.$on || self.$off {
                        values.extend([concat!("--", $key).into(), self.$on.to_string()]);
                    }
                )*
                if let Some(limit) = self.stack_trace_limit {
                    values.extend(["--stack-trace-limit".into(), limit.to_string()]);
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
}

#[cfg(feature = "node")]
fn stack_limit(value: &str) -> Result<i32, String> {
    value
        .parse()
        .map_err(|_| format!("--stack-trace-limit={value} requires an integer"))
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
