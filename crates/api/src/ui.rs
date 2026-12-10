//! Embedded UI assets, as pure functions over a static table (change `m1-firmware-integration`,
//! task 5.9, design D12): path lookup, the ETag validator match and the fixed header values. The
//! firmware owns the table (`build.rs` gzips `firmware/esp32/ui/` into it) and the server binding;
//! none of this knows where the bytes live, so a table kept in flash instead of the image only has
//! to hand out the same `Asset` values.

/// Spec `http-server` "UI shell": every UI response carries it.
pub const CONTENT_SECURITY_POLICY: &str = "frame-ancestors 'none'";
/// Spec `http-server`: every asset is revalidated, never reused blindly.
pub const CACHE_CONTROL: &str = "no-cache";

/// One embedded file: served as is, with `Content-Encoding: gzip`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asset {
    /// Absolute request path, e.g. `/index.html`.
    pub path: &'static str,
    pub content_type: &'static str,
    /// The gzip stream.
    pub gzip: &'static [u8],
    /// Strong validator, quoted, derived from the content: `"<hex>"`.
    pub etag: &'static str,
}

/// The asset a request path names. A query string is ignored and `/` is `/index.html`; anything
/// else must match a table path exactly (no normalisation, so `..` and `//` never match).
pub fn find<'t>(table: &'t [Asset], path: &[u8]) -> Option<&'t Asset> {
    let path = path.split(|&b| b == b'?').next().unwrap_or_default();
    let path = if path == b"/" {
        b"/index.html".as_slice()
    } else {
        path
    };
    table.iter().find(|a| a.path.as_bytes() == path)
}

/// Whether an `If-None-Match` value matches `etag` (RFC 9110 section 13.1.2: weak comparison, `*`
/// matches any current representation, a comma separated list).
pub fn if_none_match_matches(header: &[u8], etag: &str) -> bool {
    header.split(|&b| b == b',').any(|candidate| {
        let candidate = candidate.trim_ascii();
        let candidate = candidate.strip_prefix(b"W/").unwrap_or(candidate);
        candidate == b"*" || candidate == etag.as_bytes()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &[Asset] = &[
        Asset {
            path: "/index.html",
            content_type: "text/html; charset=utf-8",
            gzip: b"x",
            etag: "\"abc\"",
        },
        Asset {
            path: "/app.js",
            content_type: "text/javascript",
            gzip: b"y",
            etag: "\"def\"",
        },
    ];

    #[test]
    fn root_is_index_and_query_is_ignored() {
        assert_eq!(find(TABLE, b"/").map(|a| a.path), Some("/index.html"));
        assert_eq!(find(TABLE, b"/?a=1").map(|a| a.path), Some("/index.html"));
        assert_eq!(find(TABLE, b"/app.js?v=2").map(|a| a.path), Some("/app.js"));
    }

    #[test]
    fn only_exact_paths_match() {
        for path in [
            &b""[..],
            b"/app.js/",
            b"//app.js",
            b"/../app.js",
            b"/APP.JS",
            b"/api/v1/state",
            b"app.js",
        ] {
            assert!(find(TABLE, path).is_none(), "{path:?}");
        }
        assert!(find(&[], b"/").is_none());
    }

    #[test]
    fn validator_matches_like_rfc_9110() {
        let etag = "\"abc\"";
        assert!(if_none_match_matches(b"\"abc\"", etag));
        assert!(if_none_match_matches(b"W/\"abc\"", etag));
        assert!(if_none_match_matches(b"\"zzz\", \"abc\"", etag));
        assert!(if_none_match_matches(b" \"abc\" ,\"zzz\"", etag));
        assert!(if_none_match_matches(b"*", etag));
        assert!(!if_none_match_matches(b"\"abd\"", etag));
        assert!(!if_none_match_matches(b"abc", etag));
        assert!(!if_none_match_matches(b"", etag));
        assert!(!if_none_match_matches(b"\"abc\"x", etag));
    }
}
