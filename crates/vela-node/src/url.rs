//! Node's `internalBinding('url')` (src/node_url.cc of Node 26.12.1): the WHATWG URL
//! parser under `URL`, as host functions in `vela:node/url`. Node parses with ada; this
//! parses with the `url` crate, which implements the same standard.
//!
//! Node's binding writes the offsets of the URL it parsed into a shared `Uint32Array`
//! (`urlComponents`); here the caller passes that array in and the function fills it in
//! the same way: ada's `url_aggregator` offsets, 4294967295 where a part is omitted.
//! Node's C++ throws `ERR_INVALID_URL`; these give `undefined` instead, and the
//! TypeScript that calls them throws it.

use url::{Position, Url};
use vela_host::Registry;
use vela_vm::{Cx, Throw, TypedArray};

/// ada's `url_components::omitted`: a part the URL does not have.
const OMITTED: u32 = u32::MAX;

/// ada's `scheme::type`, as Node's `URLContext.scheme_type` holds it.
fn scheme_type(scheme: &str) -> u32 {
    match scheme {
        "http" => 0,
        "https" => 2,
        "ws" => 3,
        "ftp" => 4,
        "wss" => 5,
        "file" => 6,
        _ => 1,
    }
}

/// ada's `url_components` of `url`, in Node's order: protocol_end, username_end,
/// host_start, host_end, port, pathname_start, search_start, hash_start, then the scheme
/// type.
///
/// ```text
/// https://user:pass@example.com:1234/foo/bar?baz#quux
///       |     |    |          | ^^^^|       |   |
///       |     |    |          | |   |       |   `----- hash_start
///       |     |    |          | |   |       `--------- search_start
///       |     |    |          | |   `----------------- pathname_start
///       |     |    |          | `--------------------- port
///       |     |    |          `----------------------- host_end
///       |     |    `---------------------------------- host_start ('@' when there are credentials)
///       |     `--------------------------------------- username_end
///       `--------------------------------------------- protocol_end (after ':')
/// ```
fn components(url: &Url) -> [u32; 9] {
    let at = |position: Position| url[..position].len() as u32;
    let protocol_end = at(Position::AfterScheme) + 1;
    let (username_end, host_start, host_end) = if url.has_authority() {
        let username_end = at(Position::AfterUsername);
        let before_host = at(Position::BeforeHost);
        // ada's host_start is the '@' that ends the credentials, when there are any.
        let credentials = !url.username().is_empty() || url.password().is_some();
        (username_end, if credentials { before_host - 1 } else { before_host }, at(Position::AfterHost))
    } else {
        (protocol_end, protocol_end, protocol_end)
    };
    let port = url.port().map_or(OMITTED, u32::from);
    let pathname_start = at(Position::BeforePath);
    let search_start = if url.query().is_some() { at(Position::AfterPath) } else { OMITTED };
    let hash_start = if url.fragment().is_some() { at(Position::AfterQuery) } else { OMITTED };
    [protocol_end, username_end, host_start, host_end, port, pathname_start, search_start, hash_start, scheme_type(url.scheme())]
}

/// Writes `url`'s components into `out` (Node's `UpdateComponents`) and gives its href.
fn publish(cx: &mut Cx, out: TypedArray<u32>, url: &Url) -> Result<String, Throw> {
    let parts = components(url);
    let target = cx.slice_mut(out)?;
    let count = target.len().min(parts.len());
    target[..count].copy_from_slice(&parts[..count]);
    Ok(url.as_str().to_string())
}

/// ada::parse(input, base): with a base, the base is parsed first and must be valid.
fn parse(input: &str, base: Option<&str>) -> Option<Url> {
    match base {
        Some(base) => Url::parse(base).ok()?.join(input).ok(),
        None => Url::parse(input).ok(),
    }
}

pub(crate) fn can_parse(input: &str) -> bool {
    parse(input, None).is_some()
}

/// Node's `kProtocol` .. `kHref` (`url_update_action`).
const K_PROTOCOL: u32 = 0;
const K_HOST: u32 = 1;
const K_HOSTNAME: u32 = 2;
const K_PORT: u32 = 3;
const K_USERNAME: u32 = 4;
const K_PASSWORD: u32 = 5;
const K_PATHNAME: u32 = 6;
const K_SEARCH: u32 = 7;
const K_HASH: u32 = 8;
const K_HREF: u32 = 9;

/// Node's `BindingData::Update`: `href` with one part set as the URL's setter for it
/// sets it; None when the setter refuses the value.
fn update(href: &str, action: u32, value: &str) -> Option<Url> {
    use url::quirks;
    let mut url = Url::parse(href).ok()?;
    let ok = match action {
        K_PROTOCOL => quirks::set_protocol(&mut url, value).is_ok(),
        K_HOST => quirks::set_host(&mut url, value).is_ok(),
        K_HOSTNAME => quirks::set_hostname(&mut url, value).is_ok(),
        K_PORT => quirks::set_port(&mut url, value).is_ok(),
        K_USERNAME => quirks::set_username(&mut url, value).is_ok(),
        K_PASSWORD => quirks::set_password(&mut url, value).is_ok(),
        K_PATHNAME => {
            quirks::set_pathname(&mut url, value);
            true
        }
        K_SEARCH => {
            quirks::set_search(&mut url, value);
            true
        }
        K_HASH => {
            quirks::set_hash(&mut url, value);
            true
        }
        K_HREF => quirks::set_href(&mut url, value).is_ok(),
        _ => false,
    };
    ok.then_some(url)
}

/// Node's `EncodePathChars`: `path` as the rest of a `file://` URL, with what the URL
/// parser would drop or read as a delimiter percent-encoded. On Windows a backslash is
/// a separator, made '/'; elsewhere it is a character of the name.
fn encode_path_chars(path: &str, windows: bool) -> String {
    let mut out = String::with_capacity(path.len() + 7);
    out.push_str("file://");
    for c in path.chars() {
        let escaped = match c {
            '\\' if windows => "/",
            '\\' => "%5C",
            '%' => "%25",
            '\n' => "%0A",
            '\r' => "%0D",
            '\t' => "%09",
            ' ' => "%20",
            '"' => "%22",
            '#' => "%23",
            '<' => "%3C",
            '>' => "%3E",
            '?' => "%3F",
            '[' => "%5B",
            ']' => "%5D",
            '^' => "%5E",
            '`' => "%60",
            '{' => "%7B",
            '|' => "%7C",
            '}' => "%7D",
            '~' => "%7E",
            _ => {
                out.push(c);
                continue;
            }
        };
        out.push_str(escaped);
    }
    out
}

/// ada::idna::to_ascii (Node's `internalBinding('encoding_binding').toASCII`): UTS 46
/// processing, nontransitional, with no ASCII deny list, hyphens allowed and DNS lengths
/// not checked; '' when it fails.
fn idna_to_ascii(domain: &str) -> String {
    idna::domain_to_ascii_cow(domain.as_bytes(), idna::AsciiDenyList::EMPTY).map(|ascii| ascii.into_owned()).unwrap_or_default()
}

/// The host of `ws://x` set to `domain`, as Node's `domainToASCII` finds it.
fn domain_host(domain: &str) -> Option<String> {
    if domain.is_empty() {
        return None;
    }
    let mut url = Url::parse("ws://x").ok()?;
    url::quirks::set_hostname(&mut url, domain).ok()?;
    Some(url.host_str().unwrap_or_default().to_string())
}

pub fn install(registry: &mut Registry) {
    registry
        .module("vela:node/url")
        .function(
            "parse",
            |cx: &mut Cx, out: TypedArray<u32>, input: String, base: Option<String>| -> Result<Option<String>, Throw> {
                match parse(&input, base.as_deref()) {
                    Some(url) => publish(cx, out, &url).map(Some),
                    None => Ok(None),
                }
            },
        )
        .and_then(|module| {
            module.function("canParse", |_: &mut Cx, input: String, base: Option<String>| -> bool {
                parse(&input, base.as_deref()).is_some()
            })
        })
        .and_then(|module| {
            module.function(
                "update",
                |cx: &mut Cx, out: TypedArray<u32>, href: String, action: f64, value: String| -> Result<Option<String>, Throw> {
                    match update(&href, action as u32, &value) {
                        Some(url) => publish(cx, out, &url).map(Some),
                        None => Ok(None),
                    }
                },
            )
        })
        .and_then(|module| {
            // Node's `BindingData::Format` (url.format of a WHATWG URL): `href` without
            // the fragment, the query or the credentials when they are not wanted, and with
            // the host in Unicode when `unicode`.
            module.function(
                "format",
                |_: &mut Cx, href: String, hash: bool, unicode: bool, search: bool, auth: bool| -> String {
                    let Ok(mut url) = Url::parse(&href) else { return href };
                    if !hash {
                        url.set_fragment(None);
                    }
                    if !search {
                        url.set_query(None);
                    }
                    if !auth {
                        let _ = url.set_username("");
                        let _ = url.set_password(None);
                    }
                    let text = url.as_str();
                    match url.host_str() {
                        // The host in Unicode, which the parser would make ASCII again.
                        Some(host) if unicode && !host.is_empty() => {
                            let (start, end) = (url[..Position::BeforeHost].len(), url[..Position::AfterHost].len());
                            format!("{}{}{}", &text[..start], idna::domain_to_unicode(host).0, &text[end..])
                        }
                        _ => text.to_string(),
                    }
                },
            )
        })
        .and_then(|module| {
            // Node's `BindingData::PathToFileURL`: `path` (absolute, resolved) as a file:
            // URL; on Windows with `hostname` (a UNC path's server) as its host.
            module.function(
                "pathToFileURL",
                |cx: &mut Cx, out: TypedArray<u32>, path: String, windows: bool, hostname: Option<String>| -> Result<Option<String>, Throw> {
                    let Ok(mut url) = Url::parse(&encode_path_chars(&path, windows)) else { return Ok(None) };
                    if windows && let Some(hostname) = hostname {
                            // The hostname setter reads up to the first `/`, `\`, `?` or `#`
                            // (WHATWG's host state), and a file: URL may have an empty host:
                            // `\\?\C:\x` has none.
                            let end = hostname.find(['/', '\\', '?', '#']).unwrap_or(hostname.len());
                            if url::quirks::set_hostname(&mut url, &hostname[..end]).is_err() {
                                return Ok(None);
                            }
                    }
                    publish(cx, out, &url).map(Some)
                },
            )
        })
        .and_then(|module| {
            module.function("domainToASCII", |_: &mut Cx, domain: String| -> String { domain_host(&domain).unwrap_or_default() })
        })
        .and_then(|module| {
            module.function("domainToUnicode", |_: &mut Cx, domain: String| -> String {
                domain_host(&domain).map(|host| idna::domain_to_unicode(&host).0).unwrap_or_default()
            })
        })
        .and_then(|module| {
            // Node's `BindingData::GetOrigin`: the origin of `input`, which must parse.
            module.function("getOrigin", |_: &mut Cx, input: String| -> Option<String> {
                Url::parse(&input).ok().map(|url| url.origin().ascii_serialization())
            })
        })
        .and_then(|module| module.function("toASCII", |_: &mut Cx, input: String| -> String { idna_to_ascii(&input) }))
        .expect("vela:node/url registers once");
}
