---
name: wmux
description: Orchestrate worker agents and programs in wmux, the tmux-style terminal multiplexer for Windows. Use when asked to start, run, or coordinate other coding agents (workers) in panes; to drive, read, or wait for a program in a wmux pane; or when $WMUX is set and the task needs work in parallel.
---

# Orchestrating with wmux

You are the **orchestrator**. Each **worker** (another coding agent such as `claude.exe` or `codex`, or any program) runs in its own wmux pane. You drive workers only through `wmux` commands in your shell. A person can attach to the session and watch every pane, so keep the session tidy.

`wmux help` lists every command and flag. The flags follow tmux.

## Setup (once per task)

1. Check that `wmux` is on PATH: `wmux help`. If it is missing, tell the user to download `wmux.exe` from https://github.com/danielshamsudin/wmux/releases and put it on PATH.
2. In Git Bash, run `export MSYS2_ARG_CONV_EXCL='*'` in each shell call that passes arguments such as `/c`. Without it, Git Bash changes `cmd.exe /c` into `cmd.exe C:/`.
3. Find the session:
   - **`$WMUX` is set**: you run inside a wmux pane. Every command goes to your own session. Use no `-t` session part.
   - **`$WMUX` is not set**: start a session, and take your own session's variables out of it, or every worker inherits them (see [Agent notes](#agent-notes) for which ones):
     ```sh
     UNSET=$(env | grep -oE '^(CLAUDE|CODEX)[A-Z_]*' | sed 's/^/-u /' | tr '\n' ' ')
     env $UNSET wmux new -s work -d </dev/null >/dev/null 2>&1
     ```
     Redirect all three streams: the background server keeps a captured stdout open, and the shell call then never returns. Put the `work:` session part in every `-t` after this. Tell the user they can watch with `wmux attach -t work`.

Setup is done when `wmux list-panes -s` (inside) or `wmux list-panes -t work: -s` prints the session's panes.

## The worker loop

Do these steps for each worker. Keep every pane id (`work:%N`) that `-P` prints; it is the worker's name for the rest of the task.

1. **Start** it, without moving the focus (`-d`), kept after exit (`-R`), in its own folder (`-c`):
   ```sh
   P=$(wmux split-window -h -d -P -R -c 'C:\path\to\dir' -- claude.exe)
   ```
   For more than two or three workers, use `wmux new-window -d -P -R -n <name> -c <dir> -- <agent>`, one window each.
2. **Read before you type.** `wmux wait -t $P --idle 3000 --timeout 60`, then `wmux capture-pane -t $P`. Answer any start-up prompt (see [Agent notes](#agent-notes)). The worker is ready when its input prompt shows.
3. **Send the task** in two calls: the text, then the key. Many agent UIs read text plus Enter in one burst as a paste.
   ```sh
   wmux send-keys -t $P -l "<complete, self-contained task>"
   wmux send-keys -t $P Enter
   ```
   The worker has none of your context. Write the task like a ticket: goal, files, constraints, and what "done" looks like.
4. **Wait** for the worker to go quiet: `wmux wait -t $P --idle 5000 --timeout 600`. An agent's spinner keeps the screen busy while it works, so idle means it stopped. Exit code 124 means the time-out passed: read the screen and decide.
5. **Read** the result: `wmux capture-pane -t $P -S -200`. Then decide:
   - **Permission or question prompt**: answer it when the answer is inside the task the user gave. Ask the user when it is not.
   - **Not done, or wrong**: send a follow-up (step 3) and wait again.
   - **Done**: check the claimed result yourself (read the files, run the tests) before you report it.
6. **Stop** the worker with its quit command (see [Agent notes](#agent-notes)), then `wmux wait -t $P --exit --timeout 30` (prints the exit code), then `wmux kill-pane -t $P`. If it does not quit, `wmux kill-pane -t $P` ends it.

The loop for a worker is done when its result is checked and its pane is closed. The task is done when `wmux list-panes -s` shows no worker panes, and you have reported each worker's checked result to the user.

## Running workers in parallel

- Start all workers first (steps 1 to 3 for each), then wait and read each in turn.
- Workers that change files in the same repo each get their own **git worktree** (`git worktree add ../wt-<name> -b <branch>`), passed with `-c`. Two workers in one folder overwrite each other.
- `wmux list-panes -s -F '#{pane_id} #{window_name} dead=#{pane_dead} idle=#{pane_idle_ms}'` shows every worker's state in one call.

## Agent notes

- **Claude Code** (`claude.exe`): a folder it has not seen shows a trust prompt; answer `send-keys Down`, then `send-keys Enter`, only for a folder the user gave you. Ready = the `❯` prompt. Quit = `send-keys -l "/exit"`, then `send-keys Enter`. Its own variables are `CLAUDECODE` and `CLAUDE_*`.
- **Codex CLI** (`codex`): its own variables start with `CODEX_`. Read the screen for its start-up prompts and its quit command.
- **Any other agent or program**: read the screen first; it tells you what it waits for. `env` shows which variables your own session set; remove those with `-u NAME`.

## Reference

| Need | Command |
|---|---|
| Keys | `send-keys -t P Enter Escape Tab BSpace Up Down C-c M-x F5`; other words are text; `-l` all text; `-p` one bracketed paste |
| History | `capture-pane -t P -S -500` (500 lines back), `-S -` (all), `-J` (join wrapped lines) |
| Wait for text | `wait -t P --text "STR" --timeout 60` |
| One value | `display-message -t P -p '#{pane_dead} #{pane_dead_status} #{pane_idle_ms} #{pane_title}'` |
| Restart a dead pane | `respawn-pane -t P [-k] [-- cmd...]` |
| Environment | `-e NAME=VALUE` sets, `-u NAME` removes (on `new-window`, `split-window`, `respawn-pane`) |
| Targets | `session:window.pane`, `session:%id`, `%id` |

A pane without `-R` closes when its program exits; then `wait --exit` prints `exited` with no code, and other commands say `pane %N has exited`.
