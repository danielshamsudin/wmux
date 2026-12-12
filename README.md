<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-on-dark.svg">
    <img src="assets/logo-on-light.svg" width="128" height="128" alt="wmux logo: a window split into panes, with a prompt">
  </picture>
</p>

# wmux

A small tmux-style terminal multiplexer for Windows, built on ConPTY.
Programs and AI coding agents can drive it too: see
[Control commands](#control-commands-scripts-and-agents) and
[Use with AI agents](#use-with-ai-agents).

## Install

Download from the [latest release](https://github.com/danielshamsudin/wmux/releases/latest):

- `wmux-<version>-windows-x64.zip`: `wmux.exe`, this README, and the agent
  skill (`skills/wmux/SKILL.md`).
- `wmux-<version>-x86_64-pc-windows-msvc.exe`: the program only.

Each file has a `.sha256` file. Check a download in PowerShell with
`Get-FileHash <file>`. Rename the exe to `wmux.exe` and put it in a folder on
your `PATH`, for example `%USERPROFILE%\.local\bin`.

## Build and run

```
cargo build --release
cargo install --path .                 # put wmux.exe in ~/.cargo/bin (on PATH)

wmux                                   # new session (named 0, 1, ...) and attach
wmux new -s work                       # new session called "work"
wmux new -s logs -d pwsh -NoLogo       # start detached, with a specific command
wmux ls                                # list sessions
wmux attach -t work                    # attach (aliases: a, at; no -t = newest)
wmux kill-session -t work
wmux kill-server                       # stop all sessions
```

Set `WMUX_SHELL` to change the default shell (default: pwsh, else powershell, else cmd).
Set `WMUX_LOG=<file>` for a debug trace from client and server.
Run `wmux kill-server` before you rebuild: a running server locks `wmux.exe`.

## Config file

wmux reads a tmux.conf-style file at `%WMUX_CONFIG%`, else `%USERPROFILE%\.wmux.conf`,
once when a session's server starts. One command per line; `#` starts a comment.
A full, commented sample is in [`wmux.conf.sample`](wmux.conf.sample).

```
set prefix C-a              # prefix key (default C-b); C-a, M-x, a bare char
set repeat-time 300         # ms an arrow repeat stays live after the prefix
set history-limit 50000     # scrollback lines per pane
set default-shell pwsh -NoLogo
set mouse on                # click panes, wheel-scroll, drag-select (default off)
set theme nord              # a named colour theme (see below)
set status-bg 4             # or set colours yourself; overrides a theme line
set status-fg 7
bind | split-window -h      # rebind a prefix key to an action
bind _ split-window -v
unbind '"'
```

Bindable actions: `split-window -h|-v` (or `split-h`/`split-v`), `next-pane`,
`last-pane`, `kill-pane`, `kill-window`, `new-window`, `next-window`,
`previous-window`, `last-window`, `select-window N`, `zoom`, `copy-mode`,
`paste`, `rename-window`, `detach`, `choose-session`, `list-keys`.

### Themes

`set theme <name>` applies a colour scheme in one line. Built-in themes:
`default`, `nord`, `gruvbox`, `dracula`, `catppuccin`, `solarized`,
`tokyonight`. Set individual colours after a theme line to override just those
(`status-fg/bg`, `message-fg/bg`, `window-status-current-style`, and the pane
border via `status-style`-less knobs). A colour is a palette index `0-255`, a
`colourN` name, a `#rrggbb` hex value (quote a bare one, `"#1a1b26"`, so its `#`
is not read as a comment), or a basic name (`black red green yellow blue
magenta cyan white`).

wmux can't run tmux plugins (no plugin runtime), but a **theme** plugin maps to
the matching built-in theme, so `set -g @plugin 'catppuccin/tmux'` or
`set -g @wmux_theme dracula` just set the theme. Non-theme plugins are ignored.

### Using an existing `.tmux.conf`

Point `WMUX_CONFIG` at your `~/.tmux.conf` and it mostly works as a drop-in.
wmux applies what it understands — `prefix`, `mouse`, `history-limit`,
`repeat-time`, `status-style`/`message-style` (the `fg=`/`bg=` parts), theme
plugins, and the bindable actions above (including `bind` with `-r`, and
`unbind -a`) — and silently ignores the rest: `mode-keys`, `status-left`,
non-theme plugins, `source-file`, `run-shell`, directional `resize-pane` binds,
non-prefix key tables (`-n`, `-T`), and any option or command it does not
recognise. `set-option`/`setw` and a leading `-g`/`-a` are accepted. Only a
malformed value for a setting wmux *does* support (a bad key, number, or
colour) is reported, in the status bar; the rest of the file still applies.

## How sessions work

`wmux new` starts `wmux __server <name>` as a background process with no console
(`DETACHED_PROCESS`), so it lives on when you close the terminal. The server owns
the shells and listens on an AF_UNIX socket in `%LOCALAPPDATA%\wmux\<name>.sock`
(the same idea as tmux's `/tmp/tmux-UID/`). The client sends keys and resizes and
writes the frames it gets back. With more than one client, the session takes the
size of the client that typed last (tmux `window-size latest`).

## Control commands (scripts and agents)

A program can drive a session with no terminal: start programs in panes, type
into them, read their screens, and wait for them. A person can attach to the
same session and watch. The commands follow tmux.

```sh
wmux new -s work -d                                  # a session in the background
P=$(wmux split-window -t work: -h -d -P -R -c C:\src\app -- claude)
wmux wait -t $P --idle 2000 --timeout 60             # wait until it is quiet
wmux send-keys -t $P -p "Fix the failing test in src/lib.rs"
wmux send-keys -t $P Enter
wmux capture-pane -t $P -S -200                      # read the last 200 lines
wmux list-panes -a -F '#{session_name}:#{pane_id} #{pane_dead} #{pane_idle_ms}'
wmux kill-pane -t $P
```

**Targets** (`-t`): `session:window.pane`, `session:%id`, or a part of one.
Without a session, wmux uses the session it runs inside (`$WMUX`), else the
newest session; a bare `%id` is looked up in every session. Pane ids (`%N`) do
not change while the pane lives. Windows count from 0; panes count in layout order.

| Command | Does |
|---|---|
| `new-window [-t sess] [-d] [-P] [-F fmt] [-n name] [-c dir] [-e K=V] [-u NAME] [-R] [cmd...]` | new window running `cmd` |
| `split-window [-t pane] [-h\|-v] [-d] [-P] [-F fmt] [-c dir] [-e K=V] [-u NAME] [-R] [cmd...]` | split a pane (`-h` side by side) |
| `send-keys [-t pane] [-l] [-p] key...` | type keys: `Enter Escape Tab BSpace Space Up Down Left Right Home End PageUp PageDown DC IC F1..F24`, with `C-` `M-` `S-`; other words are text. `-l`: all text. `-p`: one paste (bracketed when the program asks) |
| `capture-pane [-t pane] [-p] [-S n] [-E n] [-J] [-e]` | print the screen. `-S -200`: from 200 lines of history; `-S -`: all of it. `-J`: join wrapped lines. `-e`: keep colours |
| `list-panes [-t window] [-s] [-a] [-F fmt]` | panes of a window, the session (`-s`) or all sessions (`-a`) |
| `list-windows [-t sess] [-F fmt]` | windows |
| `display-message [-t pane] -p fmt` | print a format for one pane |
| `kill-pane`, `kill-window`, `select-pane`, `select-window`, `rename-window` | as in tmux |
| `respawn-pane [-k] [-t pane] [-c dir] [-e K=V] [-u NAME] [cmd...]` | start the program again in a dead pane (`-k`: also a live one) |
| `wait [-t pane] [--exit] [--idle MS] [--text STR] [--timeout SEC]` | wait for exit (prints the status), quiet output, or text. Exit code 124 on time-out |

`-d`: do not move the focus. `-P`: print the new pane as `session:%id`.
`-e K=V` sets a variable for the new program; `-u NAME` removes one. A pane
gets the environment of the program that started the session's server, so
when that is an agent, use `-u` to keep the agent's own variables (for example
`CLAUDECODE` and `CLAUDE_CODE_SESSION_ID`) out of the agents you start.
`-R`: keep the pane after its program exits, so you can read its last screen
and exit status (`#{pane_dead}`, `#{pane_dead_status}`); the status bar says so.

**Formats** (`-F`, `display-message`): `#{session_name} #{window_index}
#{window_name} #{window_active} #{window_panes} #{pane_id} #{pane_index}
#{pane_active} #{pane_pid} #{pane_dead} #{pane_dead_status}
#{pane_current_command} #{pane_start_command} #{pane_title} #{pane_width}
#{pane_height} #{pane_idle_ms} #{pane_age_ms} #{alternate_on} #{history_size}
#{cursor_x} #{cursor_y}`. `\t` is a tab.

Notes:
- From Git Bash, set `MSYS2_ARG_CONV_EXCL='*'`, or Git Bash changes arguments
  such as `cmd.exe /c` into paths (`C:/`).
- Some full-screen programs read fast typed text as a paste. Send the text and
  the `Enter` key in two `send-keys` calls, or use `-p` for the text.

## Use with AI agents

wmux comes with an agent skill, [`skills/wmux/SKILL.md`](skills/wmux/SKILL.md).
It teaches a coding agent to be an **orchestrator**: to start other agents
(workers) in panes, give them tasks, wait for them, read and check their
results, and close them. The file uses the common `SKILL.md` format (a
`name` and a `description`, then instructions).

**Claude Code**: install the plugin from this repo:

```
/plugin install wmux --marketplace danielshamsudin/wmux
```

On Claude Code before 2.1.275, use two steps:
`/plugin marketplace add danielshamsudin/wmux`, then `/plugin install wmux@wmux`.

Or copy the folder: `skills\wmux` to `%USERPROFILE%\.claude\skills\wmux`.

**Codex CLI**: copy `skills\wmux` to `%USERPROFILE%\.codex\skills\wmux`.

**Other agents**: put `skills/wmux/SKILL.md` where your agent reads skills. If
your agent has no skills, add the file's text to its instructions file (for
example `AGENTS.md`).

Then, in a terminal:

```
wmux new -s work
claude                 # or codex, or another agent
```

and ask, for example: *"Start two workers in wmux: one writes tests for
src/parser.rs, one updates the README. Report back when both are done."*
You see each worker in its own pane, and you can type into any pane yourself.

The orchestrator's own session variables (for example `CLAUDECODE` and
`CLAUDE_*`) must not reach the workers. When you start wmux from a normal
terminal, as above, they do not. When an agent starts the wmux server itself,
the skill tells it to remove them.

## Keys (prefix = Ctrl-b, same as tmux defaults)

| Key | Action |
|---|---|
| `%` or `\|` | split left/right |
| `"` or `-` | split top/bottom |
| arrows | move to the pane in that direction (repeatable for 500 ms) |
| Ctrl+arrows | resize pane (repeatable) |
| `o` / `;` | next pane / last pane |
| `z` | zoom pane |
| `x` | kill pane |
| `c` | new window |
| `n` / `p` / `l` / `0-9` | next / previous / last / numbered window |
| `,` | rename window |
| `&` | kill window |
| `[` or PgUp | copy mode (see below) |
| `]` | paste the last copied text |
| `s` | choose another session to attach to |
| Ctrl-b | send a literal Ctrl-b |
| `d` | detach |
| `?` | key help in the status bar |

The session ends when its last shell exits.

### Mouse (`set mouse on`)

Off by default, so the terminal's own selection keeps working. With it on:
click a pane to focus it, wheel up to enter copy mode and scroll, and drag to
select then release to copy.

### Choose a session (`Ctrl-b s`)

Lists the live sessions; arrows or `j`/`k` move, Enter attaches the client to
the chosen one, `q`/Esc cancels. The session you leave keeps running.

### Copy mode (`Ctrl-b [`)

Move a cursor through the pane and its scrollback, select text, and copy it.

| Key | Action |
|---|---|
| arrows / `h` `j` `k` `l` | move the cursor (scrolls the view at the edge) |
| `0` / `$` / Home / End | start / end of line |
| `g` / `G` | oldest line / live view |
| PgUp `b` / PgDn `f` / Ctrl-u / Ctrl-d | page / half-page |
| `Space` or `v` | start or clear a selection |
| `y` or Enter | copy (selection, or the cursor line) and leave |
| `q` or Esc | leave |

A copy goes to the Windows clipboard and to an internal buffer that `Ctrl-b ]`
pastes. Paste from another program uses the terminal's own paste (bracketed
paste is passed through).

## Layout

| File | Job |
|---|---|
| `src/main.rs` | CLI: new, attach, ls, kill-session, kill-server, control commands |
| `src/control.rs` | client side of control commands: targets, session lookup, `wait` |
| `src/server/ctl.rs` | server side of control commands: flags, targets, formats, capture |
| `src/session.rs` | socket paths, session list, stale socket cleanup, start server |
| `src/proto.rs` | wire format `[tag][len][payload]`, key serialization |
| `src/client.rs` | raw mode; keys/mouse -> socket; frames -> stdout; reconnect loop for session switching |
| `src/server.rs` | event loop, prefix state machine, windows, borders, status bar, clients, copy mode, mouse, chooser |
| `src/conpty.rs` | ConPTY: pipes, CreatePseudoConsole (flags 0), CreateProcessW |
| `src/pane.rs` | one shell: ConPTY + vt100 emulator + reader/waiter threads, answers DSR/DA |
| `src/layout.rs` | binary split tree, rectangle math |
| `src/keys.rs` | key events -> VT input bytes |
| `src/render.rs` | cell grid, per-client diff against the last frame |
| `src/clip.rs` | write text to the Windows clipboard (CF_UNICODETEXT) |
| `src/config.rs` | parse `~/.wmux.conf`: prefix, options, colours, key bindings |
| `examples/drive.rs` | end-to-end test: runs clients in pseudo consoles, types keys, checks screens |
| `skills/wmux/SKILL.md` | agent skill: orchestrate workers in wmux panes |
| `.claude-plugin/` | Claude Code plugin and marketplace manifests (they install the skill) |
| `assets/` | logo (SVG and PNG for light and dark backgrounds), app icon, `wmux.ico` |
| `build.rs` | puts the icon and version information into `wmux.exe` |

## Not built yet

- Copy-mode block selection, searching the scrollback.
- Resizing panes or switching the active pane by mouse drag.
- Session persistence across a reboot.

## License

MIT. See [LICENSE](LICENSE). You can use, copy, change, fork and sell this
code; keep the copyright and license notice in copies.
