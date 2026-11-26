//! The one argument list this program takes: the core's `fetch_args` (widgetpkg.rs), in its order.

use crate::fail::Fail;

/// What the list says: how many redirects may be followed, and the address.
#[derive(Debug, PartialEq, Eq)]
pub struct Args {
    pub max_redirs: u32,
    pub url: String,
}

/// The list before the redirect count and the address, as the core writes it: `-q` (no
/// configuration file), `-fsSL` (fail on an HTTP error, silent but for the error, follow
/// redirects), `-g` (no globbing: braces and brackets are part of the one address), https for the
/// address and for every redirect. A test below holds this to the core's own source, so a core
/// that changes its list fails `cargo test -p grimoire-fetch` instead of every fetch on the tablet.
const FIXED: [&str; 8] = ["-q", "-fsSL", "-g", "--proto", "=https", "--proto-redir", "=https", "--max-redirs"];

fn refuse(why: String) -> Fail {
    Fail::new(2, format!("this fetcher takes only Grimoire's fetch arguments: {why}"))
}

/// The arguments after the program's name. Anything but the core's list is refused (exit 2): a
/// curl option this program does not have must not be taken as done.
pub fn parse(args: &[String]) -> Result<Args, Fail> {
    if args.len() != FIXED.len() + 2 {
        return Err(refuse(format!("{} arguments, not {}", args.len(), FIXED.len() + 2)));
    }
    for (i, want) in FIXED.iter().enumerate() {
        if args[i] != *want {
            return Err(refuse(format!("argument {} is {:?}, not {:?}", i + 1, args[i], want)));
        }
    }
    let count = &args[FIXED.len()];
    let max_redirs = if !count.is_empty() && count.bytes().all(|b| b.is_ascii_digit()) { count.parse::<u32>().ok() } else { None };
    let Some(max_redirs) = max_redirs else {
        return Err(refuse(format!("--max-redirs {count:?} is not a count")));
    };
    let url = args[FIXED.len() + 1].clone();
    if url.is_empty() {
        return Err(refuse("the address is empty".into()));
    }
    Ok(Args { max_redirs, url })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(url: &str) -> Vec<String> {
        // widgetpkg.rs fetch_args, as of the core's v2.2.0
        ["-q", "-fsSL", "-g", "--proto", "=https", "--proto-redir", "=https", "--max-redirs", "5", url].map(String::from).to_vec()
    }

    #[test]
    fn the_cores_list_is_taken() {
        let url = "https://raw.githubusercontent.com/a/b/main/package.yaml";
        assert_eq!(parse(&list(url)), Ok(Args { max_redirs: 5, url: url.into() }));
        let mut other = list(url);
        other[8] = "0".into();
        assert_eq!(parse(&other).map(|a| a.max_redirs), Ok(0));
    }

    /// The core that is built with this port (the `core` submodule) must still run curl with the
    /// list `FIXED` takes, else every fetch on the tablet ends with "curl exited 2" and no host
    /// test would say so. This reads the core's source: if it fails after the submodule moved,
    /// change `FIXED` (and `parse`) to the core's new list, or the core back.
    #[test]
    fn the_core_still_runs_curl_with_this_list() {
        let core = include_str!("../../../core/rust/src/widgetpkg.rs");
        let quoted: Vec<String> = FIXED.iter().map(|a| format!("{a:?}")).collect();
        let list = format!("[{}, &redirects, url]", quoted.join(", "));
        let wanted = [
            // the program, found on PATH (the shell's link named curl)
            "std::ffi::CString::new(\"curl\")".to_string(),
            "fn fetch_args(url: &str) -> Vec<String> {".to_string(),
            "let redirects = FETCH_REDIRECTS_MAX.to_string();".to_string(),
            // (a count, which parse takes whatever its value)
            "const FETCH_REDIRECTS_MAX: u32 = ".to_string(),
            list,
        ];
        for text in wanted {
            assert!(core.contains(&text), "core/rust/src/widgetpkg.rs no longer has `{text}`: the core's fetch arguments changed");
        }
    }

    #[test]
    fn the_whole_address_is_one_argument() {
        // (-g: braces and brackets are part of the one address. parse keeps the argument as it
        // came; the fetch parses it as a URL, which may percent-encode some of it, see fetch.rs)
        let url = "https://example.org/{a}/[b]?q=1#frag";
        assert_eq!(parse(&list(url)).map(|a| a.url), Ok(url.to_string()));
    }

    #[test]
    fn anything_else_is_refused_with_exit_2() {
        let url = "https://example.org/x";
        let base = list(url);
        let mut cases: Vec<Vec<String>> = Vec::new();
        cases.push(Vec::new());
        cases.push(vec![url.into()]);
        cases.push(base[..9].to_vec());
        let mut extra = base.clone();
        extra.push("-k".into());
        cases.push(extra);
        let mut swapped = base.clone();
        swapped.swap(0, 1);
        cases.push(swapped);
        for (i, other) in [(1, "-fsS"), (2, "-k"), (4, "=http,https"), (6, "=all"), (7, "--max-time")] {
            let mut changed = base.clone();
            changed[i] = other.into();
            cases.push(changed);
        }
        for count in ["", "-1", "five", "5 ", "+5", "99999999999"] {
            let mut changed = base.clone();
            changed[8] = count.into();
            cases.push(changed);
        }
        let mut empty = base.clone();
        empty[9] = String::new();
        cases.push(empty);
        for case in cases {
            let err = parse(&case).expect_err(&format!("{case:?} must be refused"));
            assert_eq!(err.code, 2, "{case:?}");
            assert!(err.to_string().starts_with("curl: (2) "), "{err}");
        }
    }
}
