//! What the host prints of a throw nothing handled, as the prelude reads it from the
//! error once its handlers have run (`uncaughtReport` in timers.ts).

use crate::{StackFrame, Value};

/// An uncaught throw.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// Where it was thrown, in code with frames.
    pub thrown: Option<StackFrame>,
    /// All that Node prints below the line that threw, when its own report is asked for.
    pub node: Option<String>,
    /// The error thrown, then its causes and the errors it gathers.
    pub errors: Vec<Reported>,
}

/// One error of a [Report].
#[derive(Clone, Debug, PartialEq)]
pub struct Reported {
    /// How it is related to the one before: `caused by`, `errors[0]`; empty for the first.
    pub relation: String,
    /// Its class. Empty for a value that is no error, whose text is the message.
    pub name: String,
    pub message: String,
    pub stack: String,
    /// Its other own properties, and their values as `util.inspect` shows them.
    pub fields: Vec<(String, String)>,
}

impl Report {
    pub(crate) fn read(value: Value) -> Option<Self> {
        let Value::Array(items) = value else { return None };
        let mut items = items.into_iter();
        let node = items.next().and_then(text);
        let errors: Vec<Reported> = items.filter_map(Reported::read).collect();
        (!errors.is_empty()).then_some(Self { thrown: None, node, errors })
    }
}

impl Reported {
    fn read(value: Value) -> Option<Self> {
        let Value::Array(items) = value else { return None };
        let mut items = items.into_iter().map(|item| text(item).unwrap_or_default());
        let mut next = || items.next();
        let (relation, name, message, stack) = (next()?, next()?, next()?, next()?);
        let fields = std::iter::from_fn(|| Some((next()?, next()?))).collect();
        Some(Self { relation, name, message, stack, fields })
    }
}

fn text(value: Value) -> Option<String> {
    match value {
        Value::String(units) => Some(String::from_utf16_lossy(&units)),
        _ => None,
    }
}
