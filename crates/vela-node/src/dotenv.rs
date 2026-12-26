//! `.env` files (Node's src/node_dotenv.cc).

use std::collections::BTreeMap;

/// The variables of a file, by name: the order in which Node gives them.
pub type Variables = BTreeMap<String, String>;

fn trimmed(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n'])
}

/// What comes after the first end of line of `text`.
fn next_line(text: &str) -> &str {
    text.split_once('\n').map_or("", |(_, rest)| rest)
}

/// Adds what `content` sets to `variables`, whatever they were: Node's `Dotenv::ParseContent`.
pub fn parse(content: &str, variables: &mut Variables) {
    let lines = content.replace('\r', "");
    let mut rest = trimmed(&lines);
    while !rest.is_empty() {
        if rest.starts_with(['\n', '#']) {
            rest = next_line(rest);
            continue;
        }
        let Some(end) = rest.find(['=', '\n']) else { break };
        let (key, after) = (trimmed(&rest[..end]), &rest[end + 1..]);
        if rest.as_bytes()[end] == b'\n' {
            rest = trimmed(after);
            continue;
        }
        if after.is_empty() || after.starts_with('\n') {
            variables.insert(key.to_owned(), String::new());
            rest = after;
            continue;
        }
        rest = trimmed(after);
        if key.is_empty() {
            continue;
        }
        let key = key.strip_prefix("export ").map_or(key, trimmed).to_owned();
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\'' | '`'));
        let closed = quote.and_then(|quote| rest[1..].split_once(quote));
        if let Some((value, after)) = closed {
            let value = if quote == Some('"') { value.replace("\\n", "\n") } else { value.to_owned() };
            variables.insert(key, value);
            // Not trimmed, as there.
            rest = next_line(after);
            continue;
        }
        let line = rest.split('\n').next().unwrap_or_default();
        // One that is not closed is part of the value, and so is a `#` after it.
        let value = if quote.is_some() { line } else { trimmed(line.split('#').next().unwrap_or_default()) };
        variables.insert(key, value.to_owned());
        rest = trimmed(next_line(rest));
    }
}

/// The variables of the files that `--env-file` and `--env-file-if-exists` name among `args`, later
/// ones over earlier ones. As in Node, those after the script count too, unless a `--` comes before.
/// The error is Node's text.
pub fn from_args(args: &[String]) -> Result<Variables, String> {
    let mut variables = Variables::new();
    let mut args = args.iter().take_while(|arg| *arg != "--");
    while let Some(arg) = args.next() {
        let (name, path) = arg.split_once('=').map_or((arg.as_str(), None), |(name, path)| (name, Some(path)));
        let optional = match name {
            "--env-file" => false,
            "--env-file-if-exists" => true,
            _ => continue,
        };
        let Some(path) = path.or_else(|| args.next().map(String::as_str)) else { break };
        let read = std::fs::File::open(path).map(|mut file| {
            let mut content = Vec::new();
            std::io::Read::read_to_end(&mut file, &mut content).map(|_| content)
        });
        match read {
            Ok(Ok(content)) => parse(&String::from_utf8_lossy(&content), &mut variables),
            Ok(Err(_)) => return Err(format!("{path}: invalid format")),
            Err(_) if optional => eprintln!("{path} not found. Continuing without it."),
            Err(_) => return Err(format!("{path}: not found")),
        }
    }
    Ok(variables)
}
