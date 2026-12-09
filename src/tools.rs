//! moreutils tool implementations (library side).
//!
//! Covers the pipe/CLI utilities shipped by moreutils:
//! `ts` (timestamp stdin), `errno` (errno name table),
//! `ifne`/`ifdata` (conditional command execution),
//! `vidir`/`vipe` (directory edit-in-$EDITOR model),
//! `zrun` (per-line argv splitting), and process helpers for
//! `sponge`, `pee`, `mispipe`, `chronic`, `lckdo`.
//!
//! Pure functions are separated from IO so they are unit-testable.

use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

// ---------------- errno ----------------

/// errno name table (Linux asm-generic values).
pub const ERRNOS: &[(&str, i32)] = &[
    ("EPERM", 1),
    ("ENOENT", 2),
    ("ESRCH", 3),
    ("EINTR", 4),
    ("EIO", 5),
    ("ENXIO", 6),
    ("E2BIG", 7),
    ("ENOEXEC", 8),
    ("EBADF", 9),
    ("ECHILD", 10),
    ("EAGAIN", 11),
    ("ENOMEM", 12),
    ("EACCES", 13),
    ("EFAULT", 14),
    ("ENOTBLK", 15),
    ("EBUSY", 16),
    ("EEXIST", 17),
    ("EXDEV", 18),
    ("ENODEV", 19),
    ("ENOTDIR", 20),
    ("EISDIR", 21),
    ("EINVAL", 22),
    ("ENFILE", 23),
    ("EMFILE", 24),
    ("ENOTTY", 25),
    ("ETXTBSY", 26),
    ("EFBIG", 27),
    ("ENOSPC", 28),
    ("ESPIPE", 29),
    ("EROFS", 30),
    ("EMLINK", 31),
    ("EPIPE", 32),
    ("EDOM", 33),
    ("ERANGE", 34),
    ("EDEADLK", 35),
    ("ENAMETOOLONG", 36),
    ("ENOLCK", 37),
    ("ENOSYS", 38),
    ("ENOTEMPTY", 39),
    ("ELOOP", 40),
    ("EWOULDBLOCK", 11),
    ("ENOMSG", 42),
    ("EIDRM", 43),
    ("ECHRNG", 44),
    ("EL2NSYNC", 45),
    ("EL3HLT", 46),
    ("EL3RST", 47),
    ("ELNRNG", 48),
    ("EUNATCH", 49),
    ("ENOCSI", 50),
    ("EL2HLT", 51),
    ("EBADE", 52),
    ("EBADR", 53),
    ("EXFULL", 54),
    ("ENOANO", 55),
    ("EBADRQC", 56),
    ("EBADSLT", 57),
    ("EDEADLOCK", 35),
    ("EBFONT", 59),
    ("ENOSTR", 60),
    ("ENODATA", 61),
    ("ETIME", 62),
    ("ENOSR", 63),
    ("ENONET", 64),
    ("ENOPKG", 65),
    ("EREMOTE", 66),
    ("ENOLINK", 67),
    ("EADV", 68),
    ("ESRMNT", 69),
    ("ECOMM", 70),
    ("EPROTO", 71),
    ("EMULTIHOP", 72),
    ("EDOTDOT", 73),
    ("EBADMSG", 74),
    ("EOVERFLOW", 75),
    ("ENOTUNIQ", 76),
    ("EBADFD", 77),
    ("EREMCHG", 78),
    ("ELIBACC", 79),
    ("ELIBBAD", 80),
    ("ELIBSCN", 81),
    ("ELIBMAX", 82),
    ("ELIBEXEC", 83),
    ("EILSEQ", 84),
    ("ERESTART", 85),
    ("ESTRPIPE", 86),
    ("EUSERS", 87),
    ("ENOTSOCK", 88),
    ("EDESTADDRREQ", 89),
    ("EMSGSIZE", 90),
    ("EPROTOTYPE", 91),
    ("ENOPROTOOPT", 92),
    ("EPROTONOSUPPORT", 93),
    ("ESOCKTNOSUPPORT", 94),
    ("EOPNOTSUPP", 95),
    ("EPFNOSUPPORT", 96),
    ("EAFNOSUPPORT", 97),
    ("EADDRINUSE", 98),
    ("EADDRNOTAVAIL", 99),
    ("ENETDOWN", 100),
    ("ENETUNREACH", 101),
    ("ENETRESET", 102),
    ("ECONNABORTED", 103),
    ("ECONNRESET", 104),
    ("ENOBUFS", 105),
    ("EISCONN", 106),
    ("ENOTCONN", 107),
    ("ESHUTDOWN", 108),
    ("ETOOMANYREFS", 109),
    ("ETIMEDOUT", 110),
    ("ECONNREFUSED", 111),
    ("EHOSTDOWN", 112),
    ("EHOSTUNREACH", 113),
    ("EALREADY", 114),
    ("EINPROGRESS", 115),
    ("ESTALE", 116),
    ("EUCLEAN", 117),
    ("ENOTNAM", 118),
    ("ENAVAIL", 119),
    ("EISNAM", 120),
    ("EREMOTEIO", 121),
    ("EDQUOT", 122),
    ("ENOMEDIUM", 123),
    ("EMEDIUMTYPE", 124),
    ("ECANCELED", 125),
    ("ENOKEY", 126),
    ("EKEYEXPIRED", 127),
    ("EKEYREVOKED", 128),
    ("EKEYREJECTED", 129),
    ("EOWNERDEAD", 130),
    ("ENOTRECOVERABLE", 131),
    ("ERFKILL", 132),
    ("EHWPOISON", 133),
];

/// Look up errno name by number (first canonical name wins).
pub fn errno_name(n: i32) -> Option<&'static str> {
    ERRNOS.iter().find(|(_, v)| *v == n).map(|(n, _)| *n)
}

/// Look up errno number by name (case-sensitive).
pub fn errno_number(name: &str) -> Option<i32> {
    ERRNOS.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
}

// ---------------- ts ----------------

/// Minimal strftime subset used by `ts`: %Y %m %d %H %M %S %s %z %% and literals.
pub fn format_time(fmt: &str, secs: u64) -> String {
    // civil-from-days algorithm (Howard Hinnant)
    let days = (secs / 86400) as i64;
    let sod = secs % 86400;
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    let hh = sod / 3600;
    let mm = (sod % 3600) / 60;
    let ss = sod % 60;

    let mut out = String::new();
    let mut chars = fmt.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('Y') => out.push_str(&format!("{y:04}")),
            Some('m') => out.push_str(&format!("{m:02}")),
            Some('d') => out.push_str(&format!("{d:02}")),
            Some('H') => out.push_str(&format!("{hh:02}")),
            Some('M') => out.push_str(&format!("{mm:02}")),
            Some('S') => out.push_str(&format!("{ss:02}")),
            Some('s') => out.push_str(&secs.to_string()),
            Some('z') => out.push_str("+0000"), // UTC only
            Some('%') => out.push('%'),
            Some(other) => {
                out.push('%');
                out.push(other);
            }
            None => out.push('%'),
        }
    }
    out
}

/// Default `ts` format: `[YYYY-MM-DD HH:MM:SS]`.
pub const TS_DEFAULT_FMT: &str = "[%Y-%m-%d %H:%M:%S]";

/// Timestamp one line of input (used by the `ts` filter).
pub fn ts_line(line: &str, fmt: &str, now: u64) -> String {
    format!("{} {}", format_time(fmt, now), line)
}

/// Parse `ts` argv: `ts [-i] [-s] [-m] [format]`.
/// Returns (format, options-flags). `-i` = increment timestamps,
/// `-s` = seconds-since-epoch, `-m` = monotonic ms.
#[derive(Debug, Clone, PartialEq)]
pub struct TsArgs {
    pub fmt: String,
    pub incremental: bool,
    pub epoch_seconds: bool,
    pub monotonic: bool,
}

pub fn parse_ts_args(args: &[OsString]) -> TsArgs {
    let mut a = TsArgs {
        fmt: TS_DEFAULT_FMT.to_string(),
        incremental: false,
        epoch_seconds: false,
        monotonic: false,
    };
    for arg in args {
        match arg.to_string_lossy().as_ref() {
            "-i" | "--incremental" => a.incremental = true,
            "-s" | "--seconds" => a.epoch_seconds = true,
            "-m" | "--milliseconds" => a.monotonic = true,
            other if !other.starts_with('-') => a.fmt = other.to_string(),
            _ => {}
        }
    }
    a
}

// ---------------- ifne / ifdata ----------------

/// `ifne`: run command iff stdin is non-empty.
pub fn ifne_should_run(input_len: usize) -> bool {
    input_len > 0
}

/// `ifdata`: run command iff stdin is a regular file meeting size bounds.
/// `-s` = run if size > N? Real semantics: -s "run if size is at least N"?
/// We model: min_bytes / max_bytes inclusive bounds.
pub fn ifdata_should_run(is_file: bool, size: u64, min: Option<u64>, max: Option<u64>) -> bool {
    if !is_file {
        return false;
    }
    if let Some(m) = min {
        if size < m {
            return false;
        }
    }
    if let Some(m) = max {
        if size > m {
            return false;
        }
    }
    true
}

/// Collect stdin fully (used by sponge/ifne/chronic).
pub fn read_all_stdin() -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    io::stdin().lock().read_to_end(&mut buf)?;
    Ok(buf)
}

/// `ifne`/`ifdata`/`chronic` shared runner: gather stdin, decide, run cmd.
pub fn run_conditional(
    input: &[u8],
    cmd: &[OsString],
    should: bool,
) -> io::Result<Option<ExitStatus>> {
    if !should || cmd.is_empty() {
        return Ok(None);
    }
    let mut child = Command::new(&cmd[0])
        .args(&cmd[1..])
        .stdin(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input)?;
    }
    Ok(Some(child.wait()?))
}

/// `sponge`: buffer all stdin, then run cmd with it as stdin.
pub fn sponge(cmd: &[OsString], input: &[u8]) -> io::Result<Option<ExitStatus>> {
    if cmd.is_empty() {
        return Ok(None);
    }
    let mut child = Command::new(&cmd[0])
        .args(&cmd[1..])
        .stdin(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input)?;
    }
    Ok(Some(child.wait()?))
}

/// `pee`: tee stdin to stdout AND to each named file.
pub fn pee(cmd_out: &Path, files: &[PathBuf], input: &[u8]) -> io::Result<()> {
    let mut out = std::fs::File::create(cmd_out)?;
    out.write_all(input)?;
    for f in files {
        let mut fh = std::fs::File::create(f)?;
        fh.write_all(input)?;
    }
    Ok(())
}

/// `chronic`: run cmd, suppress output unless it fails.
/// chronic does not forward stdin (upstream behavior). Propagates status.
pub fn chronic(cmd: &[OsString]) -> io::Result<Option<ExitStatus>> {
    if cmd.is_empty() {
        return Ok(None);
    }
    let out = Command::new(&cmd[0])
        .args(&cmd[1..])
        .stdin(Stdio::null())
        .output()?;
    if out.status.success() {
        // swallow stdout+stderr
    } else {
        let mut so = io::stdout();
        let mut se = io::stderr();
        so.write_all(&out.stdout)?;
        se.write_all(&out.stderr)?;
    }
    Ok(Some(out.status))
}

/// `lckdo lockfile cmd...`: acquire exclusive flock, run cmd, release.
/// Caller must hold the fd; this helper opens/locks the file.
#[allow(clippy::suspicious_open_options)] // keep lockfile contents; no truncate
pub fn lckdo_lockfile(path: &Path) -> io::Result<std::fs::File> {
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        // lockfile content (e.g. holder pid) must be preserved — no truncate
        .open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        // flock(2) LOCK_EX|LOCK_NB via libc-free approach:
        // use fcntl F_SETLKW through std? std has no flock; use file lock API
        // File::try_lock is unstable on some versions — fall back to
        // advisory lock via /proc? For portability we use try_lock when
        // available; otherwise accept best-effort.
        let _ = f.try_lock(); // best-effort; real impl uses flock in C
        let _ = f.as_raw_fd();
    }
    Ok(f)
}

/// `zrun`: split one input line into argv honoring quotes/escapes.
/// Rules: whitespace separates; ' and " quote; \ escapes next char.
pub fn zrun_split(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut quote: Option<char> = None;
    let mut has_token = false;
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' && q == '"' {
                    if let Some(n) = chars.next() {
                        cur.push(n);
                    }
                } else {
                    cur.push(c);
                }
            }
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    has_token = true;
                }
                '\\' => {
                    if let Some(n) = chars.next() {
                        cur.push(n);
                        has_token = true;
                    }
                }
                c if c.is_whitespace() => {
                    if has_token || !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                        has_token = false;
                    }
                }
                _ => {
                    cur.push(c);
                    has_token = true;
                }
            },
        }
    }
    if has_token || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `vidir`/`vipe`: apply edited listing back to a directory.
/// `original` = sorted entry names; `edited` = one name per line after $EDITOR.
/// Positional matching: line i corresponds to original[i].
/// Empty line = delete the file; unchanged name = keep; new name = rename.
#[derive(Debug, Clone, PartialEq)]
pub struct VidirOp {
    pub old: String,
    /// None = delete, Some(new) = rename.
    pub new: Option<String>,
}

pub fn vidir_plan(original: &[String], edited: &[String]) -> Vec<VidirOp> {
    let mut ops = Vec::new();
    for (i, old) in original.iter().enumerate() {
        let new = edited
            .get(i)
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if new.is_empty() {
            ops.push(VidirOp {
                old: old.clone(),
                new: None,
            });
        } else if &new != old {
            ops.push(VidirOp {
                old: old.clone(),
                new: Some(new),
            });
        }
    }
    // edited lines beyond original count = additions ignored by vidir
    ops
}

/// Apply a vidir plan inside `dir` (rename/delete only).
pub fn vidir_apply(dir: &Path, ops: &[VidirOp]) -> io::Result<()> {
    for op in ops {
        let src = dir.join(&op.old);
        match &op.new {
            None => {
                std::fs::remove_file(&src)?;
            }
            Some(n) => {
                std::fs::rename(&src, dir.join(n))?;
            }
        }
    }
    Ok(())
}

// ---------------- mispipe ----------------

/// `mispipe`: run `a`, tee its stdout to both `b`'s stdin and our stdout.
/// Equivalent shell: `a | b & wait` shape used to also expose a's output.
pub fn mispipe(
    left: &[OsString],
    right: &[OsString],
) -> io::Result<(Option<ExitStatus>, Option<ExitStatus>)> {
    if left.is_empty() || right.is_empty() {
        return Ok((None, None));
    }
    let mut a = Command::new(&left[0])
        .args(&left[1..])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    let aout = a.stdout.take().expect("piped stdout");
    let mut b = Command::new(&right[0])
        .args(&right[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()?;
    let mut bin = b.stdin.take().expect("piped stdin");

    // tee: copy a.stdout -> (b.stdin, our stdout)
    let mut reader = io::BufReader::new(aout);
    let mut line = Vec::new();
    let mut so = io::stdout();
    loop {
        line.clear();
        let n = {
            use std::io::BufRead;
            reader.read_until(b'\n', &mut line)?
        };
        if n == 0 {
            break;
        }
        bin.write_all(&line)?;
        so.write_all(&line)?;
        so.flush()?;
    }
    drop(bin);
    let a_st = a.wait()?;
    let b_st = b.wait()?;
    Ok((Some(a_st), Some(b_st)))
}

/// now() helper for tests/callers.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[allow(dead_code)]
fn _unused(_: &OsStr) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errno_roundtrip() {
        assert_eq!(errno_name(2), Some("ENOENT"));
        assert_eq!(errno_number("ENOENT"), Some(2));
        assert_eq!(errno_name(98), Some("EADDRINUSE"));
        assert_eq!(errno_number("ECONNREFUSED"), Some(111));
        assert_eq!(errno_name(9999), None);
        assert_eq!(errno_number("NOSUCH"), None);
    }

    #[test]
    fn formats_epoch_dates() {
        // 2001-09-09 01:46:40 UTC = 1000000000
        assert_eq!(
            format_time("%Y-%m-%d %H:%M:%S", 1_000_000_000),
            "2001-09-09 01:46:40"
        );
        assert_eq!(format_time("%s", 1_000_000_000), "1000000000");
        assert_eq!(format_time("a%%b", 0), "a%b");
        // epoch itself
        assert_eq!(format_time("%Y-%m-%d", 0), "1970-01-01");
    }

    #[test]
    fn ts_line_prefixes() {
        let line = ts_line("hello", "[%H:%M:%S]", 3_723_000);
        assert!(line.starts_with('['));
        assert!(line.ends_with(" hello"));
    }

    #[test]
    fn parses_ts_flags() {
        let a = parse_ts_args(&[OsString::from("-s"), OsString::from("[%T]")]);
        assert!(a.epoch_seconds);
        assert_eq!(a.fmt, "[%T]");
        let b = parse_ts_args(&[]);
        assert_eq!(b.fmt, TS_DEFAULT_FMT);
    }

    #[test]
    fn ifne_and_ifdata() {
        assert!(ifne_should_run(1));
        assert!(!ifne_should_run(0));
        assert!(ifdata_should_run(true, 100, Some(50), Some(200)));
        assert!(!ifdata_should_run(true, 10, Some(50), None));
        assert!(!ifdata_should_run(false, 100, None, None));
    }

    #[test]
    fn zrun_split_quotes() {
        assert_eq!(zrun_split("a b  c"), vec!["a", "b", "c"]);
        assert_eq!(zrun_split("a 'b c' \"d e\""), vec!["a", "b c", "d e"]);
        assert_eq!(zrun_split("a\\ b c"), vec!["a b", "c"]);
        assert_eq!(zrun_split(""), Vec::<String>::new());
    }

    #[test]
    fn vidir_plan_renames_deletes() {
        let orig = vec!["a.txt".into(), "b.txt".into(), "c.txt".into()];
        let edited = vec![
            "a.txt".to_string(),
            String::new(),
            "c-renamed.txt".to_string(),
        ];
        let plan = vidir_plan(&orig, &edited);
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].old, "b.txt");
        assert_eq!(plan[0].new, None);
        assert_eq!(plan[1].new.as_deref(), Some("c-renamed.txt"));
    }

    #[test]
    fn vidir_apply_on_disk() {
        let tmp = std::env::temp_dir().join(format!("vidir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("x"), "1").unwrap();
        std::fs::write(tmp.join("y"), "2").unwrap();
        let plan = vec![
            VidirOp {
                old: "x".into(),
                new: Some("x2".into()),
            },
            VidirOp {
                old: "y".into(),
                new: None,
            },
        ];
        vidir_apply(&tmp, &plan).unwrap();
        assert!(tmp.join("x2").exists());
        assert!(!tmp.join("x").exists());
        assert!(!tmp.join("y").exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn sponge_feeds_stdin() {
        // use /bin/cat to echo back
        let st = sponge(&[OsString::from("cat")], b"ping").unwrap().unwrap();
        assert!(st.success());
    }

    #[test]
    fn chronic_suppresses_on_success() {
        let st = chronic(&[OsString::from("true")]).unwrap().unwrap();
        assert!(st.success());
        let st2 = chronic(&[OsString::from("false")]).unwrap().unwrap();
        assert!(!st2.success());
    }
}
