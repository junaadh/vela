//! Identifier matching. Files and package specifiers keep exact path prefixes.
use super::syntax::ident;

const TYPES: &str = "any unknown never void undefined null boolean string number bigint symbol object this
    Array ReadonlyArray Promise PromiseLike Map ReadonlyMap WeakMap Set ReadonlySet WeakSet Date RegExp Error
    ArrayBuffer Uint8Array Function Object String Number Boolean Symbol
    Awaited Partial Required Readonly Record Pick Omit Exclude Extract NonNullable Parameters
    ConstructorParameters ReturnType InstanceType ThisParameterType OmitThisParameter ThisType
    Uppercase Lowercase Capitalize Uncapitalize NoInfer";

pub fn types(session: &vela::session::Session) -> Vec<String> {
    TYPES
        .split_whitespace()
        .chain(session.type_names())
        .map(String::from)
        .collect()
}

fn score(name: &str, query: &str) -> Option<(u8, usize)> {
    if name.starts_with(query) {
        return Some((0, 0));
    }
    if name
        .get(..query.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(query))
    {
        return Some((1, name.len()));
    }
    if query.chars().count() < 2 {
        return None;
    }
    let mut letters = query.chars().peekable();
    let mut boundary = true;
    let mut hits = 0;
    let mut gaps = 0;
    for c in name.chars() {
        if letters.peek().is_some_and(|q| q.eq_ignore_ascii_case(&c)) {
            if boundary || c.is_uppercase() {
                hits += 1;
            }
            letters.next();
            if letters.peek().is_none() {
                let count = query.chars().count();
                return if hits == count {
                    Some((2, name.len()))
                } else if count >= 3 {
                    Some((3, gaps + name.len() - hits))
                } else {
                    None
                };
            }
        } else {
            gaps += 1;
        }
        boundary = matches!(c, '_' | '$');
    }
    None
}

pub fn rank(names: &mut Vec<String>, prefix: &str) {
    names.retain(|s| {
        !s.is_empty()
            && !s.starts_with(|c: char| c.is_ascii_digit())
            && s.chars().all(ident)
            && score(s, prefix).is_some()
    });
    names.sort();
    names.dedup();
    if !prefix.is_empty() {
        names.sort_by_cached_key(|s| score(s, prefix));
    }
}
