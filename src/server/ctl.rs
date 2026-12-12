//! Control commands: tmux-style commands that a program (a script, an agent)
//! sends over the session socket to drive the session without a terminal.
//!
//! The client sends CMD with the arguments; the server runs the command on its
//! main thread and answers REPLY. Targets (`-t`) inside a session:
//!
//!   (none)   the active pane of the active window
//!   %N       pane id N (stable for the life of the pane)
//!   W        window W (index, or name), its active pane
//!   W.P      pane index P of window W        .P   pane P of the active window

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{cmd_name, App, Spawn};
use crate::keys;
use crate::layout::Axis;

type R<T> = std::result::Result<T, String>;

/// Parsed flags: `-x` switches, `-x value` options, then the rest.
struct Args {
    flags: Vec<char>,
    opts: Vec<(char, String)>,
    rest: Vec<String>,
}

impl Args {
    /// `switches` take no value, `valued` take one. Parsing stops at the
    /// first word that is not a flag, or after `--`.
    fn parse(args: &[String], switches: &str, valued: &str) -> R<Args> {
        let mut a = Args { flags: vec![], opts: vec![], rest: vec![] };
        let mut i = 0;
        while i < args.len() {
            let w = &args[i];
            if w == "--" {
                i += 1;
                break;
            }
            if !w.starts_with('-') || w.len() < 2 || w.starts_with("--") {
                break;
            }
            let chars: Vec<char> = w[1..].chars().collect();
            let mut j = 0;
            while j < chars.len() {
                let c = chars[j];
                if switches.contains(c) {
                    a.flags.push(c);
                    j += 1;
                } else if valued.contains(c) {
                    let tail: String = chars[j + 1..].iter().collect();
                    let v = if !tail.is_empty() {
                        tail
                    } else {
                        i += 1;
                        args.get(i).cloned().ok_or(format!("-{c} needs a value"))?
                    };
                    a.opts.push((c, v));
                    break;
                } else {
                    return Err(format!("unknown flag: -{c}"));
                }
            }
            i += 1;
        }
        a.rest = args[i..].to_vec();
        Ok(a)
    }
    fn has(&self, c: char) -> bool {
        self.flags.contains(&c)
    }
    fn get(&self, c: char) -> Option<&str> {
        self.opts.iter().rev().find(|(k, _)| *k == c).map(|(_, v)| v.as_str())
    }
    fn all(&self, c: char) -> impl Iterator<Item = &str> {
        self.opts.iter().filter(move |(k, _)| *k == c).map(|(_, v)| v.as_str())
    }
}

/// One tmux key name ("Enter", "C-c", "M-Left", "F5") as a key event.
fn key_name(name: &str) -> Option<KeyEvent> {
    let mut mods = KeyModifiers::NONE;
    let mut rest = name;
    loop {
        let m = match rest.get(..2) {
            Some("C-") | Some("c-") => KeyModifiers::CONTROL,
            Some("M-") | Some("m-") => KeyModifiers::ALT,
            Some("S-") | Some("s-") => KeyModifiers::SHIFT,
            _ => break,
        };
        if rest.len() <= 2 {
            break; // "C-" alone, or "M-" alone
        }
        mods |= m;
        rest = &rest[2..];
    }
    let code = match rest.to_ascii_lowercase().as_str() {
        "enter" => KeyCode::Enter,
        "escape" | "esc" => KeyCode::Esc,
        "tab" => KeyCode::Tab,
        "btab" => KeyCode::BackTab,
        "bspace" | "backspace" => KeyCode::Backspace,
        "space" => KeyCode::Char(' '),
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" | "ppage" | "pgup" => KeyCode::PageUp,
        "pagedown" | "npage" | "pgdn" => KeyCode::PageDown,
        "dc" | "delete" => KeyCode::Delete,
        "ic" | "insert" => KeyCode::Insert,
        f if f.len() >= 2 && f.starts_with('f') && f[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) => {
            KeyCode::F(f[1..].parse().unwrap())
        }
        _ => {
            // A single character with modifiers, e.g. "C-c". A bare word that
            // is not a key name is not a key: the caller sends it as text.
            let mut it = rest.chars();
            match (it.next(), it.next()) {
                (Some(c), None) if !mods.is_empty() => KeyCode::Char(c),
                _ => return None,
            }
        }
    };
    Some(KeyEvent::new(code, mods))
}

/// Expand `#{name}` in a format string with `var`.
fn expand(fmt: &str, var: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = fmt;
    while let Some(i) = rest.find("#{") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        match after.find('}') {
            Some(j) => {
                out.push_str(&var(&after[..j]).unwrap_or_default());
                rest = &after[j + 1..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out.replace("\\t", "\t")
}

const PANE_FMT: &str = "#{session_name}:#{window_index}.#{pane_index}: #{pane_id} #{pane_current_command} \
[#{pane_width}x#{pane_height}]#{?dead}#{?active}";
const WINDOW_FMT: &str = "#{window_index}: #{window_name} (#{window_panes} panes) [#{window_width}x#{window_height}]#{?wactive}";

impl App {
    /// Run one control command. Ok = text to print, Err = error message.
    pub(super) fn control(&mut self, args: &[String]) -> R<String> {
        let Some((cmd, rest)) = args.split_first() else { return Err("no command".into()) };
        let r = match cmd.as_str() {
            "new-window" | "neww" => self.c_new_window(rest),
            "split-window" | "splitw" => self.c_split(rest),
            "send-keys" | "send" => self.c_send_keys(rest),
            "capture-pane" | "capturep" => self.c_capture(rest),
            "list-panes" | "lsp" => self.c_list_panes(rest),
            "list-windows" | "lsw" => self.c_list_windows(rest),
            "display-message" | "display" => self.c_display(rest),
            "kill-pane" | "killp" => self.c_kill_pane(rest),
            "kill-window" | "killw" => self.c_kill_window(rest),
            "select-pane" | "selectp" => self.c_select_pane(rest),
            "select-window" | "selectw" => self.c_select_window(rest),
            "rename-window" | "renamew" => self.c_rename_window(rest),
            "respawn-pane" | "respawnp" => self.c_respawn(rest),
            other => Err(format!("unknown command: {other}")),
        };
        self.dirty = true;
        r
    }

    // ---- targets -------------------------------------------------------

    /// Pane ids of window `wi` in layout order (the order of pane indexes).
    fn pane_ids(&self, wi: usize) -> Vec<usize> {
        let (p, _) = self.window_layout(&self.windows[wi]);
        p.into_iter().map(|(id, _)| id).collect()
    }

    fn find_window(&self, w: &str) -> R<usize> {
        if w.is_empty() {
            return Ok(self.active);
        }
        if let Ok(i) = w.parse::<usize>() {
            return if i < self.windows.len() { Ok(i) } else { Err(format!("can't find window: {w}")) };
        }
        self.windows.iter().position(|x| x.name == w).ok_or(format!("can't find window: {w}"))
    }

    /// Resolve a target to (window index, pane id).
    fn resolve(&self, t: Option<&str>) -> R<(usize, usize)> {
        let t = t.unwrap_or("");
        if let Some(n) = t.strip_prefix('%') {
            let id: usize = n.parse().map_err(|_| format!("can't find pane: {t}"))?;
            return match self.windows.iter().position(|w| w.root.contains(id)) {
                Some(wi) => Ok((wi, id)),
                // Ids only go up, so a lower id was a pane that closed.
                None if id >= 1 && id <= self.next_id => Err(format!("pane {t} has exited")),
                None => Err(format!("can't find pane: {t}")),
            };
        }
        let (w, p) = t.split_once('.').unwrap_or((t, ""));
        let wi = self.find_window(w)?;
        if p.is_empty() {
            return Ok((wi, self.windows[wi].active));
        }
        let ids = self.pane_ids(wi);
        let i: usize = p.parse().map_err(|_| format!("can't find pane: {t}"))?;
        ids.get(i).map(|&id| (wi, id)).ok_or(format!("can't find pane: {t}"))
    }

    // ---- formats -------------------------------------------------------

    fn pane_var(&self, wi: usize, id: usize, name: &str) -> Option<String> {
        let win = &self.windows[wi];
        let pane = self.panes.get(&id)?;
        let flag = |b: bool| if b { "1" } else { "0" }.to_string();
        let parser = || pane.parser.lock().unwrap();
        Some(match name {
            "pane_id" => format!("%{id}"),
            "pane_index" => self.pane_ids(wi).iter().position(|&x| x == id)?.to_string(),
            "pane_active" => flag(win.active == id),
            "pane_pid" => pane.pid.to_string(),
            "pane_dead" => flag(pane.dead.is_some()),
            "pane_dead_status" => pane.dead.map(|c| c.to_string()).unwrap_or_default(),
            "pane_current_command" => cmd_name(&pane.cmd),
            "pane_start_command" => pane.cmd.join(" "),
            "pane_title" => parser().callbacks().title.clone(),
            "pane_width" => pane.rect.w.to_string(),
            "pane_height" => pane.rect.h.to_string(),
            "pane_idle_ms" => pane.last_output.elapsed().as_millis().to_string(),
            "pane_age_ms" => pane.started.elapsed().as_millis().to_string(),
            "alternate_on" => flag(parser().screen().alternate_screen()),
            "history_size" => parser().screen().scrollback_len().to_string(),
            "cursor_x" => parser().screen().cursor_position().1.to_string(),
            "cursor_y" => parser().screen().cursor_position().0.to_string(),
            "?dead" => pane.dead.map(|c| format!(" (dead, status {c})")).unwrap_or_default(),
            "?active" => if win.active == id && wi == self.active { " (active)".into() } else { String::new() },
            _ => return self.window_var(wi, name),
        })
    }

    fn window_var(&self, wi: usize, name: &str) -> Option<String> {
        let win = &self.windows[wi];
        let area = self.area();
        Some(match name {
            "session_name" => self.name.clone(),
            "window_index" => wi.to_string(),
            "window_name" => win.name.clone(),
            "window_active" => if wi == self.active { "1" } else { "0" }.into(),
            "window_panes" => self.pane_ids(wi).len().to_string(),
            "window_width" => area.w.to_string(),
            "window_height" => area.h.to_string(),
            "window_zoomed_flag" => if win.zoomed { "1" } else { "0" }.into(),
            "?wactive" => if wi == self.active { " (active)" } else { "" }.into(),
            _ => return None,
        })
    }

    // ---- commands ------------------------------------------------------

    /// Shared parts of new-window / split-window / respawn-pane:
    /// -c dir, -e K=V, -u NAME, -R, command.
    fn spawn_spec(&self, a: &Args) -> R<Spawn> {
        let mut sp = Spawn { remain: a.has('R'), ..Default::default() };
        if let Some(dir) = a.get('c') {
            if !std::path::Path::new(dir).is_dir() {
                return Err(format!("no such directory: {dir}"));
            }
            sp.opts.cwd = Some(dir.to_string());
        }
        for kv in a.all('e') {
            let (k, v) = kv.split_once('=').ok_or(format!("-e needs NAME=VALUE: {kv}"))?;
            sp.opts.env.push((k.to_string(), v.to_string()));
        }
        sp.opts.unset.extend(a.all('u').map(String::from));
        if !a.rest.is_empty() {
            sp.cmd = Some(a.rest.clone());
        }
        Ok(sp)
    }

    fn print_new(&self, a: &Args, id: usize) -> String {
        if !a.has('P') {
            return String::new();
        }
        let fmt = a.get('F').unwrap_or("#{session_name}:#{pane_id}");
        let wi = self.windows.iter().position(|w| w.root.contains(id)).unwrap_or(self.active);
        expand(fmt, |n| self.pane_var(wi, id, n))
    }

    fn c_new_window(&mut self, args: &[String]) -> R<String> {
        let a = Args::parse(args, "dPR", "tncFeu")?;
        let sp = self.spawn_spec(&a)?;
        let id = self.new_window_with(sp, a.get('n').map(String::from), !a.has('d')).map_err(|e| e.to_string())?;
        Ok(self.print_new(&a, id))
    }

    fn c_split(&mut self, args: &[String]) -> R<String> {
        let a = Args::parse(args, "hvdPR", "tcFeu")?;
        let (wi, target) = self.resolve(a.get('t'))?;
        let axis = if a.has('h') { Axis::Horizontal } else { Axis::Vertical };
        let sp = self.spawn_spec(&a)?;
        let id = self.split_at(wi, target, axis, sp, !a.has('d')).map_err(|e| e.to_string())?;
        if !a.has('d') {
            self.select_window(wi);
        }
        Ok(self.print_new(&a, id))
    }

    /// send-keys [-l] [-p] [-t pane] key...
    ///   -l  every argument is literal text (no key names)
    ///   -p  send the text as one paste (bracketed if the program asked for it)
    /// Without -l, words like Enter, C-c, Up are keys; other words are text.
    /// Arguments are sent one after another with nothing between them.
    fn c_send_keys(&mut self, args: &[String]) -> R<String> {
        let a = Args::parse(args, "lp", "t")?;
        let (_, id) = self.resolve(a.get('t'))?;
        let pane = self.panes.get(&id).ok_or("can't find pane")?;
        if pane.dead.is_some() {
            return Err(format!("pane %{id} is dead"));
        }
        let (app_cursor, bracketed) = {
            let p = pane.parser.lock().unwrap();
            (p.screen().application_cursor(), p.screen().bracketed_paste())
        };
        if a.has('p') {
            let text = a.rest.concat();
            if bracketed {
                pane.write(format!("\x1b[200~{text}\x1b[201~").as_bytes());
            } else {
                pane.write(text.as_bytes());
            }
            return Ok(String::new());
        }
        let mut out = Vec::new();
        for w in &a.rest {
            match (a.has('l'), key_name(w)) {
                (false, Some(k)) => out.extend(keys::encode(k, app_cursor).unwrap_or_default()),
                _ => out.extend(w.as_bytes()),
            }
        }
        pane.write(&out);
        Ok(String::new())
    }

    /// capture-pane [-t pane] [-S start] [-E end] [-J] [-p]
    /// Lines: 0 = top of the visible screen, negative = history, "-" = the
    /// first line of history (for -S) or the last line of the screen (for -E).
    /// Default: the visible screen. Trailing blank lines are left out.
    fn c_capture(&mut self, args: &[String]) -> R<String> {
        let a = Args::parse(args, "pJe", "tSE")?;
        let (_, id) = self.resolve(a.get('t'))?;
        let pane = self.panes.get(&id).ok_or("can't find pane")?;
        let mut p = pane.parser.lock().unwrap();
        let saved = p.screen().scrollback();
        p.screen_mut().set_scrollback(usize::MAX);
        let sb = p.screen().scrollback(); // clamped: lines of history
        p.screen_mut().set_scrollback(0);
        let (rows, cols) = p.screen().size();
        let (rows, cols) = (rows.get() as usize, cols.get());
        let last = sb + rows - 1;
        let pos = |v: Option<&str>, dflt: usize, dash: usize| -> R<usize> {
            match v {
                None => Ok(dflt),
                Some("-") => Ok(dash),
                Some(n) => {
                    let n: isize = n.parse().map_err(|_| format!("bad line number: {n}"))?;
                    Ok((sb as isize + n).clamp(0, last as isize) as usize)
                }
            }
        };
        let start = pos(a.get('S'), sb, 0)?;
        let end = pos(a.get('E'), last, last)?;
        let mut lines: Vec<String> = Vec::new();
        let mut join = false;
        for line in start..=end.max(start) {
            let (scroll, row) = if line < sb { (sb - line, 0u16) } else { (0, (line - sb) as u16) };
            p.screen_mut().set_scrollback(scroll);
            let screen = p.screen();
            let mut text = if a.has('e') {
                screen.rows_formatted(0, cols).nth(row as usize)
            } else {
                screen.rows(0, cols).nth(row as usize)
            }
            .unwrap_or_default();
            let wrapped = a.has('J') && screen.row_wrapped(row);
            if !wrapped {
                text = text.trim_end().to_string();
            }
            match (join, lines.last_mut()) {
                (true, Some(prev)) => prev.push_str(&text),
                _ => lines.push(text),
            }
            join = wrapped;
        }
        p.screen_mut().set_scrollback(saved);
        while lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.pop();
        }
        Ok(lines.join("\n"))
    }

    /// list-panes [-s] [-t window] [-F format]   (-s: all windows)
    fn c_list_panes(&mut self, args: &[String]) -> R<String> {
        let a = Args::parse(args, "sa", "tF")?;
        let fmt = a.get('F').unwrap_or(PANE_FMT);
        let wins: Vec<usize> = if a.has('s') || a.has('a') {
            (0..self.windows.len()).collect()
        } else {
            vec![self.resolve(a.get('t'))?.0]
        };
        let mut out = Vec::new();
        for wi in wins {
            for id in self.pane_ids(wi) {
                out.push(expand(fmt, |n| self.pane_var(wi, id, n)));
            }
        }
        Ok(out.join("\n"))
    }

    fn c_list_windows(&mut self, args: &[String]) -> R<String> {
        let a = Args::parse(args, "a", "tF")?;
        let fmt = a.get('F').unwrap_or(WINDOW_FMT);
        let out: Vec<String> = (0..self.windows.len()).map(|wi| expand(fmt, |n| self.window_var(wi, n))).collect();
        Ok(out.join("\n"))
    }

    /// display-message [-p] [-t pane] format: print the format for a pane.
    /// Without -p, show the text in the status bar.
    fn c_display(&mut self, args: &[String]) -> R<String> {
        let a = Args::parse(args, "p", "t")?;
        let (wi, id) = self.resolve(a.get('t'))?;
        let text = expand(&a.rest.join(" "), |n| self.pane_var(wi, id, n));
        if a.has('p') {
            Ok(text)
        } else {
            self.msg(text);
            Ok(String::new())
        }
    }

    fn c_kill_pane(&mut self, args: &[String]) -> R<String> {
        let a = Args::parse(args, "", "t")?;
        let (_, id) = self.resolve(a.get('t'))?;
        self.remove_pane(id);
        Ok(String::new())
    }

    fn c_kill_window(&mut self, args: &[String]) -> R<String> {
        let a = Args::parse(args, "", "t")?;
        let (wi, _) = self.resolve(a.get('t'))?;
        for id in self.pane_ids(wi) {
            self.panes.remove(&id);
        }
        self.remove_window(wi);
        self.apply_layout();
        Ok(String::new())
    }

    fn c_select_pane(&mut self, args: &[String]) -> R<String> {
        let a = Args::parse(args, "", "t")?;
        let (wi, id) = self.resolve(a.get('t'))?;
        self.select_window(wi);
        self.focus(id);
        Ok(String::new())
    }

    fn c_select_window(&mut self, args: &[String]) -> R<String> {
        let a = Args::parse(args, "", "t")?;
        let (wi, _) = self.resolve(a.get('t'))?;
        self.select_window(wi);
        Ok(String::new())
    }

    fn c_rename_window(&mut self, args: &[String]) -> R<String> {
        let a = Args::parse(args, "", "t")?;
        let (wi, _) = self.resolve(a.get('t'))?;
        let name = a.rest.join(" ");
        if name.is_empty() {
            return Err("rename-window needs a name".into());
        }
        self.windows[wi].name = name;
        Ok(String::new())
    }

    /// respawn-pane [-k] [-t pane] [-c dir] [-e K=V] [-u NAME] [command...]
    /// Start the program again in a dead pane (-k: also if it still runs).
    fn c_respawn(&mut self, args: &[String]) -> R<String> {
        let a = Args::parse(args, "k", "tceu")?;
        let (_, id) = self.resolve(a.get('t'))?;
        let old = self.panes.get(&id).ok_or("can't find pane")?;
        if old.dead.is_none() && !a.has('k') {
            return Err(format!("pane %{id} still active (use -k)"));
        }
        let mut sp = self.spawn_spec(&a)?;
        let cmd = sp.cmd.take().unwrap_or_else(|| old.cmd.clone());
        let (rect, remain) = (old.rect, old.remain);
        self.panes.remove(&id); // Drop kills the old program
        let mut pane = crate::pane::Pane::spawn(id, &cmd, &sp.opts, rect, self.cfg.history, self.tx.clone())
            .map_err(|e| e.to_string())?;
        pane.remain = remain;
        self.panes.insert(id, pane);
        Ok(String::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn args() {
        let a = Args::parse(&s(&["-dP", "-t", "%3", "-eA=1", "-e", "B=2", "claude", "-p", "hi"]), "dP", "te").unwrap();
        assert!(a.has('d') && a.has('P'));
        assert_eq!(a.get('t'), Some("%3"));
        assert_eq!(a.all('e').collect::<Vec<_>>(), ["A=1", "B=2"]);
        assert_eq!(a.rest, s(&["claude", "-p", "hi"]));
        assert!(Args::parse(&s(&["-x"]), "d", "t").is_err());
        let a = Args::parse(&s(&["-t", "1", "--", "-l"]), "l", "t").unwrap();
        assert_eq!(a.rest, s(&["-l"]));
    }

    #[test]
    fn keys() {
        assert_eq!(key_name("Enter"), Some(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
        assert_eq!(key_name("C-c"), Some(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)));
        assert_eq!(key_name("C-M-Up"), Some(KeyEvent::new(KeyCode::Up, KeyModifiers::CONTROL | KeyModifiers::ALT)));
        assert_eq!(key_name("F12"), Some(KeyEvent::new(KeyCode::F(12), KeyModifiers::NONE)));
        assert_eq!(key_name("hello"), None);
        assert_eq!(key_name("c"), None);
        assert_eq!(key_name("C-"), None);
    }

    #[test]
    fn formats() {
        let v = |n: &str| match n {
            "a" => Some("1".to_string()),
            _ => None,
        };
        assert_eq!(expand("x#{a}y#{b}z", v), "x1yz");
        assert_eq!(expand("#{a}\\t#{a", v), "1\t#{a");
    }
}
