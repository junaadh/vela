//! OpenSSL's cipher strings (ciphers(1)), for the suites `rustls` has.

use rustls::CipherSuite as Suite;
use rustls::SupportedCipherSuite;

/// What an alias can say of a suite, all of them ECDHE and AEAD.
struct Traits {
    suite: Suite,
    name: &'static str,
    ecdsa: bool,
    bits: u16,
    gcm: bool,
}

const fn traits(suite: Suite, name: &'static str, ecdsa: bool, bits: u16, gcm: bool) -> Traits {
    Traits { suite, name, ecdsa, bits, gcm }
}

/// The suites of TLS 1.2, in OpenSSL's order.
const TLS12: [Traits; 6] = [
    traits(Suite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384, "ECDHE-ECDSA-AES256-GCM-SHA384", true, 256, true),
    traits(Suite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384, "ECDHE-RSA-AES256-GCM-SHA384", false, 256, true),
    traits(Suite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256, "ECDHE-ECDSA-CHACHA20-POLY1305", true, 256, false),
    traits(Suite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256, "ECDHE-RSA-CHACHA20-POLY1305", false, 256, false),
    traits(Suite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256, "ECDHE-ECDSA-AES128-GCM-SHA256", true, 128, true),
    traits(Suite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256, "ECDHE-RSA-AES128-GCM-SHA256", false, 128, true),
];

const TLS13: [(Suite, &str); 3] = [
    (Suite::TLS13_AES_256_GCM_SHA384, "TLS_AES_256_GCM_SHA384"),
    (Suite::TLS13_CHACHA20_POLY1305_SHA256, "TLS_CHACHA20_POLY1305_SHA256"),
    (Suite::TLS13_AES_128_GCM_SHA256, "TLS_AES_128_GCM_SHA256"),
];

/// OpenSSL's name of a suite.
pub(crate) fn openssl_name(suite: Suite) -> Option<&'static str> {
    TLS13
        .iter()
        .find(|(known, _)| *known == suite)
        .map(|(_, name)| *name)
        .or_else(|| TLS12.iter().find(|known| known.suite == suite).map(|known| known.name))
}

/// Whether one word of a cipher string says something true of the suite.
fn describes(word: &str, suite: &Traits) -> bool {
    match word {
        "ALL" | "DEFAULT" | "HIGH" | "ECDHE" | "EECDH" | "kECDHE" | "kEECDH" | "TLSv1.2" => true,
        "ECDSA" | "aECDSA" => suite.ecdsa,
        "aRSA" => !suite.ecdsa,
        "AES" | "AESGCM" | "FIPS" => suite.gcm,
        "AES128" => suite.gcm && suite.bits == 128,
        "AES256" => suite.gcm && suite.bits == 256,
        "CHACHA20" => !suite.gcm,
        "SUITEB128" => suite.ecdsa && suite.gcm,
        "SUITEB128ONLY" => suite.ecdsa && suite.gcm && suite.bits == 128,
        "SUITEB192" => suite.ecdsa && suite.gcm && suite.bits == 256,
        name => name == suite.name,
    }
}

/// The suites of TLS 1.2 that `list` leaves, in its order.
fn tls12(list: &str) -> Vec<&'static Traits> {
    let mut chosen: Vec<&'static Traits> = Vec::new();
    let mut killed: Vec<Suite> = Vec::new();
    for rule in list.split([':', ',', ';', ' ']) {
        // `@SECLEVEL=n` may follow a word: the level of what is left is above any of them.
        let (rule, command) = rule.split_once('@').unwrap_or((rule, ""));
        let (action, words) = match rule.as_bytes().first() {
            Some(b'!' | b'-' | b'+') => rule.split_at(1),
            _ => ("", rule),
        };
        if !words.is_empty() {
            let named: Vec<&'static Traits> =
                TLS12.iter().filter(|suite| words.split('+').all(|word| describes(word, suite))).collect();
            let is_named = |suite: &&Traits| named.iter().any(|one| one.suite == suite.suite);
            match action {
                "" => {
                    let new = named.iter().filter(|suite| {
                        !killed.contains(&suite.suite) && !chosen.iter().any(|one| one.suite == suite.suite)
                    });
                    let new: Vec<_> = new.copied().collect();
                    chosen.extend(new);
                }
                // To the end, those that are there.
                "+" => {
                    let (last, first) = chosen.iter().copied().partition::<Vec<_>, _>(|suite| is_named(suite));
                    chosen = first;
                    chosen.extend(last);
                }
                _ => {
                    chosen.retain(|suite| !is_named(suite));
                    if action == "!" {
                        killed.extend(named.iter().map(|suite| suite.suite));
                    }
                }
            }
        }
        if command == "STRENGTH" {
            chosen.sort_by_key(|suite| std::cmp::Reverse(suite.bits));
        }
    }
    chosen
}

/// The security level that `@SECLEVEL=n` sets, or Node's.
pub(crate) fn security_level(list: &str) -> u8 {
    let named = list.rsplit("@SECLEVEL=").next().filter(|rest| rest.len() < list.len());
    let level = named.and_then(|rest| rest.bytes().next()).filter(|digit| (b'0'..=b'5').contains(digit));
    level.map_or(crate::tls_verify::DEFAULT_LEVEL, |digit| digit - b'0')
}

/// The suites of `available` to use, best first: `tls13` lists names of TLS 1.3, and
/// `tls12_list` is a cipher string.
pub(crate) fn choose(tls13: &str, tls12_list: &str, available: &[SupportedCipherSuite]) -> Vec<SupportedCipherSuite> {
    let named = tls13.split(':').filter_map(|name| TLS13.iter().find(|(_, known)| *known == name)).map(|(suite, _)| *suite);
    let mut chosen: Vec<SupportedCipherSuite> = Vec::new();
    for suite in named.chain(tls12(tls12_list).into_iter().map(|suite| suite.suite)) {
        if let Some(found) = available.iter().find(|one| one.suite() == suite)
            && !chosen.iter().any(|one| one.suite() == suite)
        {
            chosen.push(*found);
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::tls12;

    fn names(list: &str) -> Vec<&'static str> {
        tls12(list).into_iter().map(|suite| suite.name).collect()
    }

    #[test]
    fn the_last_security_level_counts() {
        assert_eq!(super::security_level("ECDHE:!RC4"), 2);
        assert_eq!(super::security_level("ALL@SECLEVEL=0"), 0);
        assert_eq!(super::security_level("ALL@SECLEVEL=0:@SECLEVEL=3"), 3);
        assert_eq!(super::security_level("ALL@SECLEVEL=x"), 2);
    }

    #[test]
    fn cipher_strings_read_as_openssl_reads_them() {
        assert_eq!(names("ALL@SECLEVEL=0").len(), 6);
        assert_eq!(names("DEFAULT:!CHACHA20:!ECDSA"), ["ECDHE-RSA-AES256-GCM-SHA384", "ECDHE-RSA-AES128-GCM-SHA256"]);
        assert_eq!(names("ECDHE+AES128"), ["ECDHE-ECDSA-AES128-GCM-SHA256", "ECDHE-RSA-AES128-GCM-SHA256"]);
        assert_eq!(names("aRSA+AESGCM:+AES256"), ["ECDHE-RSA-AES128-GCM-SHA256", "ECDHE-RSA-AES256-GCM-SHA384"]);
        // What was struck out with `!` does not come back, with `-` it does.
        assert!(names("!ALL:ECDHE-RSA-AES128-GCM-SHA256").is_empty());
        assert_eq!(names("ALL:-ALL:ECDHE-RSA-AES128-GCM-SHA256"), ["ECDHE-RSA-AES128-GCM-SHA256"]);
        assert!(names("AES256-SHA:no-such-cipher").is_empty());
    }
}
