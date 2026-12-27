# Herdr Multiaccount

A [Herdr](https://herdr.dev) plugin, written in Rust, that keeps several
Claude accounts side by side: a company Enterprise seat, a personal Max
plan, an API key from the Claude Console. It shows how much of each
account's usage limits is used, lets you pick the account new sessions use,
gives each Herdr space its own account if you like, and moves new sessions
to the next account when one is at its limit.

```
  Claude accounts    Accounts (3)   Spaces (4)   Agents (5)                 fallback at 95%

    Account                            5-hour              7-day               Used by
  ● Work                               –                   –                   2 spaces
    active · Enterprise · Acme · alex@acme.test  no limit  no limit            ▶ 3 running
    Personal                           ━━━━━━━───   68%    ━━━──────   31%     1 space
    Max 5x · alex@example.com          resets in 2h 10m    resets in 4d 3h     ▶ 1 running
    Sandbox                            –                   –                   no spaces
    API key                            no limit            no limit
 ⏎ make active  a add  c start Claude  ? all keys  q close                  r refresh  ↻ read 4s ago
```

## What it does

- **Several accounts.** The main login (whatever Claude Code's own `/login`
  holds in `~/.claude`), any number of claude.ai subscriptions (Pro, Max,
  Ultra, Team, Enterprise, also with single sign-on) and API keys from the
  Claude Console.
- **One setup.** Every account uses the same settings, skills, plugins,
  memory, `CLAUDE.md` and session history in `~/.claude`. Only the login is
  separate (see "How it works").
- **Active account.** `⏎` on an account makes it the one new sessions use.
  Sessions that already run keep their account.
- **Limits.** The 5-hour and 7-day windows of each subscription with the time
  until they reset, a gateway's spend limit, and this month's cost per
  account as Claude Code prices it. While the list is in view it reads the
  limits of each subscription that has no reading from the last 5 minutes,
  also for accounts no session uses.
- **Spaces.** In the Spaces tab, `⏎` on a space picks its account. New
  sessions in that space use it; the sidebar shows it next to the space.
  `d` closes a space after asking, with its tabs and everything running in
  them; the question says how many Claude Code sessions run in it and warns
  when one of them is working or waiting for you. The main checkout of a
  repository closes together with its open worktree spaces, which the
  question names; worktree checkouts and branches stay on disk.
- **Fallback.** When the account a session would get is used at least 95 %
  (in any window), the session goes to the next account in the list that has
  room. You get one Herdr notification when that starts. Once the full
  window resets, sessions go back by themselves. `f` keeps an account out of
  fallback, `K` and `J` change the order, `F` turns fallback off.
- **Signed-out accounts.** When the account a session would get is not
  signed in, `claude` asks in the terminal whether to sign it in, with
  Claude Code's own sign-in. Say no, and the session goes down the list to
  the next account that is signed in and has room, like fallback (a session
  started with a named account stops instead). When nothing is left, it
  stops and says how to get in: `l` in the accounts list, or
  `HERDR_MULTIACCOUNT_USE=main claude` for the main login. To know
  whether an account is signed in, `claude` asks Claude Code, which takes a
  second or two; while the list is open (or was in the last 11 minutes) it
  uses the list's own check instead, unless that found the account signed
  out or the account's folder no longer holds a login.
- **Reminder to go back.** A session that fallback started on another
  account cannot switch by itself once the full account has room again. Then
  a Herdr popup opens over whatever is in front and stays until you answer:
  restart that session with `/exit` and `claude --continue`, or "Go to
  session". Once per session.
- **Start with an account.** `c` opens a new tab with Claude Code on the
  selected account, whatever the space or the active account say.
- **Agents.** The Agents tab lists every Claude Code session in Herdr:
  what it does (working, waiting for you, idle), its space, the account it
  runs on and that account's limits. `⏎` goes to the session. `d` ends it
  after asking: its pane closes, and `claude --resume` finds the conversation
  again. A session that is working or waiting for you can be ended too; the
  question warns that its current work stops.
- **Move a running session.** `m` in the Agents tab moves an idle session to
  another signed-in account: Claude Code in its pane ends and starts again
  there on that account, with the same conversation, and the pane's label
  follows. You pick from every other account (not one with the same login);
  one at its limit hands over to the next account with room, as at any
  start, and the question says where the session goes. The first answer
  afterwards is slower and counts more against the new account's limit,
  because Claude Code's cache of the conversation stays with the old login,
  and text typed but not sent is lost. The session keeps the model it runs
  on right before the move (also one picked with `/model`) and the options
  it was started with that are safe to give again: `--model`,
  `--permission-mode`, `--dangerously-skip-permissions`,
  `--allow-dangerously-skip-permissions`, `--add-dir`, `--mcp-config`,
  `--strict-mcp-config`, `--agent`, `--agents`, `--allowedTools`,
  `--disallowedTools`, `--tools`, `--effort`, `--fallback-model`,
  `--plugin-dir`, `--append-system-prompt`, `--system-prompt`, `--chrome`,
  `--no-chrome`, `--ide`, `--verbose`, `--name`, `--restricted`,
  `--safe-mode` and `--disable-slash-commands`. The prompt it was started
  with is never sent again, and options that pick, fork or end a
  conversation or start it elsewhere (`--continue`, `--resume`,
  `--session-id`, `--fork-session`, `--print`, `--worktree`, `--bg` and the
  like) or could replace the account's login (`--settings`,
  `--setting-sources`, `--bare`) are never given again; the question names
  what carries over and what does not. Sessions started before this version
  or without the plugin's `claude` function keep only their model, when
  their status line has noted it. A session that is working or waiting for
  an answer is not moved. Sessions started without the plugin count as the
  main login.
  While a move runs, the footer and the session's row say so; then the list
  says it was moved, or why not (with the way by hand when it failed
  halfway). The move runs in a process of its own, so closing the list (with
  `q`, the open-or-close action or Herdr) does not stop it: a list opened
  later shows it, and when no list is open a failure opens a Herdr popup
  (a notification when the popup cannot open) with the way to resume the
  conversation by hand; a move that worked says nothing more. Turning the
  move back (`n` or `Esc` on the question, `Esc` or `q` in the account
  list) says the session was not moved.
- **Questions.** `y` answers yes, `n` or `Esc` no, and any other key leaves
  the question open. `⏎` answers yes only on the move question, which
  follows the `⏎` that picked the account; on the questions that end a
  session, remove an account or set up, it does nothing, so a stray `⏎`
  never loses work.
- **Pane labels.** Each Claude Code pane carries the account it runs on, for
  the sidebar (see "Install").
- **A note on first open.** The list explains the main login, the active
  account and fallback once; `?` shows it again with all keys.

### Watch out for

- **A Console main login without an API key.** Claude Code keeps that kind
  of Console sign-in for the whole computer, and it and claude.ai logins sign
  each other out. The list refuses to add a subscription while the main login
  is one; sign the main login in with `claude auth login --console` and
  choose "Create an API key" first.
- **The browser's account.** The sign-in page uses whatever Claude account
  the browser has open. Sign out there or use a private window; the list
  warns when two accounts end up with the same login.
- **Two entries with the same login.** This also happens when `/login` in
  Claude Code switches the main login to an account the list already has.
  Both entries then say "same login as …", share one set of limits (the
  newest reading counts for both) and fallback never moves a session from
  one to the other. Remove one of them, or sign one in again, to keep them
  apart.
- **Shells opened before setup.** They do not have the `claude` function;
  sessions started there run on the main login and show as "without
  account" in the Spaces tab and "Main login (likely)" in the Agents tab.
  Open a new tab after setup.
- **Removing an account with running sessions.** They stop working; the
  list warns before it removes one.
- **Uninstalling.** Run `herdr-multiaccount setup --undo` first, or Claude Code's
  status line stays empty.

### What it cannot do

- **Fresh limits while the list is closed.** Then only the status line of
  running sessions updates them; the last reading stays, and a window whose
  reset time has passed counts as fresh.
- **Limits of Enterprise seats and API keys.** Claude Code reports none for
  them; the list shows their monthly cost instead.
- **The desktop app.** It signs in with its own login; the plugin changes
  only `claude` started from a shell.

## How it works

Claude Code supports several accounts through
[`CLAUDE_CONFIG_DIR`](https://code.claude.com/docs/en/authentication#log-in-with-multiple-accounts):
a folder per account, each with its own login. Separate folders would mean
separate settings and history, so the plugin keeps each account's folder in
`~/.config/herdr/plugins/config/multiaccount/homes/<account>/.claude/` and fills
it with links to the entries of `~/.claude`. The folder is named `.claude`, so
Claude Code treats edits through its links like edits in `~/.claude` on the
main login: in auto mode they go to its check instead of asking every time. Only what belongs to the login stays in
the folder: Claude Code's global config with the signed-in account, the
organisation's policy files, the background-session daemon. Your MCP servers
and per-project trust are copied into it from `~/.claude.json` whenever a
session starts.

- **Subscriptions** sign in through Claude Code's own flow (`claude auth
  login`, run by the list in a dialog you can cancel with `Esc`), and Claude
  Code keeps the login itself (on macOS in the Keychain, one entry per
  folder). The plugin never sees a token.
- **Accounts from version 1.0.0** were kept in `homes/<account>/` itself.
  Claude Code ties a login to its folder's path, so these accounts sign in
  once more after the update: their row says `l signs in again to stop edit
  prompts` (also when the account is at its limit), and each session started
  on them says the same, in Herdr as a notification before Claude Code
  starts. Until then they keep working on their old folder, where Claude
  asks before every edit in `~/.claude` (skills, `CLAUDE.md`, memory).
  Removing the account signs out and deletes both folders.
- **API keys** go into the system keychain (macOS Keychain, or the Secret
  Service through `secret-tool` on Linux). You paste the key into a field
  that shows dots; the plugin reads it only to start Claude Code with
  `ANTHROPIC_API_KEY`.
- **The main login** is what `~/.claude` holds; the plugin does not touch it.
  Sign it in again with `/login` in Claude Code.
- **`/login` inside a session** on a subscription account signs that
  account's folder in to whatever account you choose, as Claude Code always
  does. When that is the login of another entry, both rows say `same login
  as …` and every new session on the account says so at start; it still
  starts. `l` on the account signs it in to its own login again.
- **Real folders where a link belongs.** Claude Code sometimes makes a folder
  in an account folder before `~/.claude` has one of that name. For its
  caches of pasted text and images (`paste-cache`, `image-cache`) the next
  start moves the files into `~/.claude`'s folder (a file of the same name
  with other content goes to `backups/` first, `~/.claude`'s stays) and
  links the folder again. Any other such folder is left alone, and each
  start names it and says how to share it.

Two things outside Herdr make it work. Setup (`S` in the list) adds both,
backs up each file first, and `herdr-multiaccount setup --undo` takes them back:

1. A `claude` shell function in `~/.zshrc` or `~/.bashrc`. It runs
   `herdr-multiaccount run`, which picks the account (the one named with
   `HERDR_MULTIACCOUNT_USE`, else the space's, else the active one, else the next
   one with room), prepares its folder and then becomes the real `claude`.
   Claude Code started inside such a session (headless runs, subagents)
   stays on the same account.
2. Claude Code's status line command, wrapped: `herdr-multiaccount statusline`
   records the usage windows and cost Claude Code hands the status line, for
   the account of that session, and then runs the status line command you had
   with the same input, so it looks as before. Without one, it shows the
   account and its usage. Inside Herdr it also notes which conversation
   (Claude Code's session id) each pane holds, so `m` can move it.

While the list is open, it also runs Claude Code's own `/usage` command for
signed-in subscriptions (`claude -p /usage` in the account's folder, with
`--safe-mode` and `--no-session-persistence`, so no hooks, plugins or MCP
servers start and no session is saved). That uses no model and costs
nothing; Claude Code asks with its own login, as when you type `/usage`, and
the list reads the percentages and reset times from what it prints. It
checks only an account whose last reading is older than `check_limits`
(5 minutes by default; `0` turns the checks off): a running session whose
status line brought the limits with an answer in that time, or a check from
another open list, counts as a reading, and accounts signed in with the same login are
checked once. While the list is not in front in Herdr (another tab or space
is shown), no checks start; when it comes back, accounts with old readings
are checked at once. `r` checks every account right away.

The plugin makes no network requests of its own and never asks Anthropic for
anything; all numbers come from Claude Code.

## Install

```sh
herdr plugin install nolvane/herdr-multiaccount
```

Herdr builds it with `cargo` (install Rust from https://rustup.rs first).
Then add keys to Herdr's `config.toml`, and the account to the sidebar:

```toml
[[keys.command]]
key = "prefix+a"
type = "plugin_action"
command = "multiaccount.open"
description = "Claude accounts"

[[keys.command]]
key = "prefix+shift+a"
type = "plugin_action"
command = "multiaccount.open-split"
description = "Claude accounts (split)"

# The space's account under its name, and each Claude Code pane's account.
[ui.sidebar.spaces]
rows = [["state_icon", "workspace"], ["$claude_account", "branch", "git_status"]]

[ui.sidebar.agents.rows_by_agent]
claude = [["state_icon", "machine", "workspace", "tab"], ["agent", "$claude_account"]]
```

and reload with `herdr server reload-config`. Open the list with
`prefix+a`, press `S` to set up, then `a` to add accounts. Open a new
terminal tab afterwards, so the shell has the `claude` function.

To work on the code, clone the repository, run `sh scripts/build.sh` and
`herdr plugin link "$PWD"`. `./herdr-multiaccount` shows the list in any
terminal.

## Keys

| Key | Does |
|---|---|
| `⏎` `Space` | Accounts: make active. Spaces: choose the space's account. Agents: go to the session |
| `a` | Add an account: subscription, subscription with SSO, or API key |
| `l` | Sign in again, or store the key again |
| `n` | Rename (the login stays) |
| `d` | Remove: signs it out or deletes its key and deletes its folder of links; anything made only in that folder goes to `backups/` (asks first). Spaces: close the space with everything in it (asks first). Agents: end the session; its pane closes (asks first) |
| `m` | Agents: move the session to another account, with its conversation (asks first) |
| `c` | Start Claude Code with this account in a new tab |
| `f` | Take part in fallback, or not |
| `K` `J`, `Shift+↑` `Shift+↓` | Move the account up or down; fallback goes down the list |
| `x` `Delete` `Backspace` | Spaces: back to the active account |
| `F` | Fallback on or off |
| `S` | Set up the `claude` function and the status line |
| `←` `→` `Tab` `1` `2` `3` | Accounts, spaces or agents |
| `r` | Refresh now (sign-in state is checked every 10 minutes) |
| `i` | Nerd Font icons or plain symbols |
| `?` | All keys and how the list works (scrolls with `↑` `↓` when the window is low) |
| `q` | Close the list (asks first; a move that runs goes on); `Esc` only closes dialogs |

## Command line

```sh
herdr-multiaccount status            # the accounts and their usage as text
herdr-multiaccount use Personal      # make an account active
herdr-multiaccount setup             # what S does in the list
herdr-multiaccount setup --undo      # take the shell function and status line back
HERDR_MULTIACCOUNT_USE=Personal claude   # one session on a given account
```

The binary for the command line is
`~/.config/herdr/plugins/config/multiaccount/bin/herdr-multiaccount`.

## Settings

Optional. Copy `config.toml.example` to the directory
`herdr plugin config-dir multiaccount` prints and name it `config.toml`.

| Setting | Default | Meaning |
|---|---|---|
| `fallback` | `true` | Move new sessions to the next account when one is at its limit |
| `threshold` | `95` | Used share (50 to 100 %) from which an account counts as at its limit |
| `notify` | `true` | A Herdr notification when fallback starts moving sessions |
| `remind` | `true` | A Herdr popup when a session can go back to the account fallback moved it away from |
| `check_limits` | `300` | Seconds a limit reading stays current while the list is open (at least 30): an account is checked only when its last reading, from `/usage` or a session's status line, is older; `0` turns the checks off |
| `placement` | `overlay` | `overlay` over the tab, `split` next to the focused pane, or `tab` |
| `split_direction` | `down` | Where a split goes: `down` or `right` |
| `icons` | `nerd` | `plain` for terminals without a Nerd Font (or press `i`) |

## Files

The plugin's files are in its config directory
(`~/.config/herdr/plugins/config/multiaccount/`), except a note of the list
panes it opened, which is in the state directory Herdr gives it. API keys are
in the system's keychain, not in a file. Setup also
changes your shell's startup file and `~/.claude/settings.json`. In the config
directory:

| Path | What |
|---|---|
| `accounts.json` | The accounts, the active one, the spaces |
| `config.toml` | Your settings (see [Settings](#settings)). Optional; `F` and `i` in the list write to it |
| `usage/<account>.json` | Last usage reading and this month's sessions per account |
| `signin/<account>.json` | The list's last sign-in check of a subscription (folder, time, signed in or not), which `claude` reuses for 11 minutes; deleted before a sign-in (in the list or by `claude`) and when the account is removed |
| `homes/<account>/.claude/` | A subscription's Claude Code folder (links to `~/.claude`) |
| `homes/<account>/` | Holds that folder; for an account from version 1.0.0 also its old folder, used until it signs in again |
| `homes/<account>.new` | Notes that the account signed in in its new folder and never goes back to the old one |
| `bin/herdr-multiaccount` | The copy the shell function and status line run |
| `backups/` | Files replaced by setup or when a link was restored, and what a removed account's folder held of its own (not its links, its login and Claude Code's own service files); only you can open it, and each copy keeps the original's permissions |
| `probe/` | Where the limit checks, sign-ins, login checks and sign-outs run (empty) |
| `sessions/<pane>.json` | The account of each session started through the plugin, removed when it ends |
| `moving/<pane>.json`, `moving/<pane>.report` | A move that runs, with its result until a list or popup has shown it; only you can read it |
| `moves/<pane>.json` | The start options a moved session takes along, read once by its new start; only you can read it, and it counts for 2 minutes |
| `conversations/<pane>.json` | Which conversation each Claude Code pane holds, from its status line; dropped after a week |
| `accounts.lock`, `usage/<account>.lock`, `homes/<account>.lock` | Empty; keep two processes from writing the same file at once |

## Development

```sh
sh scripts/check.sh
```

This runs a secret scan (needs `gitleaks`), `cargo fmt --check`,
`cargo clippy`, the tests and the release build. Design decisions are in
[docs/decisions.md](docs/decisions.md).

Claude Code is a product of Anthropic. This plugin is not made, endorsed or
supported by Anthropic.
