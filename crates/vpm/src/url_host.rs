//! The host of a URL, and which hosts may be asked for a download or a package's index
//! (`packages/registry-core/src/manifest/url_host.velt` has the same rules).

/// Whether `url` is `https://`, or plain `http://` to this machine (`localhost` or a loopback
/// address): where downloads and registry data come from.
pub fn is_tls_or_loopback(url: &str) -> bool {
    host(url).is_some_and(|(tls, authority)| tls || is_loopback(authority))
}

/// `Err` unless `url` is `https://`, or `http://` to this machine; the message names what it is.
pub fn check_download_url(url: &str) -> Result<(), String> {
    if is_tls_or_loopback(url) {
        return Ok(());
    }
    let what = match url.split_once("://") {
        Some(("http", _)) => "plain http:// to another machine".to_string(),
        Some((scheme, _)) => format!("a {scheme}:// URL"),
        None => "not a URL".to_string(),
    };
    Err(format!(
        "refusing to download {url}: {what} (only https://, or http:// to this machine)"
    ))
}

/// Whether an `http://` or `https://` URL (scheme in any case) uses TLS, and everything between
/// its scheme and the first `/`, which is what a client connects to. `None` when that is empty or
/// contains `@`, `?`, `#` or `\`: other parsers would read another host there (`localhost` in
/// `http://localhost?.attacker.example/`).
fn host(url: &str) -> Option<(bool, &str)> {
    let after = |scheme: &str| {
        let (start, rest) = (url.get(..scheme.len())?, url.get(scheme.len()..)?);
        start.eq_ignore_ascii_case(scheme).then_some(rest)
    };
    let (tls, rest) = match after("https://") {
        Some(rest) => (true, rest),
        None => (false, after("http://")?),
    };
    let authority = rest.split('/').next()?;
    let odd = authority.is_empty() || authority.contains(['@', '?', '#', '\\']);
    (!odd).then_some((tls, authority))
}

fn is_loopback(authority: &str) -> bool {
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(v6),
        None => authority.split(':').next().unwrap_or(authority),
    };
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_tls_or_this_machine() {
        for ok in [
            "https://h.example/x",
            "HTTPS://h.example",
            "http://localhost:80/x",
            "http://127.0.0.1",
            "http://[::1]:8080/x",
        ] {
            assert!(is_tls_or_loopback(ok), "{ok}");
        }
        for bad in [
            "http://h.example/x",
            "http://localhost.evil.example/",
            "http://localhost?.evil.example/",
            "http://localhost@evil.example/",
            "http://localhost#@evil.example/",
            "http://localhost\\evil.example/",
            "https://",
            "https://user@h.example/",
            "ftp://localhost/",
            "localhost",
        ] {
            assert!(!is_tls_or_loopback(bad), "{bad}");
        }
        let why = |url: &str| check_download_url(url).unwrap_err();
        assert!(why("http://h.example/x").contains("plain http:// to another machine"));
        assert!(why("ftp://h.example/x").contains("a ftp:// URL"));
        assert!(why("x").contains("not a URL"));
    }
}
