//! The ZIP archive that `"vfsArchive"` names: its files, for the application to have.

use vela_sys::compress::zlib;

const END: &[u8] = b"PK\x05\x06";
const LISTED: &[u8] = b"PK\x01\x02";
const STORED: u16 = 0;
const DEFLATED: u16 = 8;
/// In a size or a place: it is in a ZIP64 record.
const ELSEWHERE: u32 = u32::MAX;

fn short(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn long(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// The files of `archive`, by name.
pub fn files(archive: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let damaged = || String::from("it is damaged");
    let end = archive.windows(END.len()).rposition(|bytes| bytes == END).ok_or_else(damaged)?;
    let count = short(archive, end + 10).ok_or_else(damaged)?;
    let mut at = long(archive, end + 16).ok_or_else(damaged)?;
    if at == ELSEWHERE || count == u16::MAX {
        return Err("it is a ZIP64 archive".into());
    }
    let mut files = Vec::with_capacity(count.into());
    for _ in 0..count {
        let entry = archive.get(at as usize..).filter(|entry| entry.starts_with(LISTED)).ok_or_else(damaged)?;
        let read = |at| short(entry, at).ok_or_else(damaged);
        let (flags, method) = (read(8)?, read(10)?);
        let sizes = (long(entry, 16), long(entry, 20), long(entry, 24), long(entry, 42));
        let (Some(sum), Some(packed), Some(length), Some(place)) = sizes else { return Err(damaged()) };
        let (name, extra, comment) = (read(28)?, read(30)?, read(32)?);
        let name = String::from_utf8_lossy(entry.get(46..46 + usize::from(name)).ok_or_else(damaged)?).into_owned();
        at += 46 + entry_length(&[name.len() as u16, extra, comment]);
        if name.ends_with('/') {
            continue;
        }
        if flags & 1 != 0 {
            return Err(format!("{name} is encrypted"));
        }
        // Before the content its own header repeats the name, with other extra fields.
        let place = place as usize;
        let (Some(name_length), Some(extra)) = (short(archive, place + 26), short(archive, place + 28)) else { return Err(damaged()) };
        let start = place + 30 + entry_length(&[name_length, extra]) as usize;
        let packed = archive.get(start..start + packed as usize).ok_or_else(damaged)?;
        let content = match method {
            STORED => packed.to_vec(),
            DEFLATED => inflated(packed, length as usize).ok_or_else(|| format!("{name} is damaged"))?,
            _ => return Err(format!("{name} is compressed by method {method}, which is not known")),
        };
        if content.len() != length as usize || zlib::crc32(0, &content) != sum {
            return Err(format!("{name} is damaged"));
        }
        files.push((name, content));
    }
    Ok(files)
}

fn entry_length(parts: &[u16]) -> u32 {
    parts.iter().map(|&part| u32::from(part)).sum()
}

/// What raw deflate data of `length` bytes was. No more is written than that, whatever it says.
fn inflated(packed: &[u8], length: usize) -> Option<Vec<u8>> {
    let mut content = Vec::new();
    content.try_reserve_exact(length).ok()?;
    content.resize(length, 0);
    let step = zlib::Stream::inflate(-15).ok()?.run(packed, &mut content, zlib::FINISH);
    // One of no bytes has no room to end in.
    (step.written == length && (step.status == zlib::STREAM_END || length == 0)).then_some(content)
}
