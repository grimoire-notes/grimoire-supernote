//! The two argument lists this program takes, each in the core's order: `fetch_args`
//! (widgetpkg.rs), for a widget package's files, and `http_args` (apphost.rs), for an app's HTTP
//! request. Anything else is refused.

use std::time::Duration;

use crate::fail::Fail;

/// What a list asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    /// a widget package's file, on stdout (fetch.rs)
    Package(Args),
    /// an app's request, its answer in a file (app.rs)
    App(Request),
}

/// What the widget list says: how many redirects may be followed, and the address.
#[derive(Debug, PartialEq, Eq)]
pub struct Args {
    pub max_redirs: u32,
    pub url: String,
}

/// What an app's list says.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    /// how many redirects may be followed (`--max-redirs`)
    pub max_redirs: u32,
    /// the time the whole request may take, its redirects too (`--max-time`); zero: no limit
    pub max_time: Duration,
    /// a HEAD request (`--head`): its answer is the header lines of each answer that came
    pub head: bool,
    /// the most bytes the answer may have (`--max-filesize`); none with `--head`
    pub max_filesize: Option<u64>,
    /// the method (`-X`), or HEAD with `--head`
    pub method: String,
    /// the file the answer goes to (`-o`)
    pub out: String,
    /// the User-Agent of a request with no `User-Agent` line of its own (`-A`)
    pub agent: String,
    /// the request's header lines, in order (each `-H`)
    pub headers: Vec<String>,
    /// the file whose bytes are the upload (`--data-binary @file`)
    pub upload: Option<String>,
    pub url: String,
}

/// The widget list before the redirect count and the address, as the core writes it: `-q` (no
/// configuration file), `-fsSL` (fail on an HTTP error, silent but for the error, follow
/// redirects), `-g` (no globbing: braces and brackets are part of the one address), `--tlsv1.2` (the
/// client here speaks nothing older), https for the
/// address and for every redirect. A test below holds this to the core's own source, so a core
/// that changes its list fails `cargo test -p grimoire-fetch` instead of every fetch on the tablet.
const FIXED: [&str; 9] = ["-q", "-fsSL", "-g", "--tlsv1.2", "--proto", "=https", "--proto-redir", "=https", "--max-redirs"];

/// The app list's start, before the redirect count, as the core writes it: `-q`, `-sS` (silent but
/// for the error; no -f, so an answer of 400 or more is an answer like any other), `-g`, http or
/// https for the address and every redirect, `-L`. Then, in this order: `--max-time` and a count;
/// `--head`, or `--max-filesize` and a count and `-X` and the method; `-o` and the answer's file,
/// `-w %{http_code}`, `-A` and the User-Agent; `-H` and a header line, for each line; `--data-binary
/// @file` when there is an upload; the address, last. A test below holds this to the core's source
/// too.
const APP_FRONT: [&str; 10] = ["-q", "-sS", "-g", "--tlsv1.2", "--proto", "=http,https", "--proto-redir", "=http,https", "-L", "--max-redirs"];
const MAX_TIME: &str = "--max-time";
const HEAD: &str = "--head";
const MAX_FILESIZE: &str = "--max-filesize";
const METHOD: &str = "-X";
const OUT: &str = "-o";
const WRITE_OUT: [&str; 2] = ["-w", "%{http_code}"];
const AGENT: &str = "-A";
const HEADER: &str = "-H";
const UPLOAD: &str = "--data-binary";
/// The characters of a header line's name besides letters and digits (RFC 9110's tchar), as the
/// core's `http_header_line_ok` has them.
const TCHAR: &[u8] = b"!#$%&'*+-.^_`|~";

fn refuse(why: String) -> Fail {
    Fail::new(2, format!("this fetcher takes only Grimoire's fetch arguments: {why}"))
}

/// The arguments after the program's name. Anything but one of the core's two lists is refused
/// (exit 2): a curl option this program does not have must not be taken as done. The second
/// argument tells the lists apart: the widget list's `-fsSL`, the app list's `-sS`.
pub fn parse(args: &[String]) -> Result<Asked, Fail> {
    if args.get(1).is_some_and(|a| a == APP_FRONT[1]) {
        parse_app(args).map(Asked::App)
    } else {
        parse_package(args).map(Asked::Package)
    }
}

/// A count as curl takes one here: decimal digits only.
fn count(text: &str) -> Option<u64> {
    (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.parse().ok()).flatten()
}

fn parse_package(args: &[String]) -> Result<Args, Fail> {
    if args.len() != FIXED.len() + 2 {
        return Err(refuse(format!("{} arguments, not {}", args.len(), FIXED.len() + 2)));
    }
    for (i, want) in FIXED.iter().enumerate() {
        if args[i] != *want {
            return Err(refuse(format!("argument {} is {:?}, not {:?}", i + 1, args[i], want)));
        }
    }
    let count_text = &args[FIXED.len()];
    let Some(max_redirs) = count(count_text).and_then(|n| u32::try_from(n).ok()) else {
        return Err(refuse(format!("--max-redirs {count_text:?} is not a count")));
    };
    let url = args[FIXED.len() + 1].clone();
    if url.is_empty() {
        return Err(refuse("the address is empty".into()));
    }
    Ok(Args { max_redirs, url })
}

/// The app list's arguments, one at a time.
struct Cursor<'a> {
    args: &'a [String],
    at: usize,
}

impl<'a> Cursor<'a> {
    /// The next argument, which the list must have: `what` names it.
    fn take(&mut self, what: &str) -> Result<&'a str, Fail> {
        let Some(arg) = self.args.get(self.at) else {
            return Err(refuse(format!("the list ends where {what} should be")));
        };
        self.at += 1;
        Ok(arg)
    }

    /// The next argument, which must be `want`.
    fn want(&mut self, want: &str) -> Result<(), Fail> {
        let arg = self.take(&format!("{want:?}"))?;
        if arg != want {
            return Err(refuse(format!("argument {} is {arg:?}, not {want:?}", self.at)));
        }
        Ok(())
    }

    /// The count after `option`.
    fn count(&mut self, option: &str) -> Result<u64, Fail> {
        let text = self.take(&format!("{option}'s count"))?;
        count(text).ok_or_else(|| refuse(format!("{option} {text:?} is not a count")))
    }

    /// The next argument is `option` and the address is not it: more of the list comes before the
    /// address, which is always the last.
    fn next_is(&self, option: &str) -> bool {
        self.args.len() - self.at > 1 && self.args[self.at] == option
    }
}

/// A header line as the core lets one through: a name of letters, digits and TCHAR, a colon, and
/// no control character anywhere.
fn header_line_ok(line: &str) -> bool {
    line.split_once(':').is_some_and(|(name, _)| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || TCHAR.contains(&b)))
        && !line.chars().any(char::is_control)
}

fn parse_app(args: &[String]) -> Result<Request, Fail> {
    let mut c = Cursor { args, at: 0 };
    for want in APP_FRONT {
        c.want(want)?;
    }
    let max_redirs = c.count("--max-redirs")?;
    let max_redirs = u32::try_from(max_redirs).map_err(|_| refuse(format!("--max-redirs {max_redirs} is not a count")))?;
    c.want(MAX_TIME)?;
    let max_time = Duration::from_secs(c.count(MAX_TIME)?);
    let (head, max_filesize, method) = match c.take("--head or --max-filesize")? {
        HEAD => (true, None, "HEAD".to_string()),
        MAX_FILESIZE => {
            let most = c.count(MAX_FILESIZE)?;
            c.want(METHOD)?;
            let method = c.take("the method")?;
            // (the core sends HEAD as --head: a -X HEAD would wait for a body no answer has)
            if method.is_empty() || !method.bytes().all(|b| b.is_ascii_uppercase()) || method == "HEAD" {
                return Err(refuse(format!("-X {method:?} is not a method of the core's")));
            }
            (false, Some(most), method.to_string())
        }
        other => return Err(refuse(format!("argument {} is {other:?}, not {HEAD:?} or {MAX_FILESIZE:?}", c.at))),
    };
    c.want(OUT)?;
    let out = c.take("the answer's file")?.to_string();
    if out.is_empty() {
        return Err(refuse("the answer's file is empty".into()));
    }
    for want in WRITE_OUT {
        c.want(want)?;
    }
    c.want(AGENT)?;
    let agent = c.take("the User-Agent")?.to_string();
    if agent.is_empty() || agent.chars().any(char::is_control) {
        return Err(refuse(format!("-A {agent:?} is not a User-Agent")));
    }
    let mut headers = Vec::new();
    while c.next_is(HEADER) {
        c.at += 1;
        let line = c.take("a header line")?;
        if !header_line_ok(line) {
            return Err(refuse(format!("-H {line:?} is not a header line")));
        }
        headers.push(line.to_string());
    }
    let mut upload = None;
    if c.next_is(UPLOAD) {
        c.at += 1;
        let file = c.take("the upload")?;
        let Some(path) = file.strip_prefix('@').filter(|p| !p.is_empty()) else {
            return Err(refuse(format!("--data-binary {file:?} is not @ and a file")));
        };
        // (as curl: a HEAD request has no upload)
        if head {
            return Err(refuse("--head with --data-binary".into()));
        }
        upload = Some(path.to_string());
    }
    let url = c.take("the address")?.to_string();
    if c.at != args.len() {
        return Err(refuse(format!("argument {} is {url:?}, where the address should be the last", c.at)));
    }
    if url.is_empty() {
        return Err(refuse("the address is empty".into()));
    }
    Ok(Request { max_redirs, max_time, head, max_filesize, method, out, agent, headers, upload, url })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(url: &str) -> Vec<String> {
        // widgetpkg.rs fetch_args, as of the core's v2.2.0
        ["-q", "-fsSL", "-g", "--tlsv1.2", "--proto", "=https", "--proto-redir", "=https", "--max-redirs", "5", url].map(String::from).to_vec()
    }

    fn package(args: &[String]) -> Result<Args, Fail> {
        parse(args).map(|asked| match asked {
            Asked::Package(a) => a,
            other => panic!("{args:?} taken as {other:?}"),
        })
    }

    fn app(args: &[String]) -> Result<Request, Fail> {
        parse(args).map(|asked| match asked {
            Asked::App(r) => r,
            other => panic!("{args:?} taken as {other:?}"),
        })
    }

    #[test]
    fn the_cores_list_is_taken() {
        let url = "https://raw.githubusercontent.com/a/b/main/package.yaml";
        assert_eq!(package(&list(url)), Ok(Args { max_redirs: 5, url: url.into() }));
        let mut other = list(url);
        other[9] = "0".into();
        assert_eq!(package(&other).map(|a| a.max_redirs), Ok(0));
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
            // the program: the one the platform named (grimoire-tablet's name_fetcher: the shell's link named
            // curl), by its whole path
            "std::ffi::CString::new(curl_program())".to_string(),
            "pub fn set_platform_curl(path: &str) -> bool {".to_string(),
            "if let Some(named) = PLATFORM_CURL.get().filter(|p| executable(std::path::Path::new(p))) {".to_string(),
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

    /// Settings > Updates asks the port's release feed (crates/platform RELEASE_FEED) with the same
    /// list: the core starts it as a widget fetch (update.rs). Its query is part of the one address.
    #[test]
    fn the_release_feed_goes_through_the_same_list() {
        let core = include_str!("../../../core/rust/src/update.rs");
        assert!(core.contains("WidgetFetch::start(f.url, FEED_ANSWER_MAX)"), "core/rust/src/update.rs no longer asks the release feed with the widget fetcher");
        let platform = include_str!("../../platform/src/lib.rs");
        let feed = "https://api.github.com/repos/grimoire-notes/grimoire-supernote/releases?per_page=20";
        assert!(platform.contains(&format!("pub const RELEASE_FEED: &str = {feed:?};")), "crates/platform's RELEASE_FEED changed: change it here too");
        assert_eq!(package(&list(feed)), Ok(Args { max_redirs: 5, url: feed.into() }));
    }

    #[test]
    fn the_whole_address_is_one_argument() {
        // (-g: braces and brackets are part of the one address. parse keeps the argument as it
        // came; the fetch parses it as a URL, which may percent-encode some of it, see fetch.rs)
        let url = "https://example.org/{a}/[b]?q=1#frag";
        assert_eq!(package(&list(url)).map(|a| a.url), Ok(url.to_string()));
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
        // (the app list's second argument with the widget list's shape after it)
        let mut mixed = base.clone();
        mixed[1] = "-sS".into();
        cases.push(mixed);
        for case in cases {
            let err = parse(&case).expect_err(&format!("{case:?} must be refused"));
            assert_eq!(err.code, 2, "{case:?}");
            assert!(err.to_string().starts_with("curl: (2) "), "{err}");
        }
    }

    /// apphost.rs http_args, as of the core's 2.3.0-beta.1 (its own test's three lists are below).
    fn http_list(method: &str, url: &str, header_lines: &[&str], body_path: &str, request_path: Option<&str>) -> Vec<String> {
        let mut args: Vec<String> =
            ["-q", "-sS", "-g", "--tlsv1.2", "--proto", "=http,https", "--proto-redir", "=http,https", "-L", "--max-redirs", "5", "--max-time", "30"].map(String::from).to_vec();
        if method == "HEAD" {
            args.push("--head".to_string());
        } else {
            args.extend(["--max-filesize", "8388608", "-X", method].map(String::from));
        }
        args.extend(["-o", body_path, "-w", "%{http_code}", "-A", "Grimoire-App/2.3"].map(String::from));
        for line in header_lines {
            args.extend(["-H".to_string(), line.to_string()]);
        }
        if let Some(request) = request_path {
            args.extend(["--data-binary".to_string(), format!("@{request}")]);
        }
        args.push(url.to_string());
        args
    }

    fn request(method: &str, url: &str, headers: &[&str], out: &str, upload: Option<&str>) -> Request {
        let head = method == "HEAD";
        Request {
            max_redirs: 5,
            max_time: Duration::from_secs(30),
            head,
            max_filesize: (!head).then_some(8_388_608),
            method: method.to_string(),
            out: out.to_string(),
            agent: "Grimoire-App/2.3".to_string(),
            headers: headers.iter().map(|h| h.to_string()).collect(),
            upload: upload.map(String::from),
            url: url.to_string(),
        }
    }

    /// The three lists of the core's own test of http_args: a POST with two header lines and an
    /// upload, a plain GET, and a HEAD with a header line.
    fn the_cores_three() -> [(Vec<String>, Request); 3] {
        let url = "https://example.org/a?b=[1]&c={x,y}";
        let headers = ["Accept: text/plain", "X-A: 1"];
        [
            (
                http_list("POST", url, &headers, "/s/http/1.body", Some("/s/http/1.request")),
                request("POST", url, &headers, "/s/http/1.body", Some("/s/http/1.request")),
            ),
            (http_list("GET", "http://example.org/", &[], "/s/http/2.body", None), request("GET", "http://example.org/", &[], "/s/http/2.body", None)),
            (
                http_list("HEAD", "http://example.org/", &["X-A: 1"], "/s/http/3.body", None),
                request("HEAD", "http://example.org/", &["X-A: 1"], "/s/http/3.body", None),
            ),
        ]
    }

    #[test]
    fn the_cores_app_lists_are_taken() {
        for (list, want) in the_cores_three() {
            assert_eq!(app(&list).as_ref(), Ok(&want), "{list:?}");
        }
        // (the counts are taken whatever their values, as the widget list's)
        let mut other = http_list("PATCH", "http://example.org/", &["user-agent: mine/2", "Content-Type: application/json"], "/b", Some("/r"));
        other[10] = "0".into();
        other[12] = "0".into();
        other[14] = "1".into();
        let taken = app(&other).unwrap();
        assert_eq!((taken.max_redirs, taken.max_time, taken.max_filesize, taken.method.as_str()), (0, Duration::ZERO, Some(1), "PATCH"));
        assert_eq!(taken.headers, ["user-agent: mine/2", "Content-Type: application/json"]);
        // (a header line with no value, which takes the line of that name away, is a line)
        let lines = app(&http_list("GET", "http://example.org/", &["User-Agent:", "Accept:"], "/b", None)).unwrap().headers;
        assert_eq!(lines, ["User-Agent:", "Accept:"]);
    }

    /// The core that is built with this port must still run curl with the app list `parse_app`
    /// takes, else every app request on the tablet fails with "curl: (2) ..." and no host test
    /// would say so. This reads the core's source, white space aside (its layout is not part of
    /// the list): if it fails after the submodule moved, change the app list's constants and
    /// `parse_app` (and `http_list` above) to the core's new list, or the core back.
    #[test]
    fn the_core_still_runs_curl_with_the_app_list() {
        let flat = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let core = flat(include_str!("../../../core/rust/src/apphost.rs"));
        let quoted = |list: &[&str]| list.iter().map(|a| format!("{a:?}")).collect::<Vec<_>>().join(", ");
        let tchar = String::from_utf8_lossy(TCHAR);
        let http_args = [
            "fn http_args(method: &str, url: &str, header_lines: &[&str], body_path: &str, request_path: Option<&str>) -> Vec<String> {".to_string(),
            "let redirects = HTTP_REDIRECTS_MAX.to_string();".to_string(),
            "let answer = HTTP_ANSWER_MAX.to_string();".to_string(),
            // (the time is a count too: "30" is the core's today)
            format!("let mut args: Vec<String> = [ {}, &redirects, {MAX_TIME:?}, \"30\", ].map(String::from).to_vec();", quoted(&APP_FRONT)),
            format!("if method == \"HEAD\" {{ args.push({HEAD:?}.to_string()); }} else {{ args.extend([{MAX_FILESIZE:?}, &answer, {METHOD:?}, method].map(String::from)); }}"),
            format!("args.extend([{OUT:?}, body_path, {}, {AGENT:?}, HTTP_USER_AGENT].map(String::from));", quoted(&WRITE_OUT)),
            format!("for line in header_lines {{ args.extend([{HEADER:?}.to_string(), line.to_string()]); }}"),
            format!("if let Some(request) = request_path {{ args.extend([{UPLOAD:?}.to_string(), format!(\"@{{request}}\")]); }}"),
            "args.push(url.to_string()); args }".to_string(),
        ]
        .join(" ");
        let wanted = [
            // the program, the fetcher's (the one the platform named), and what it is given
            "let mut cmd = Command::new(crate::widgetpkg::curl_program());".to_string(),
            "let args = http_args(&method, url, &header_lines, &files.path(\"body\"), (!body.is_empty()).then_some(request_path.as_str()));".to_string(),
            http_args,
            // (counts and a text, which parse takes whatever their values)
            "const HTTP_REDIRECTS_MAX: u32 = ".to_string(),
            "const HTTP_ANSWER_MAX: u64 = ".to_string(),
            "const HTTP_USER_AGENT: &str = \"".to_string(),
            // what parse_app holds the method and each header line to, and HEAD without an
            // upload: what http_start lets through
            "let method = method.trim().to_ascii_uppercase(); if method.is_empty() || method.len() > HTTP_METHOD_MAX || !method.bytes().all(|b| b.is_ascii_uppercase())".to_string(),
            "if method == \"HEAD\" && !body.is_empty() { return -1; }".to_string(),
            format!("!name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b\"{tchar}\".contains(&b)) && !value.chars().any(char::is_control) }}"),
        ];
        for text in wanted {
            assert!(core.contains(&text), "core/rust/src/apphost.rs no longer has `{text}`: the core's app request arguments changed");
        }
    }

    #[test]
    fn an_app_list_changed_in_any_way_is_refused_with_exit_2() {
        let mut cases: Vec<Vec<String>> = Vec::new();
        for (list, _) in the_cores_three() {
            // each argument left out, and an option this program does not have put in anywhere
            for i in 0..list.len() {
                let mut fewer = list.clone();
                fewer.remove(i);
                cases.push(fewer);
            }
            for i in 0..=list.len() {
                let mut more = list.clone();
                more.insert(i, "-k".into());
                cases.push(more);
            }
            // two of the options the other way round
            let mut swapped = list.clone();
            swapped.swap(0, 2);
            cases.push(swapped);
        }
        let get = || http_list("GET", "http://example.org/", &["X-A: 1"], "/b", None);
        let changed = |i: usize, to: &str| {
            let mut list = get();
            list[i] = to.into();
            list
        };
        for (i, to) in [
            (2, "-G"),
            (4, "=all"),
            (6, "=https"),
            (7, "-l"),
            (9, "-1"),
            (9, "99999999999"),
            (11, "thirty"),
            (11, "0.5"),
            (13, "8M"),
            (13, ""),
            (14, "--request"),
            (15, "get"),
            (15, "M-SEARCH"),
            (15, ""),
            (15, "HEAD"),
            (16, "--output"),
            (17, ""),
            (19, "%{url}"),
            (21, ""),
            (21, "agent\r\nX-B: 2"),
        ] {
            cases.push(changed(i, to));
        }
        for line in ["no colon", ": no name", "X A: 1", "(X-A): 1", "X-A: a\u{1}b", "X-A: 1\r\nX-B: 2", ""] {
            cases.push(changed(23, line));
        }
        // the upload: not @ and a file, and with --head (curl's 2 too)
        let mut upload = http_list("POST", "http://example.org/", &[], "/b", Some("/r"));
        let at = upload.len() - 2;
        upload[at] = "/r".into();
        cases.push(upload.clone());
        upload[at] = "@".into();
        cases.push(upload);
        let mut head = http_list("HEAD", "http://example.org/", &[], "/b", None);
        head.splice(head.len() - 1..head.len() - 1, ["--data-binary".to_string(), "@/r".to_string()]);
        cases.push(head);
        // an empty address, an empty file, and the header lines after the upload
        cases.push(changed(24, ""));
        let mut late = http_list("POST", "http://example.org/", &[], "/b", Some("/r"));
        late.splice(late.len() - 1..late.len() - 1, ["-H".to_string(), "X-A: 1".to_string()]);
        cases.push(late);
        for case in cases {
            let err = parse(&case).expect_err(&format!("{case:?} must be refused"));
            assert_eq!(err.code, 2, "{case:?}");
            assert!(err.to_string().starts_with("curl: (2) "), "{err}");
        }
    }
}
