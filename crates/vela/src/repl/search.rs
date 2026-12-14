//! Reverse history search keeps the draft untouched until a match is accepted.
use super::syntax::paint;
use std::io::Write;

pub(super) enum Search {
    Cancel,
    Edit(usize),
    Run(usize),
    Exit,
}

fn find(history: &[String], query: &str, end: usize) -> Option<usize> {
    history[..end].iter().rposition(|line| line.contains(query))
}

pub(super) fn search(
    history: &[String],
    mut next: impl FnMut() -> Result<Option<String>, vela::Error>,
    out: &mut impl Write,
    width: usize,
    color: bool,
) -> Result<Search, vela::Error> {
    let mut query = String::new();
    let mut index = find(history, "", history.len());
    loop {
        let label = "(reverse-i-search) ";
        let room = width.saturating_sub(label.len() + 2);
        let start = query.chars().count().saturating_sub(room);
        let prompt: String = label
            .chars()
            .chain(query.chars().skip(start))
            .take(width - 2)
            .collect();
        let result = index.map_or("No match", |i| history[i].as_str());
        let offset = result
            .find(&query)
            .map_or(0, |at| result[..at].chars().count().saturating_sub(width / 3));
        let visible: String = result
            .chars()
            .skip(offset)
            .filter(|c| !c.is_control())
            .take(width - 3)
            .collect();
        write!(
            out,
            "\r\x1b[2K{}\n\x1b[2K  {visible}\x1b[A\r\x1b[{}G",
            paint(&prompt, "36", color),
            prompt.chars().count() + 1
        )?;
        out.flush()?;
        let Some(key) = next()? else { continue };
        match key.chars().next().unwrap() {
            '\x12' => {
                if let Some(i) = index
                    && let Some(older) = find(history, &query, i)
                {
                    index = Some(older);
                }
                continue;
            }
            '\x08' | '\x7f' => {
                query.pop();
            }
            '\x15' => query.clear(),
            '\x03' | '\x07' => return Ok(Search::Cancel),
            '\x04' => return Ok(Search::Exit),
            '\x1b' => {
                return Ok(match (key.chars().last(), index) {
                    (Some('C' | 'D'), Some(i)) => Search::Edit(i),
                    _ => Search::Cancel,
                });
            }
            '\t' => return Ok(index.map_or(Search::Cancel, Search::Edit)),
            '\n' | '\r' => return Ok(index.map_or(Search::Cancel, Search::Run)),
            c if !c.is_control() => query.push(c),
            _ => continue,
        }
        index = find(history, &query, history.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_first_repeat_edit_and_cancel() {
        let history = ["foo + 1", "other", "foo + 2", "é"].map(String::from);
        let run = |keys: &[u8]| {
            let mut chars = std::str::from_utf8(keys).unwrap().chars();
            search(
                &history,
                || Ok(chars.next().map(|c| c.to_string())),
                &mut Vec::new(),
                80,
                false,
            )
            .unwrap()
        };
        assert!(matches!(run(b"foo\r"), Search::Run(2)));
        assert!(matches!(run(b"foo\x12\t"), Search::Edit(0)));
        assert!(matches!(run("é\x7ffo\t".as_bytes()), Search::Edit(2)));
        assert!(matches!(run(b"missing\r"), Search::Cancel));
        assert!(matches!(run(b"foo\x07"), Search::Cancel));
        assert!(matches!(run(b"foo\x03"), Search::Cancel));
    }
}
