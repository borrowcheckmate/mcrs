//! Who may use the update page that a board serves over plain HTTP on its
//! Wi-Fi address, and which headers the answers carry. The page itself runs on
//! the ESP32, but the decision is here, without allocation, so that
//! `cargo test` covers it on the computer.

use core::net::{Ipv4Addr, SocketAddrV4};

/// The one website that may send a firmware file to the page: the setup page.
pub const SETUP_PAGE_ORIGIN: &str = "https://borrowcheckmate.github.io";

/// The paths that change the board or tell about it: an upload, a restart,
/// and the status the setup page asks for first.
const PROTECTED_PATHS: [&str; 3] = ["/update", "/reboot", "/status"];

/// What the page answers to a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Serve the request as the page does. `setup_page` is whether the answer
    /// carries the headers for the setup page, which no other origin gets.
    Serve { setup_page: bool },
    /// Refuse with 403, before any of the body is read or the flash is touched.
    Refused(&'static str),
}

/// Decides from the head of a request: its request line and its header lines.
pub fn decide(head: &[u8]) -> Answer {
    let Some(target) = request_target(head) else {
        // The page answers 404 to what it can't read, as it does now.
        return Answer::Serve { setup_page: false };
    };
    let path = target.split(|byte| *byte == b'?').next().unwrap_or(target);
    let protected = PROTECTED_PATHS
        .iter()
        .any(|allowed| path == allowed.as_bytes());
    let (origin, origin_repeated) = header(head, b"origin");
    let (host, host_repeated) = header(head, b"host");
    let Some(origin) = origin else {
        // No `Origin`, as curl and old browsers send: the page answers as before.
        return Answer::Serve { setup_page: false };
    };
    if origin_repeated || host_repeated {
        // Two `Origin`s can't both be the board's own or the website's.
        return Answer::Refused("a header came twice");
    }
    let setup_page = origin == SETUP_PAGE_ORIGIN.as_bytes();
    if !setup_page && !is_own_origin(origin, host.unwrap_or(&[])) {
        if protected {
            return Answer::Refused("the origin may not change the board");
        }
        return Answer::Serve { setup_page: false };
    }
    Answer::Serve { setup_page }
}

/// The target of the request line, or `None` when there is none.
fn request_target(head: &[u8]) -> Option<&[u8]> {
    let line = head.split(|byte| *byte == b'\n').next()?.trim_ascii();
    let space = line.iter().position(|byte| *byte == b' ')?;
    let rest = line[space + 1..].trim_ascii_start();
    let end = rest
        .iter()
        .position(|byte| *byte == b' ')
        .unwrap_or(rest.len());
    Some(&rest[..end])
}

/// The value of the header `name`, whose name is case-insensitive, and whether
/// it came more than once. The request line is not a header.
fn header<'a>(head: &'a [u8], name: &[u8]) -> (Option<&'a [u8]>, bool) {
    let mut found = None;
    let mut times = 0;
    for line in head.split(|byte| *byte == b'\n').skip(1) {
        let line = line.trim_ascii();
        let Some(colon) = line.iter().position(|byte| *byte == b':') else {
            continue;
        };
        if line[..colon].eq_ignore_ascii_case(name) {
            times += 1;
            found = Some(line[colon + 1..].trim_ascii());
        }
    }
    (found, times > 1)
}

/// Whether `origin` is the board itself: `http://` and the value of the `Host`
/// header. The host must be an IPv4 address, with or without a port: a name
/// would let a website that rebinds its DNS to the board's address pass as
/// the board's own origin.
fn is_own_origin(origin: &[u8], host: &[u8]) -> bool {
    let Some(without_scheme) = origin.strip_prefix(b"http://") else {
        return false;
    };
    without_scheme == host && is_ipv4_host(host)
}

/// Whether `host` is an IPv4 address with an optional port.
fn is_ipv4_host(host: &[u8]) -> bool {
    core::str::from_utf8(host)
        .is_ok_and(|host| host.parse::<Ipv4Addr>().is_ok() || host.parse::<SocketAddrV4>().is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, string::String};

    fn head(request: &str, headers: &[(&str, &str)]) -> String {
        let mut head = String::from(request);
        head.push_str("\r\n");
        for (name, value) in headers {
            head.push_str(name);
            head.push_str(": ");
            head.push_str(value);
            head.push_str("\r\n");
        }
        head
    }

    fn decide_str(request: &str, headers: &[(&str, &str)]) -> Answer {
        decide(head(request, headers).as_bytes())
    }

    #[test]
    fn the_board_itself_may_update_restart_and_be_asked() {
        for target in ["/update", "/reboot", "/status"] {
            for method in ["POST", "GET"] {
                let answer = decide_str(
                    &format!("{method} {target} HTTP/1.1"),
                    &[("Host", "192.168.4.1"), ("Origin", "http://192.168.4.1")],
                );
                assert_eq!(
                    answer,
                    Answer::Serve { setup_page: false },
                    "{method} {target}"
                );
            }
        }
    }

    #[test]
    fn the_board_itself_with_a_port() {
        let answer = decide_str(
            "POST /update HTTP/1.1",
            &[
                ("Host", "192.168.4.1:8080"),
                ("Origin", "http://192.168.4.1:8080"),
            ],
        );
        assert_eq!(answer, Answer::Serve { setup_page: false });
    }

    #[test]
    fn the_setup_page_may_and_its_answers_get_the_cors_headers() {
        let answer = decide_str(
            "GET /status HTTP/1.1",
            &[("Host", "192.168.4.1"), ("Origin", SETUP_PAGE_ORIGIN)],
        );
        assert_eq!(answer, Answer::Serve { setup_page: true });
        // The page itself too: every real answer to it, errors included.
        let answer = decide_str("GET / HTTP/1.1", &[("Origin", SETUP_PAGE_ORIGIN)]);
        assert_eq!(answer, Answer::Serve { setup_page: true });
        let answer = decide_str("POST /nope HTTP/1.1", &[("Origin", SETUP_PAGE_ORIGIN)]);
        assert_eq!(answer, Answer::Serve { setup_page: true });
    }

    #[test]
    fn another_website_is_refused_on_the_paths_that_change_the_board() {
        for target in ["/update", "/reboot", "/status"] {
            for method in ["POST", "GET", "OPTIONS"] {
                let answer = decide_str(
                    &format!("{method} {target} HTTP/1.1"),
                    &[("Host", "192.168.4.1"), ("Origin", "https://evil.example")],
                );
                assert_eq!(
                    answer,
                    Answer::Refused("the origin may not change the board"),
                    "{method} {target}"
                );
            }
        }
        // Other paths are served as before, without the CORS headers.
        let answer = decide_str("GET / HTTP/1.1", &[("Origin", "https://evil.example")]);
        assert_eq!(answer, Answer::Serve { setup_page: false });
    }

    #[test]
    fn null_lookalikes_and_http_instead_of_https_are_refused() {
        for origin in [
            "null",
            "https://borrowcheckmate.github.io.example.org",
            "https://borrowcheckmate.github.io.evil.example",
            "http://borrowcheckmate.github.io",
            "https://borrowcheckmate.github.io/",
            "https://user@borrowcheckmate.github.io",
            "",
        ] {
            let answer = decide_str(
                "POST /update HTTP/1.1",
                &[("Host", "192.168.4.1"), ("Origin", origin)],
            );
            assert!(
                matches!(answer, Answer::Refused(_)),
                "{origin} was {answer:?}"
            );
        }
    }

    #[test]
    fn a_host_that_is_a_name_is_not_the_board_itself() {
        // A website that rebinds its DNS to the board's address sends a name.
        let answer = decide_str(
            "POST /update HTTP/1.1",
            &[
                ("Host", "repeater.example.org"),
                ("Origin", "http://repeater.example.org"),
            ],
        );
        assert!(matches!(answer, Answer::Refused(_)), "{answer:?}");
    }

    #[test]
    fn own_origin_must_match_the_host_exactly() {
        for (host, origin) in [
            ("192.168.4.1:80", "http://192.168.4.1"),
            ("192.168.4.1", "http://192.168.4.1:80"),
            ("192.168.4.1", "https://192.168.4.1"),
            ("192.168.04.1", "http://192.168.04.1"),
            ("192.168.4.1:abc", "http://192.168.4.1:abc"),
            ("192.168.4.1:99999", "http://192.168.4.1:99999"),
            ("[::1]", "http://[::1]"),
            ("0x7f.1", "http://0x7f.1"),
        ] {
            let answer = decide_str(
                "POST /reboot HTTP/1.1",
                &[("Host", host), ("Origin", origin)],
            );
            assert!(matches!(answer, Answer::Refused(_)), "{host} {origin}");
        }
    }

    #[test]
    fn no_origin_works_as_before() {
        let answer = decide_str(
            "POST /update HTTP/1.1",
            &[("Host", "192.168.4.1"), ("Content-Length", "5000")],
        );
        assert_eq!(answer, Answer::Serve { setup_page: false });
        let answer = decide_str("POST /reboot HTTP/1.1", &[]);
        assert_eq!(answer, Answer::Serve { setup_page: false });
    }

    #[test]
    fn odd_capitals_in_header_names_are_found() {
        let answer = decide_str(
            "GET /status HTTP/1.1",
            &[("hOsT", "192.168.4.1"), ("oRiGiN", "http://192.168.4.1")],
        );
        assert_eq!(answer, Answer::Serve { setup_page: false });
        let answer = decide_str("GET /status HTTP/1.1", &[("ORIGIN", SETUP_PAGE_ORIGIN)]);
        assert_eq!(answer, Answer::Serve { setup_page: true });
    }

    #[test]
    fn a_duplicated_header_is_refused() {
        let answer = decide_str(
            "POST /update HTTP/1.1",
            &[
                ("Host", "192.168.4.1"),
                ("Origin", "http://192.168.4.1"),
                ("origin", SETUP_PAGE_ORIGIN),
            ],
        );
        assert_eq!(answer, Answer::Refused("a header came twice"));
        let answer = decide_str(
            "POST /update HTTP/1.1",
            &[
                ("Host", "192.168.4.1"),
                ("HOST", "192.168.4.1"),
                ("Origin", "http://192.168.4.1"),
            ],
        );
        assert_eq!(answer, Answer::Refused("a header came twice"));
    }

    #[test]
    fn a_very_long_header_is_refused_without_panicking() {
        let long = "a".repeat(5000);
        let answer = decide_str(
            "POST /update HTTP/1.1",
            &[("Host", "192.168.4.1"), ("Origin", long.as_str())],
        );
        assert!(matches!(answer, Answer::Refused(_)), "{answer:?}");
        let origin = format!("http://{long}");
        let answer = decide_str(
            "POST /update HTTP/1.1",
            &[("Host", long.as_str()), ("Origin", origin.as_str())],
        );
        assert!(matches!(answer, Answer::Refused(_)), "{answer:?}");
    }

    #[test]
    fn a_query_string_still_names_the_protected_path() {
        let answer = decide_str(
            "POST /update?x=1 HTTP/1.1",
            &[("Host", "192.168.4.1"), ("Origin", "https://evil.example")],
        );
        assert!(matches!(answer, Answer::Refused(_)), "{answer:?}");
        let answer = decide_str(
            "POST /update?x=1 HTTP/1.1",
            &[("Host", "192.168.4.1"), ("Origin", "http://192.168.4.1")],
        );
        assert_eq!(answer, Answer::Serve { setup_page: false });
    }

    #[test]
    fn an_unreadable_request_line_is_served_as_before() {
        assert_eq!(decide(b""), Answer::Serve { setup_page: false });
        assert_eq!(decide(b"\r\n\r\n"), Answer::Serve { setup_page: false });
        assert_eq!(decide(b"nonsense"), Answer::Serve { setup_page: false });
    }
}
