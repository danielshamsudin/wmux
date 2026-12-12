//! Client side of the control commands (`wmux send-keys`, `capture-pane`, ...).
//!
//! A full target is `session:window.pane` or `session:%id`. The session part
//! is found here; the rest goes to that session's server (see server/ctl.rs).
//! With no session part: the session this program runs in ($WMUX), else the
//! newest session. A bare `%id` is looked up in every session.

use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};

use crate::{proto, session};

/// Flags that take a value, in any control command. The client must know
/// them to skip their values while it looks for -t.
const VALUED: &str = "tncFeuSE";

pub const COMMANDS: &[&str] = &[
    "new-window", "neww", "split-window", "splitw", "send-keys", "send", "capture-pane", "capturep",
    "list-panes", "lsp", "list-windows", "lsw", "display-message", "display", "kill-pane", "killp",
    "kill-window", "killw", "select-pane", "selectp", "select-window", "selectw", "rename-window",
    "renamew", "respawn-pane", "respawnp",
];

/// Flags that take a value, for one command. (capture-pane -e is a switch.)
fn valued(cmd: &str) -> &'static str {
    if matches!(cmd, "capture-pane" | "capturep") { "tSE" } else { VALUED }
}

/// Take the -t value out of the leading flags. Returns (args without it, value).
fn take_target(args: &[String], valued: &str) -> (Vec<String>, Option<String>) {
    let mut out = Vec::new();
    let mut target = None;
    let mut i = 0;
    while i < args.len() {
        let w = &args[i];
        if w == "--" || !w.starts_with('-') || w.len() < 2 {
            break;
        }
        let chars: Vec<char> = w[1..].chars().collect();
        let mut keep = String::from("-");
        let mut j = 0;
        let mut value_next = None;
        while j < chars.len() {
            let c = chars[j];
            if valued.contains(c) {
                let tail: String = chars[j + 1..].iter().collect();
                if c == 't' {
                    if tail.is_empty() {
                        i += 1;
                        target = args.get(i).cloned();
                    } else {
                        target = Some(tail);
                    }
                } else {
                    keep.push(c);
                    if tail.is_empty() {
                        i += 1;
                        value_next = args.get(i).cloned();
                    } else {
                        keep.push_str(&tail);
                    }
                }
                break;
            }
            keep.push(c);
            j += 1;
        }
        if keep.len() > 1 {
            out.push(keep);
        }
        out.extend(value_next);
        i += 1;
    }
    out.extend(args[i..].iter().cloned());
    (out, target)
}

/// The session this process runs inside, from $WMUX (the socket path).
fn own_session() -> Option<String> {
    let p = std::env::var_os("WMUX")?;
    std::path::Path::new(&p).file_stem().map(|s| s.to_string_lossy().into_owned())
}

/// Split a full target into (session, in-session target).
fn split_target(t: &str) -> (Option<String>, String) {
    if let Some((s, rest)) = t.split_once(':') {
        return ((!s.is_empty()).then(|| s.to_string()), rest.to_string());
    }
    if !t.starts_with('%') && session::sessions().iter().any(|s| s == t) {
        return (Some(t.to_string()), String::new());
    }
    (None, t.to_string())
}

/// Send one control command to one session. Ok(Ok(text)) = done,
/// Ok(Err(msg)) = the server refused it, Err = no connection.
fn send(name: &str, args: &[String]) -> Result<std::result::Result<String, String>> {
    let mut s = session::connect(name).map_err(|_| anyhow!("can't find session: {name}"))?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    proto::send(&mut s, proto::CMD, args.join("\0").as_bytes())?;
    loop {
        let (t, p) = proto::recv(&mut s)?;
        if t == proto::REPLY && !p.is_empty() {
            let text = String::from_utf8_lossy(&p[1..]).into_owned();
            return Ok(if p[0] == 0 { Ok(text) } else { Err(text) });
        }
    }
}

/// Run a command for a target. Returns (session used, reply text).
fn run_for(cmd: &str, args: &[String]) -> Result<(String, String)> {
    let (mut args, target) = take_target(args, valued(cmd));
    let (sess, rest) = target.as_deref().map(split_target).unwrap_or((None, String::new()));
    if !rest.is_empty() {
        args.splice(0..0, ["-t".to_string(), rest.clone()]);
    }
    args.insert(0, cmd.to_string());

    let all = session::sessions();
    let candidates: Vec<String> = match sess {
        Some(s) => vec![s],
        None => {
            let first = own_session().filter(|s| all.contains(s)).or_else(|| all.last().cloned());
            let mut v: Vec<String> = first.into_iter().collect();
            if rest.starts_with('%') {
                let others: Vec<String> = all.iter().filter(|s| !v.contains(s)).cloned().collect();
                v.extend(others);
            }
            v
        }
    };
    if candidates.is_empty() {
        bail!("no sessions");
    }
    let mut last_err = String::new();
    for s in &candidates {
        match send(s, &args)? {
            Ok(text) => return Ok((s.clone(), text)),
            // A bare %id may live in another session: try the next one.
            Err(e) if rest.starts_with('%') && (e.starts_with("can't find pane") || e.ends_with("has exited")) => {
                last_err = e
            }
            Err(e) => bail!("{e}"),
        }
    }
    bail!("{last_err}")
}

/// `wmux <control command> ...`
pub fn run(cmd: &str, args: &[String]) -> Result<()> {
    // list-panes -a: every pane of every session.
    if matches!(cmd, "list-panes" | "lsp") && args.iter().any(|a| a == "-a") {
        let args: Vec<String> = args.iter().map(|a| if a == "-a" { "-s".into() } else { a.clone() }).collect();
        for s in session::sessions() {
            let mut full = vec!["-t".to_string(), format!("{s}:")];
            full.extend(args.iter().cloned());
            let (_, text) = run_for(cmd, &full)?;
            if !text.is_empty() {
                println!("{text}");
            }
        }
        return Ok(());
    }
    let (_, text) = run_for(cmd, args)?;
    if !text.is_empty() {
        println!("{text}");
    }
    Ok(())
}

/// `wmux wait [-t target] [--exit] [--idle MS] [--text STR] [--timeout SEC]`
///
/// Wait until the pane's program exits (default), or the pane has had no
/// output for MS milliseconds, or STR shows in the last 200 lines. Prints the
/// exit status for --exit. Exit code 0 = done, 124 = timed out.
pub fn wait(args: &[String]) -> Result<()> {
    let (mut target, mut idle, mut text, mut timeout, mut exit) = (String::new(), None, None, None, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or_else(|| anyhow!("{a} needs a value"));
        match a.as_str() {
            "-t" => target = val()?,
            "--exit" => exit = true,
            "--idle" => idle = Some(val()?.parse::<u128>().map_err(|_| anyhow!("--idle needs milliseconds"))?),
            "--text" => text = Some(val()?),
            "--timeout" => timeout = Some(val()?.parse::<f64>().map_err(|_| anyhow!("--timeout needs seconds"))?),
            other => bail!("unknown option for wait: {other}"),
        }
    }
    if idle.is_none() && text.is_none() {
        exit = true;
    }
    let deadline = timeout.map(|s| Instant::now() + Duration::from_secs_f64(s));
    let mut pinned: Option<String> = None; // session:%id, once found
    loop {
        let t = pinned.clone().unwrap_or_else(|| target.clone());
        let mut q = vec!["-p".to_string()];
        if !t.is_empty() {
            q.splice(0..0, ["-t".to_string(), t.clone()]);
        }
        q.push("#{session_name}:#{pane_id}\t#{pane_dead}\t#{pane_dead_status}\t#{pane_idle_ms}".into());
        let info = match run_for("display-message", &q) {
            Ok((_, line)) => line,
            Err(e) if e.to_string().ends_with("has exited") => {
                // The pane closed and did not remain (no -R), so there is no status.
                if exit {
                    println!("exited");
                    return Ok(());
                }
                return Err(e);
            }
            Err(e) => return Err(e),
        };
        let f: Vec<&str> = info.split('\t').collect();
        let [id, dead, status, idle_ms] = f[..] else { bail!("bad reply: {info}") };
        pinned.get_or_insert_with(|| id.to_string());
        if exit && dead == "1" {
            println!("{status}");
            return Ok(());
        }
        if let Some(ms) = idle
            && idle_ms.parse::<u128>().unwrap_or(0) >= ms
        {
            return Ok(());
        }
        if let Some(s) = &text {
            let (_, screen) = run_for("capture-pane", &["-t".into(), id.into(), "-S".into(), "-200".into()])?;
            if screen.contains(s.as_str()) {
                return Ok(());
            }
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            eprintln!("wmux: wait timed out");
            std::process::exit(124);
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn target_is_taken_from_flags_only() {
        let (a, t) = take_target(&s(&["-dP", "-t", "work:%3", "-S", "-10", "echo", "-t", "x"]), VALUED);
        assert_eq!(t.as_deref(), Some("work:%3"));
        assert_eq!(a, s(&["-dP", "-S", "-10", "echo", "-t", "x"]));
        let (a, t) = take_target(&s(&["-ht1.2", "cmd"]), VALUED);
        assert_eq!(t.as_deref(), Some("1.2"));
        assert_eq!(a, s(&["-h", "cmd"]));
        let (_, t) = take_target(&s(&["--", "-t", "x"]), VALUED);
        assert_eq!(t, None);
        let (a, t) = take_target(&s(&["-pe", "-t", "%1"]), valued("capture-pane"));
        assert_eq!((a, t.as_deref()), (s(&["-pe"]), Some("%1")));
    }

    #[test]
    fn targets() {
        assert_eq!(split_target("a:1.2"), (Some("a".into()), "1.2".into()));
        assert_eq!(split_target(":%4"), (None, "%4".into()));
        assert_eq!(split_target("%4"), (None, "%4".into()));
    }
}
