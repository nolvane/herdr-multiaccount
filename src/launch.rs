//! `herdr-multiaccount run -- <claude args>`: what the `claude` shell function
//! calls. Picks the account (the space's, else the active one; the next one
//! in the list when that one is at its limit), prepares its folder, and
//! replaces itself with the real `claude`, so signals and exit codes are
//! Claude Code's own.

use crate::carry::Carried;
use crate::config::Config;
use crate::herdr;
use crate::info;
use crate::login;
use crate::mirror;
use crate::paths;
use crate::secret;
use crate::store::{Kind, Store};
use crate::time;
use crate::usage::{Limit, Usage};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;

/// Set for Claude Code and everything it starts: the account it runs on.
pub const ENV_ID: &str = "HERDR_MULTIACCOUNT_ID";
/// Set by hand or by the list's "start with this account": use exactly this
/// account (id or name), without fallback.
pub const ENV_USE: &str = "HERDR_MULTIACCOUNT_USE";
/// The variables this plugin set, so a nested start can take them back.
const ENV_SET: &str = "HERDR_MULTIACCOUNT_SET";

/// Credentials that outrank a claude.ai login in Claude Code.
const OVERRIDING: [&str; 3] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
];

/// Why an account was picked.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// Named with `HERDR_MULTIACCOUNT_USE`.
    Explicit,
    /// The Claude Code this one runs inside uses it.
    Inherited,
    /// The space's account.
    Space(String),
    Active,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// The account the space or the active setting asks for.
    pub wanted: String,
    /// The account the session gets.
    pub id: String,
    pub source: Source,
    /// Set when fallback moved the session: why.
    pub moved: Option<Limit>,
    /// The session left the wanted account, which is not signed in (also
    /// when a limit moved it): nothing to go back to.
    pub signed_out: bool,
}

/// What to do for a new session, once sign-ins are known.
#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    /// Start on `choice.id`.
    Start(Choice),
    /// The wanted account is not signed in: ask whether to sign it in.
    Ask(Choice),
    /// The wanted account is not signed in and no other account may take
    /// the session.
    Stop(Choice),
}

/// The account fallback moves to from `from`: the next one in the list
/// (wrapping around) that takes part in fallback and is not at its limit.
pub fn fallback_from(
    store: &Store,
    usage: &HashMap<String, Usage>,
    usable: &dyn Fn(&str) -> bool,
    from: &str,
    threshold: f64,
    now: i64,
) -> Option<String> {
    let n = store.accounts.len();
    let start = store.accounts.iter().position(|a| a.id == from)?;
    (1..n)
        .map(|k| &store.accounts[(start + k) % n])
        .find(|a| {
            a.fallback
                && usage
                    .get(&a.id)
                    .and_then(|u| u.at_limit(threshold, now))
                    .is_none()
                && usable(&a.id)
        })
        .map(|a| a.id.clone())
}

/// Picks the account for a new session.
pub fn choose(
    store: &Store,
    config: &Config,
    usage: &HashMap<String, Usage>,
    usable: &dyn Fn(&str) -> bool,
    wanted: String,
    source: Source,
    now: i64,
) -> Choice {
    let mut choice = Choice {
        id: wanted.clone(),
        wanted,
        source,
        moved: None,
        signed_out: false,
    };
    if !config.fallback || choice.source == Source::Explicit {
        return choice;
    }
    let Some(limit) = usage
        .get(&choice.wanted)
        .and_then(|u| u.at_limit(config.threshold, now))
    else {
        return choice;
    };
    if let Some(next) = fallback_from(store, usage, usable, &choice.wanted, config.threshold, now) {
        choice.id = next;
        choice.moved = Some(limit);
    }
    choice
}

/// Picks the account for a new session, also when accounts are signed out.
/// `usable` is the cheap check (`usable`), `signed_in` the one that asks
/// Claude Code. A limit moves the session as `choose` does, never onto an
/// account that is not signed in. When the wanted account itself is not
/// signed in, the start asks to sign it in where `may_ask` (a terminal, not
/// a nested start); otherwise a named start or one with fallback off stops,
/// and every other start goes down the list to the next account that is
/// signed in, has room and takes part in fallback.
#[allow(clippy::too_many_arguments)]
pub fn pick(
    store: &Store,
    config: &Config,
    usage: &HashMap<String, Usage>,
    usable: &dyn Fn(&str) -> bool,
    signed_in: &dyn Fn(&str) -> bool,
    wanted: String,
    source: Source,
    now: i64,
    may_ask: bool,
) -> Pick {
    let takes = |id: &str| usable(id) && signed_in(id);
    let mut choice = choose(store, config, usage, &takes, wanted, source, now);
    if choice.id != choice.wanted {
        // Moved for a limit. When the wanted account is signed out as well,
        // the session gets no reminder to go back to it.
        choice.signed_out = !signed_in(&choice.wanted);
        return Pick::Start(choice);
    }
    if signed_in(&choice.wanted) {
        return Pick::Start(choice);
    }
    if may_ask {
        return Pick::Ask(choice);
    }
    if choice.source == Source::Explicit || !config.fallback {
        return Pick::Stop(choice);
    }
    match fallback_from(store, usage, &takes, &choice.wanted, config.threshold, now) {
        Some(next) => {
            choice.id = next;
            choice.moved = None;
            choice.signed_out = true;
            Pick::Start(choice)
        }
        None => Pick::Stop(choice),
    }
}

/// Whether a start may ask to sign in: only at a terminal, and never in a
/// start inside another Claude Code (headless runs, subagents), which nobody
/// watches.
pub fn may_ask(terminal: bool, source: &Source) -> bool {
    terminal && *source != Source::Inherited
}

/// The line when a session stops because `name` is not signed in: both ways
/// out, the list and the shell. While the main login is a Console profile
/// (`console`), the list cannot sign it in either, so only the shell way out.
pub fn signed_out_stop(name: &str, console: bool) -> String {
    if console {
        return format!(
            "{name} is not signed in, so this session cannot start on it. Start on the main login with: HERDR_MULTIACCOUNT_USE=main claude"
        );
    }
    format!(
        "{name} is not signed in, so this session cannot start on it. Sign it in with l in the accounts list (Herdr: the Multiaccount action), or start on the main login with: HERDR_MULTIACCOUNT_USE=main claude"
    )
}

/// The line when a session moved away from `from` because it is not signed
/// in.
pub fn signed_out_moved(from: &str, to: &str) -> String {
    format!(
        "{from} is not signed in; this session uses {to}. Sign {from} in with l in the accounts list (Herdr: the Multiaccount action)."
    )
}

/// Why `name` cannot be signed in from here: a claude.ai sign-in would sign
/// out a main login that is a Console profile.
pub fn console_note(name: &str) -> String {
    format!(
        "{name} can't be signed in here: the main login is a Claude Console sign-in without an API key, which signing in a claude.ai account would sign out. Sign the main login in with an API key first (claude auth login --console, then \"Create an API key\")."
    )
}

/// The account a session's note names as the one it should go back to: only
/// after a move for a limit, since a signed-out account has no room to go
/// back to.
pub fn note_wanted(choice: &Choice) -> Option<&str> {
    (choice.id != choice.wanted && !choice.signed_out).then_some(choice.wanted.as_str())
}

/// What a space or the active setting asks for, with the reason.
pub fn wanted(store: &Store) -> (String, Source) {
    if let Ok(key) = std::env::var(ENV_USE) {
        if let Some(a) = store.find(key.trim()) {
            return (a.id.clone(), Source::Explicit);
        }
    }
    if let Ok(id) = std::env::var(ENV_ID) {
        if store.account(&id).is_some() {
            return (id, Source::Inherited);
        }
    }
    if herdr::inside() {
        if let Ok(pane) = std::env::var("HERDR_PANE_ID") {
            if let Some((ws, label)) = herdr::pane_workspace(&pane) {
                if let Some(acc) = store.space_account(&ws) {
                    return (acc.to_string(), Source::Space(label));
                }
            }
        } else if let Ok(ws) = std::env::var("HERDR_WORKSPACE_ID") {
            if let Some(acc) = store.space_account(&ws) {
                return (acc.to_string(), Source::Space(ws));
            }
        }
    }
    (store.active.clone(), Source::Active)
}

/// Every account's readings, twins (accounts with the same login) sharing
/// the freshest limits.
pub fn load_usage(store: &Store) -> HashMap<String, Usage> {
    load_usage_with(store, &login::twins(store, &login::all(store)))
}

pub fn load_usage_with(
    store: &Store,
    twins: &HashMap<String, Vec<String>>,
) -> HashMap<String, Usage> {
    let mut usage = store
        .accounts
        .iter()
        .map(|a| (a.id.clone(), Usage::load(&a.id)))
        .collect();
    login::share_limits(&mut usage, twins);
    usage
}

/// Whether an account can take a session at all (an API key account needs
/// its key). Claude.ai logins are not checked here: that takes a second.
pub fn usable(store: &Store, id: &str) -> bool {
    match store.account(id).map(|a| a.kind) {
        Some(Kind::ApiKey) => secret::exists(id),
        // Signed in at least once: Claude Code wrote the account into the
        // folder's config. (Whether the login still works takes a second.)
        Some(Kind::Subscription) => mirror::has_login(&mirror::folder(id)),
        Some(Kind::Main) => true,
        None => false,
    }
}

/// Whether an account's folder is signed in with a login of its own, so a
/// session runs on it. Without a login of its own, Claude Code would quietly
/// use the main login, or ask to sign in where the browser may pick the
/// wrong account. Asks Claude Code (up to a second or two) unless the list
/// found the folder signed in a few minutes ago. API key accounts and the
/// main login need no check here.
pub fn signed_in(store: &Store, id: &str) -> bool {
    signed_in_with(store, id, true)
}

/// [`signed_in`], with the list's check reused only when `reuse` is set.
fn signed_in_with(store: &Store, id: &str, reuse: bool) -> bool {
    match store.account(id).map(|a| a.kind) {
        Some(Kind::Subscription) => {
            let dir = mirror::folder(id);
            folder_signed_in(
                mirror::has_login(&dir),
                || reuse && info::fresh_check(&paths::checks_dir(), id, &dir, time::now()),
                || info::status_text(Some(&dir)),
            )
        }
        Some(_) => true,
        None => false,
    }
}

/// The sign-in check of a subscription's folder: it needs a login in its
/// config (`has_login`), then either the list's fresh "signed in" (`fresh`)
/// or Claude Code's own answer (`live`, asked only without a fresh one).
fn folder_signed_in(
    has_login: bool,
    fresh: impl FnOnce() -> bool,
    live: impl FnOnce() -> Option<String>,
) -> bool {
    has_login && (fresh() || info::takes_sessions(live().as_deref()))
}

/// Asks a yes/no question on the terminal; anything but yes is no. Reads
/// standard input byte by byte, unbuffered, so nothing typed after the
/// answer is held back from the Claude Code that starts next.
fn ask_yes(question: &str) -> bool {
    use std::io::{Read, Write};
    use std::os::fd::FromRawFd;
    eprint!("herdr-multiaccount: {question} [y/N] ");
    let _ = std::io::stderr().flush();
    // SAFETY: borrows file descriptor 0 without taking it over; ManuallyDrop
    // keeps it open afterwards.
    let mut input = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(0) });
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    while line.len() < 64 {
        match input.read(&mut byte) {
            Ok(1) if byte[0] != b'\n' => line.push(byte[0]),
            _ => break,
        }
    }
    is_yes(&String::from_utf8_lossy(&line))
}

/// Whether an answer to a [y/N] question is yes.
fn is_yes(answer: &str) -> bool {
    matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
}

/// Claude Code's own sign-in for `id`, in the terminal (Claude Code says
/// who signed in). True when the folder is signed in afterwards; warns when
/// that is the same login as another account.
fn sign_in_here(store: &Store, id: &str) -> bool {
    let Some(account) = store.account(id) else {
        return false;
    };
    // No result from before this sign-in may stand in for the check after it.
    info::forget_check(&paths::checks_dir(), id);
    match crate::signin::in_terminal(account) {
        Ok(true) => {}
        Ok(false) => {
            eprintln!("herdr-multiaccount: {} was not signed in.", account.name);
            return false;
        }
        Err(e) => {
            eprintln!(
                "herdr-multiaccount: could not sign {} in: {e}",
                account.name
            );
            return false;
        }
    }
    // The same check as for any start, but always live: a list that is open
    // may have noted a result from before this sign-in meanwhile. No answer
    // from Claude Code does not undo a sign-in it just reported as done.
    if !signed_in_with(store, id, false) {
        eprintln!("herdr-multiaccount: {} was not signed in.", account.name);
        return false;
    }
    // From now on the account stays on its new folder.
    mirror::mark_moved(&mirror::home_of(id));
    let same = login::same_as(store, account);
    if !same.is_empty() {
        eprintln!(
            "herdr-multiaccount: {}",
            crate::theme::plain(&login::same_login_note(&same))
        );
    }
    true
}

/// The real `claude` on `PATH` (the shell function is not on `PATH`, and
/// this binary never is called `claude`), as an absolute path.
pub fn find_claude() -> Option<PathBuf> {
    let me = std::env::current_exe()
        .ok()
        .and_then(|p| p.canonicalize().ok());
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join("claude");
        let Ok(meta) = std::fs::metadata(&candidate) else {
            continue;
        };
        use std::os::unix::fs::PermissionsExt;
        if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
            continue;
        }
        if candidate.canonicalize().ok() == me {
            continue;
        }
        // Absolute, since the plugin's own `claude` calls run in another
        // folder (`in_work_dir`) than a relative PATH entry is meant for.
        return Some(std::path::absolute(&candidate).unwrap_or(candidate));
    }
    // The installers' places, for shells whose PATH misses them.
    [".local/bin/claude", ".claude/local/claude"]
        .iter()
        .map(|p| paths::home().join(p))
        .find(|p| p.is_file())
}

/// The folder every `claude` the plugin starts for itself works in (the
/// limit check, sign-in, `auth status`, `auth logout`), made if needed.
/// Claude Code reads its working folder when it starts, so these never
/// depend on where the list was opened: that folder may have been removed
/// since, or macOS may block it. Sessions keep the folder they start in.
/// In tests a temporary folder, never the real config directory.
pub fn work_dir() -> PathBuf {
    let dir = if cfg!(test) {
        std::env::temp_dir().join(format!("hm-work-{}", std::process::id()))
    } else {
        paths::config_dir().join("probe")
    };
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Runs `cmd` in [`work_dir`] (where it inherits the caller's folder only
/// when that one could not be made).
pub fn in_work_dir(cmd: &mut Command) -> &mut Command {
    let dir = work_dir();
    if dir.is_dir() {
        cmd.current_dir(dir);
    }
    cmd
}

/// Takes back what an outer start of this plugin set, so the account is
/// decided afresh.
pub fn clean_env(cmd: &mut Command) {
    if let Ok(set) = std::env::var(ENV_SET) {
        for var in set.split(',').filter(|v| !v.is_empty()) {
            cmd.env_remove(var);
        }
    }
    cmd.env_remove(ENV_SET);
}

/// The process groups `run_stoppable_within` has running, so a list that
/// closes can stop them (`stop_running`): they run in groups of their own,
/// which a closed pane's hangup does not reach. Only read-only calls
/// (`claude auth status` outside a sign-out) are noted here; a sign-out,
/// its checks included, and a limit reading are never stopped half-way by a
/// list that closes.
static RUNNING: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

/// Takes a group off `RUNNING` when its `run_within` returns, on every
/// path.
struct Running(u32);

impl Drop for Running {
    fn drop(&mut self) {
        if let Ok(mut r) = RUNNING.lock() {
            r.retain(|id| *id != self.0);
        }
    }
}

/// Stops the process group `id` and everything in it.
fn stop_group(id: u32) {
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{id}")])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// Stops every call of `run_stoppable_within` that still runs, for a list
/// that closes while a check waits on a `claude` that hangs: its thread
/// ends with the list and could no longer stop it at the limit.
pub fn stop_running() {
    let ids = RUNNING.lock().map(|r| r.clone()).unwrap_or_default();
    for id in ids {
        stop_group(id);
    }
}

/// Runs `cmd` and returns what it printed, or `None` when it did not end
/// within `limit`: it is stopped then, with everything it started (its own
/// process group), so a `claude` that hangs (on the network or the
/// keychain) never holds its caller for good. Standard input and error are
/// left as `cmd` sets them; standard output is read here.
pub fn run_within(
    cmd: &mut Command,
    limit: std::time::Duration,
) -> std::io::Result<Option<String>> {
    run_limited(cmd, limit, false)
}

/// [`run_within`] for a read-only call that a list that closes may stop
/// (`stop_running`).
pub fn run_stoppable_within(
    cmd: &mut Command,
    limit: std::time::Duration,
) -> std::io::Result<Option<String>> {
    run_limited(cmd, limit, true)
}

fn run_limited(
    cmd: &mut Command,
    limit: std::time::Duration,
    stoppable: bool,
) -> std::io::Result<Option<String>> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    let deadline = std::time::Instant::now() + limit;
    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .process_group(0)
        .spawn()?;
    let _running = stoppable.then(|| {
        if let Ok(mut r) = RUNNING.lock() {
            r.push(child.id());
        }
        Running(child.id())
    });
    let stop = |child: &mut std::process::Child| {
        // The whole group: a wrapper script's `claude` too.
        stop_group(child.id());
        let _ = child.kill();
        let _ = child.wait();
    };
    let Some(mut stdout) = child.stdout.take() else {
        stop(&mut child);
        return Err(std::io::Error::other("no output"));
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        let _ = tx.send(s);
    });
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(50))
            }
            Ok(None) => {
                stop(&mut child);
                return Ok(None);
            }
            Err(e) => {
                stop(&mut child);
                return Err(e);
            }
        }
    }
    // Something it started may still hold its output open: wait for the
    // text only until the limit, then stop what is left of its group.
    let left = deadline.saturating_duration_since(std::time::Instant::now());
    let text = rx
        .recv_timeout(left.max(std::time::Duration::from_millis(100)))
        .ok();
    if text.is_none() {
        stop(&mut child);
    }
    Ok(text)
}

/// The line a session on `dir` prints when that is the old folder `home`
/// an older version made: Claude asks before every edit in ~/.claude there.
pub fn start_note(dir: &std::path::Path, home: &std::path::Path, name: &str) -> Option<String> {
    (dir == home).then(|| format!(
        "{name} still uses the folder an older version made, so Claude asks before every edit in ~/.claude (skills, CLAUDE.md, memory). Open the accounts list (Herdr: the Multiaccount action) and press l on {name} to sign in again."
    ))
}

/// The start line for an entry of the account folder `dir` that is a real
/// folder where `~/.claude` has one of that name: it says how to share it.
pub fn separate_note(name: &str, account: &str, dir: &std::path::Path) -> String {
    format!(
        "{name} in the {account} folder is a folder of its own, not linked to ~/.claude/{name}. To share it, move what you want to keep from {} into ~/.claude/{name} and remove that folder; the next start links it.",
        dir.join(name).display()
    )
}

/// The Herdr notification (title, body) for a session that starts on the
/// old folder `home` of an account: shown before Claude Code starts, so the
/// first edit prompt of the session is no surprise. The main login and API
/// key accounts have no such folder.
pub fn old_folder_notice(
    kind: Kind,
    dir: &std::path::Path,
    home: &std::path::Path,
    name: &str,
) -> Option<(String, String)> {
    (kind == Kind::Subscription && dir == home).then(|| {
        (
            format!("{name} still uses its old folder"),
            format!(
                "Claude asks before every edit in ~/.claude (skills, CLAUDE.md, memory) in this session. To stop it, open the accounts list (the Multiaccount action) and press l on {name} to sign in again."
            ),
        )
    })
}

/// Whether a start labels its pane and tells about its account in Herdr:
/// only the session the user started in a Herdr pane, never one Claude Code
/// starts inside it (a subagent, a headless run), which belongs to a session
/// that was told already.
pub fn tells_in_herdr(inside: bool, source: &Source, terminal: bool) -> bool {
    inside && may_ask(terminal, source)
}

/// Variables to set and variables to remove for a session.
pub type SessionEnv = (Vec<(String, String)>, Vec<&'static str>);

/// The environment for a session on `id`: (variable, value) to set, and
/// variables to remove.
pub fn session_env(store: &Store, id: &str) -> Result<SessionEnv, String> {
    let account = store.account(id).ok_or("unknown account")?;
    let mut set: Vec<(String, String)> = Vec::new();
    let mut remove: Vec<&'static str> = Vec::new();
    match account.kind {
        Kind::Main => {}
        Kind::Subscription => {
            let (dir, report) =
                mirror::sync(id).map_err(|e| format!("could not prepare its folder: {e}"))?;
            for name in &report.separate {
                eprintln!(
                    "herdr-multiaccount: {}",
                    separate_note(name, &account.name, &dir)
                );
            }
            if let Some(note) = start_note(&dir, &mirror::home_of(id), &account.name) {
                eprintln!("herdr-multiaccount: {note}");
            }
            set.push((
                "CLAUDE_CONFIG_DIR".into(),
                dir.to_string_lossy().to_string(),
            ));
            remove.extend(OVERRIDING);
        }
        Kind::ApiKey => {
            let key = secret::get(id).ok_or_else(|| {
                format!(
                    "no API key stored for {}. Open the accounts list and press l on it.",
                    account.name
                )
            })?;
            set.push(("ANTHROPIC_API_KEY".into(), key));
            remove.extend([
                "ANTHROPIC_AUTH_TOKEN",
                "CLAUDE_CODE_OAUTH_TOKEN",
                "CLAUDE_CONFIG_DIR",
            ]);
        }
    }
    let names: Vec<&str> = set.iter().map(|(k, _)| k.as_str()).collect();
    set.push((ENV_SET.into(), names.join(",")));
    set.push((ENV_ID.into(), id.to_string()));
    Ok((set, remove))
}

/// The launcher's arguments for a session the list moved here (`run
/// --moved`): the start options and model from the move's hand-over, when
/// it is there for this conversation; otherwise as given, with a note.
/// Also what the session's note keeps of its start options: `None` when
/// they are not known (the hand-over was missing, or did not know them).
fn moved_args(args: Vec<String>) -> (Vec<String>, Option<Carried>) {
    let pane = std::env::var("HERDR_PANE_ID")
        .ok()
        .filter(|_| herdr::inside());
    let result = match &pane {
        Some(pane) => crate::sessions::take_hand_over(pane, &args),
        None => Err("it runs outside Herdr"),
    };
    match result {
        Ok(h) => {
            // Its own `--resume` is no start option the user gave; what the
            // first start dropped is named again instead.
            let carried = h.dropped.map(|dropped| Carried {
                options: crate::carry::carried(&h.args, None).options,
                dropped,
            });
            (h.args, carried)
        }
        Err(why) => {
            eprintln!(
                "herdr-multiaccount: the session's start options and model were not carried over ({why}); it starts without them."
            );
            (args, None)
        }
    }
}

pub fn run(args: Vec<String>, moved: bool) -> i32 {
    let (args, carried) = if moved {
        moved_args(args)
    } else {
        // What a move of this session carries over (`carry.rs`).
        let cwd = std::env::current_dir().ok();
        let c = crate::carry::carried(&args, cwd.as_deref());
        (args, Some(c))
    };
    let Some(claude) = find_claude() else {
        eprintln!("herdr-multiaccount: claude was not found on PATH");
        return 127;
    };
    let config = Config::load(&paths::config_dir());
    let store = Store::load();
    let twins = login::twins(&store, &login::all(&store));
    let usage = load_usage_with(&store, &twins);
    let (wanted, source) = wanted(&store);
    let check = |id: &str| usable(&store, id);
    // Each account is asked about at most once per start.
    let known = std::cell::RefCell::new(HashMap::<String, bool>::new());
    let is_signed_in = |id: &str| {
        if let Some(&v) = known.borrow().get(id) {
            return v;
        }
        let v = signed_in(&store, id);
        known.borrow_mut().insert(id.to_string(), v);
        v
    };
    use std::io::IsTerminal;
    let terminal = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let may_ask = may_ask(terminal, &source);
    let now = time::now();
    let mut picked = pick(
        &store,
        &config,
        &usage,
        &check,
        &is_signed_in,
        wanted.clone(),
        source.clone(),
        now,
        may_ask,
    );
    // A claude.ai sign-in would sign out a main login that is a Console
    // profile; that check takes a second, so only after a yes.
    let mut console = false;
    // The account signed in just now: its sign-in already named a twin.
    let mut signed_in_now: Option<String> = None;
    if let Pick::Ask(c) = &picked {
        let name = store.name_of(&c.wanted);
        if ask_yes(&format!("{name} is not signed in. Sign in now?")) {
            if info::main_uses_profile() {
                console = true;
                eprintln!("herdr-multiaccount: {}", console_note(&name));
            } else if sign_in_here(&store, &c.wanted) {
                known.borrow_mut().insert(c.wanted.clone(), true);
                signed_in_now = Some(c.wanted.clone());
            }
        }
        picked = pick(
            &store,
            &config,
            &usage,
            &check,
            &is_signed_in,
            wanted,
            source,
            now,
            false,
        );
    }
    let choice = match picked {
        Pick::Start(c) => c,
        Pick::Ask(c) | Pick::Stop(c) => {
            eprintln!(
                "herdr-multiaccount: {}",
                signed_out_stop(&store.name_of(&c.wanted), console)
            );
            return 1;
        }
    };

    if choice.signed_out && choice.moved.is_none() {
        eprintln!(
            "herdr-multiaccount: {}",
            signed_out_moved(&store.name_of(&choice.wanted), &store.name_of(&choice.id))
        );
    }
    if let Some(limit) = &choice.moved {
        eprintln!(
            "herdr-multiaccount: {} is at its {} limit ({:.0}%, resets in {}); this session uses {}.",
            store.name_of(&choice.wanted),
            limit.window,
            limit.used,
            time::span(limit.resets_at - time::now()),
            store.name_of(&choice.id)
        );
    }

    // A /login inside one of its sessions puts another login into the
    // account's folder; it starts anyway, but says so. Only to a person at
    // the terminal: not in starts nested inside a session (headless runs,
    // subagents) or run by scripts.
    if let Some(account) = store.account(&choice.id) {
        if account.kind == Kind::Subscription
            && choice.source != Source::Inherited
            && std::io::stderr().is_terminal()
            && signed_in_now.as_deref() != Some(&choice.id)
        {
            let same: Vec<String> = twins
                .get(&choice.id)
                .map(|ids| ids.iter().map(|id| store.name_of(id)).collect())
                .unwrap_or_default();
            if let Some(note) = login::shared_login_note(&account.name, &same) {
                eprintln!("herdr-multiaccount: {note}");
            }
        }
    }

    let mut cmd = Command::new(&claude);
    cmd.args(&args);
    clean_env(&mut cmd);
    // A named account is for this start only; sessions inside it inherit
    // the account through ENV_ID and may still fall back.
    cmd.env_remove(ENV_USE);
    // The folder the session runs on, as the environment hands it over.
    let config_dir = match session_env(&store, &choice.id) {
        Ok((set, remove)) => {
            for v in remove {
                cmd.env_remove(v);
            }
            let dir = set
                .iter()
                .find(|(k, _)| k == "CLAUDE_CONFIG_DIR")
                .map(|(_, v)| PathBuf::from(v));
            for (k, v) in set {
                cmd.env(k, v);
            }
            dir
        }
        Err(e) => {
            eprintln!("herdr-multiaccount: {e}");
            return 1;
        }
    };

    // Label the pane in Herdr's sidebar: only for the session the user
    // started there, not for ones Claude Code starts inside it.
    if tells_in_herdr(
        herdr::inside(),
        &choice.source,
        std::io::stdin().is_terminal(),
    ) {
        // Once for every session on the old folder, before its first prompt.
        let notice = store
            .account(&choice.id)
            .zip(config_dir)
            .and_then(|(a, dir)| old_folder_notice(a.kind, &dir, &mirror::home_of(&a.id), &a.name));
        if let Some((title, body)) = notice {
            herdr::notify(&title, &body);
        }
        if let Ok(pane) = std::env::var("HERDR_PANE_ID") {
            herdr::tag_pane(
                &pane,
                &store.name_of(&choice.id),
                &choice.id,
                std::process::id(),
            );
            // Herdr does not hand labels back, so the list reads this.
            crate::sessions::record(
                &pane,
                &choice.id,
                note_wanted(&choice),
                std::process::id(),
                carried.as_ref(),
            );
        }
    }

    use std::os::unix::process::CommandExt;
    let err = cmd.exec();
    eprintln!(
        "herdr-multiaccount: could not start {}: {err}",
        claude.display()
    );
    126
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Account, MAIN_ID};
    use serde_json::json;

    const NOW: i64 = 1_794_225_600;

    #[test]
    fn run_within_stops_what_does_not_end() {
        let started = std::time::Instant::now();
        let out = run_within(
            Command::new("sh").args(["-c", "sleep 30"]),
            std::time::Duration::from_millis(300),
        )
        .unwrap();
        assert_eq!(out, None);
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        let out = run_within(
            Command::new("sh").args(["-c", "echo ready"]),
            std::time::Duration::from_secs(10),
        )
        .unwrap();
        assert_eq!(out.as_deref(), Some("ready\n"));
        // It ends, but leaves something behind that holds its output open:
        // no answer, and what it left behind is stopped too.
        let dir = std::env::temp_dir().join(format!("ma-run-within-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pid_file = dir.join("pid");
        let started = std::time::Instant::now();
        let out = run_within(
            Command::new("sh").args([
                "-c",
                &format!("sleep 30 & echo $! > '{}'; echo ready", pid_file.display()),
            ]),
            std::time::Duration::from_millis(500),
        )
        .unwrap();
        assert_eq!(out, None);
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        let left = std::fs::read_to_string(&pid_file).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(still_runs(std::process::id()));
        let gone = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while still_runs(left.trim().parse().unwrap()) {
            assert!(
                std::time::Instant::now() < gone,
                "the leftover sleep still runs"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        // What cannot start is an error, not an answer.
        assert!(run_within(
            &mut Command::new("/nonexistent/claude"),
            std::time::Duration::from_secs(1)
        )
        .is_err());
    }

    /// The group of a running `sh -c <script>` in `RUNNING`, waiting up to
    /// `wait` for it to show up. macOS' `sh` replaces itself with a script of
    /// one command, whose process then shows as that command without `sh -c`,
    /// so both forms count (#42).
    fn noted(script: &str, wait: std::time::Duration) -> Option<u32> {
        let until = std::time::Instant::now() + wait;
        loop {
            let ids = RUNNING.lock().unwrap().clone();
            let mine = ids.into_iter().find(|id| {
                let out = Command::new("ps")
                    .args(["-o", "args=", "-p", &id.to_string()])
                    .output()
                    .unwrap();
                let args = String::from_utf8_lossy(&out.stdout);
                let args = args.trim();
                args == script || args == format!("sh -c {script}")
            });
            if mine.is_some() || std::time::Instant::now() >= until {
                return mine;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn only_read_only_calls_are_stopped_with_the_list() {
        // A sign-out's logout or a limit reading runs through `run_within`:
        // never noted, so a list that closes never stops it half-way.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", "sleep 2; echo logged-out"]);
            let _ = tx.send(run_within(&mut cmd, std::time::Duration::from_secs(20)));
        });
        // It runs (its output comes after 2 seconds) but is not noted.
        assert_eq!(
            noted(
                "sleep 2; echo logged-out",
                std::time::Duration::from_secs(1)
            ),
            None
        );
        let out = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(out.unwrap().as_deref(), Some("logged-out\n"));
    }

    #[test]
    fn a_closing_list_can_stop_what_still_runs() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", "sleep 30"]);
            let _ = tx.send(run_stoppable_within(
                &mut cmd,
                std::time::Duration::from_secs(60),
            ));
        });
        // Its group is noted while it runs. Only this one is stopped here:
        // `stop_running` would stop other tests' calls too.
        let id = noted("sleep 30", std::time::Duration::from_secs(10)).expect("never noted");
        let started = std::time::Instant::now();
        stop_group(id);
        assert!(rx.recv_timeout(std::time::Duration::from_secs(10)).is_ok());
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        // And taken off the list once it returned.
        assert!(!RUNNING.lock().unwrap().contains(&id));
    }

    /// Whether `pid` still runs: a zombie (state Z), which nobody may reap
    /// in a container without an init, counts as stopped.
    fn still_runs(pid: u32) -> bool {
        let out = Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .unwrap();
        let state = String::from_utf8_lossy(&out.stdout);
        let state = state.trim();
        !state.is_empty() && !state.starts_with('Z')
    }

    fn store() -> Store {
        let mut s = Store::default();
        for (id, fb) in [("a", true), ("b", false), ("c", true)] {
            s.accounts.push(Account {
                id: id.into(),
                name: id.to_uppercase(),
                kind: Kind::Subscription,
                sso: false,
                fallback: fb,
            });
        }
        s.active = "a".into();
        s
    }

    fn full(pct: f64) -> Usage {
        let mut u = Usage::default();
        u.record(
            &json!({"rate_limits": {"five_hour": {"used_percentage": pct, "resets_at": NOW + 600}}}),
            NOW,
        );
        u
    }

    #[test]
    fn stays_when_not_at_limit() {
        let s = store();
        let usage: HashMap<String, Usage> = [("a".to_string(), full(50.0))].into();
        let c = choose(
            &s,
            &Config::default(),
            &usage,
            &|_| true,
            "a".into(),
            Source::Active,
            NOW,
        );
        assert_eq!(c.id, "a");
        assert!(c.moved.is_none());
    }

    #[test]
    fn moves_to_next_skipping_excluded_and_full() {
        let s = store();
        // b is out of fallback, c is full: wraps around to main.
        let usage: HashMap<String, Usage> =
            [("a".to_string(), full(97.0)), ("c".to_string(), full(99.0))].into();
        let c = choose(
            &s,
            &Config::default(),
            &usage,
            &|_| true,
            "a".into(),
            Source::Active,
            NOW,
        );
        assert_eq!(c.id, "main");
        assert_eq!(c.moved.unwrap().window, "5-hour");
        // Once the window has reset, a is used again.
        let later = choose(
            &s,
            &Config::default(),
            &usage,
            &|_| true,
            "a".into(),
            Source::Active,
            NOW + 601,
        );
        assert_eq!(later.id, "a");
    }

    #[test]
    fn fallback_follows_the_newest_limits_of_twins() {
        use crate::probe::{Probed, Reading};
        let s = store();
        let twins: HashMap<String, Vec<String>> = [
            ("a".to_string(), vec!["c".to_string()]),
            ("c".to_string(), vec!["a".to_string()]),
        ]
        .into();
        // a answered with low numbers, then its new session made a call
        // without limits after c's check, which says full.
        let mut a = Usage::default();
        a.record(
            &json!({"session_id": "s1", "cost": {"total_cost_usd": 1.0},
                "rate_limits": {"five_hour": {"used_percentage": 20.0, "resets_at": NOW + 600}}}),
            NOW - 100,
        );
        a.record(&json!({"session_id": "s2"}), NOW + 10);
        let mut c = Usage::default();
        let full = Probed {
            used: 99.0,
            resets_at: Some(NOW + 600),
        };
        c.record_probe(
            &Reading {
                five_hour: Some(full),
                seven_day: None,
            },
            NOW,
        );
        let mut usage: HashMap<String, Usage> = [("a".to_string(), a), ("c".to_string(), c)].into();
        login::share_limits(&mut usage, &twins);
        let chosen = choose(
            &s,
            &Config::default(),
            &usage,
            &|_| true,
            "a".into(),
            Source::Active,
            NOW + 20,
        );
        assert_eq!(chosen.id, "main", "a and c share c's full reading");
    }

    #[test]
    fn never_moves_to_the_same_login() {
        let s = store();
        // c has the same login as a and no reading of its own; a is full.
        let twins: HashMap<String, Vec<String>> = [
            ("a".to_string(), vec!["c".to_string()]),
            ("c".to_string(), vec!["a".to_string()]),
        ]
        .into();
        let mut usage: HashMap<String, Usage> = [("a".to_string(), full(97.0))].into();
        login::share_limits(&mut usage, &twins);
        let c = choose(
            &s,
            &Config::default(),
            &usage,
            &|_| true,
            "a".into(),
            Source::Active,
            NOW,
        );
        assert_eq!(c.id, "main", "c is the same full login, so it is skipped");
        // Wanting c itself also moves on: its twin's reading says full.
        let c = choose(
            &s,
            &Config::default(),
            &usage,
            &|_| true,
            "c".into(),
            Source::Active,
            NOW,
        );
        assert_eq!(c.id, "main");
    }

    #[test]
    fn explicit_and_off_never_move() {
        let s = store();
        let usage: HashMap<String, Usage> = [("a".to_string(), full(100.0))].into();
        let c = choose(
            &s,
            &Config::default(),
            &usage,
            &|_| true,
            "a".into(),
            Source::Explicit,
            NOW,
        );
        assert_eq!(c.id, "a");
        let off = Config {
            fallback: false,
            ..Config::default()
        };
        let c = choose(&s, &off, &usage, &|_| true, "a".into(), Source::Active, NOW);
        assert_eq!(c.id, "a");
    }

    #[test]
    fn stays_when_nothing_is_free() {
        let s = store();
        let usage: HashMap<String, Usage> = [("a".to_string(), full(100.0))].into();
        let c = choose(
            &s,
            &Config::default(),
            &usage,
            &|id| id == "a",
            "a".into(),
            Source::Active,
            NOW,
        );
        assert_eq!(c.id, "a");
        assert!(c.moved.is_none());
    }

    /// `pick` with fallback on, readings `usage`, and the accounts in
    /// `out` signed out.
    fn pick_with(
        config: &Config,
        usage: &HashMap<String, Usage>,
        out: &[&str],
        wanted: &str,
        source: Source,
        may_ask: bool,
    ) -> Pick {
        let s = store();
        pick(
            &s,
            config,
            usage,
            &|_| true,
            &|id| !out.contains(&id),
            wanted.into(),
            source,
            NOW,
            may_ask,
        )
    }

    fn started(p: Pick) -> Choice {
        match p {
            Pick::Start(c) => c,
            other => panic!("expected a start, got {other:?}"),
        }
    }

    #[test]
    fn signed_in_wanted_account_starts_as_before() {
        let c = started(pick_with(
            &Config::default(),
            &HashMap::new(),
            &[],
            "a",
            Source::Active,
            true,
        ));
        assert_eq!(c.id, "a");
        assert!(c.moved.is_none() && !c.signed_out);
    }

    #[test]
    fn signed_out_wanted_account_asks_where_it_may() {
        for source in [
            Source::Active,
            Source::Space("Work".into()),
            Source::Explicit,
        ] {
            let p = pick_with(
                &Config::default(),
                &HashMap::new(),
                &["a"],
                "a",
                source,
                true,
            );
            assert!(matches!(p, Pick::Ask(ref c) if c.wanted == "a"), "{p:?}");
        }
    }

    #[test]
    fn only_a_watched_terminal_asks() {
        assert!(may_ask(true, &Source::Active));
        assert!(may_ask(true, &Source::Explicit));
        assert!(may_ask(true, &Source::Space("Work".into())));
        // Nested starts and starts without a terminal never wait for an answer.
        assert!(!may_ask(true, &Source::Inherited));
        assert!(!may_ask(false, &Source::Active));
        assert!(!may_ask(false, &Source::Explicit));
    }

    #[test]
    fn signed_out_falls_back_to_the_next_signed_in_account() {
        let c = started(pick_with(
            &Config::default(),
            &HashMap::new(),
            &["a"],
            "a",
            Source::Active,
            false,
        ));
        // b is kept out of fallback; c is the next one and signed in.
        assert_eq!(c.id, "c");
        assert!(c.signed_out);
        assert!(c.moved.is_none());
        assert_eq!(
            note_wanted(&c),
            None,
            "no reminder to go back to a signed-out account"
        );
    }

    #[test]
    fn fallback_skips_signed_out_full_and_kept_out_accounts() {
        // c still has a login in its folder (usable) but is signed out.
        let c = started(pick_with(
            &Config::default(),
            &HashMap::new(),
            &["a", "c"],
            "a",
            Source::Active,
            false,
        ));
        assert_eq!(c.id, "main", "everything else is signed out or kept out");
        // c signed in but full: skipped too.
        let usage: HashMap<String, Usage> = [("c".to_string(), full(99.0))].into();
        let c = started(pick_with(
            &Config::default(),
            &usage,
            &["a"],
            "a",
            Source::Active,
            false,
        ));
        assert_eq!(c.id, "main");
        // Nested starts fall back the same way.
        let c = started(pick_with(
            &Config::default(),
            &HashMap::new(),
            &["a"],
            "a",
            Source::Inherited,
            false,
        ));
        assert_eq!(c.id, "c");
    }

    #[test]
    fn stops_when_no_account_may_take_it() {
        // Named starts never move, also after a "no".
        let p = pick_with(
            &Config::default(),
            &HashMap::new(),
            &["a"],
            "a",
            Source::Explicit,
            false,
        );
        assert!(matches!(p, Pick::Stop(ref c) if c.id == "a"), "{p:?}");
        // Fallback off.
        let off = Config {
            fallback: false,
            ..Config::default()
        };
        let p = pick_with(&off, &HashMap::new(), &["a"], "a", Source::Active, false);
        assert!(matches!(p, Pick::Stop(_)), "{p:?}");
        // Everyone else signed out (b is out of fallback anyway).
        let p = pick_with(
            &Config::default(),
            &HashMap::new(),
            &["a", "c", "main"],
            "a",
            Source::Active,
            false,
        );
        assert!(matches!(p, Pick::Stop(_)), "{p:?}");
    }

    #[test]
    fn a_limit_move_never_lands_on_a_signed_out_account() {
        let usage: HashMap<String, Usage> = [("a".to_string(), full(97.0))].into();
        // c is next but signed out: main takes it, for the limit.
        let c = started(pick_with(
            &Config::default(),
            &usage,
            &["c"],
            "a",
            Source::Active,
            true,
        ));
        assert_eq!(c.id, "main");
        assert_eq!(c.moved.as_ref().unwrap().window, "5-hour");
        assert!(!c.signed_out);
        assert_eq!(note_wanted(&c), Some("a"), "the reminder to go back stays");
        // A full account that is also signed out still moves for the limit,
        // without asking.
        let c = started(pick_with(
            &Config::default(),
            &usage,
            &["a"],
            "a",
            Source::Active,
            true,
        ));
        assert_eq!(c.id, "c");
        assert!(c.moved.is_some());
        assert_eq!(
            note_wanted(&c),
            None,
            "no reminder to go back to an account that is signed out too"
        );
    }

    #[test]
    fn a_fresh_check_by_the_list_spares_claude_codes_own() {
        let asked = std::cell::Cell::new(0);
        let live = |answer: &'static str| {
            let asked = &asked;
            move || {
                asked.set(asked.get() + 1);
                Some(answer.to_string())
            }
        };
        let signed_out = "Not logged in. Run claude auth login.\n";
        let signed_in = "Login method: Claude Max Account\nEmail: alex@example.com\n";
        // Fresh "signed in" from the list: Claude Code is not asked.
        assert!(folder_signed_in(true, || true, live(signed_out)));
        assert_eq!(asked.get(), 0);
        // None (old, missing, other folder, signed out): asked live.
        assert!(folder_signed_in(true, || false, live(signed_in)));
        assert!(!folder_signed_in(true, || false, live(signed_out)));
        assert_eq!(asked.get(), 2);
        // The folder's config lost its login (`/logout` in a session): no
        // reuse and no live check, it is signed out.
        assert!(!folder_signed_in(
            false,
            || panic!("no need to read the list's check"),
            live(signed_in)
        ));
        assert_eq!(asked.get(), 2);
    }

    #[test]
    fn main_and_api_key_accounts_are_not_checked() {
        let mut s = store();
        s.accounts.push(Account {
            id: "key".into(),
            name: "Key".into(),
            kind: Kind::ApiKey,
            sso: false,
            fallback: true,
        });
        assert!(signed_in(&s, MAIN_ID));
        assert!(signed_in(&s, "key"));
        assert!(!signed_in(&s, "nobody"));
    }

    #[test]
    fn only_yes_is_yes() {
        for yes in ["y", "Y", "yes", " YES \r"] {
            assert!(is_yes(yes), "{yes:?}");
        }
        for no in ["", "n", "no", "ja", "yy", "\u{4}"] {
            assert!(!is_yes(no), "{no:?}");
        }
    }

    #[test]
    fn messages_name_the_ways_out() {
        let stop = signed_out_stop("Work", false);
        assert!(stop.contains("Work is not signed in"), "{stop}");
        assert!(stop.contains("l in the accounts list"), "{stop}");
        assert!(
            stop.contains("HERDR_MULTIACCOUNT_USE=main claude"),
            "{stop}"
        );
        // With a Console main login, the list cannot sign Work in either.
        let console_stop = signed_out_stop("Work", true);
        assert!(!console_stop.contains("accounts list"), "{console_stop}");
        assert!(
            console_stop.contains("HERDR_MULTIACCOUNT_USE=main claude"),
            "{console_stop}"
        );
        let moved = signed_out_moved("Work", "Personal");
        assert!(
            moved.starts_with("Work is not signed in; this session uses Personal."),
            "{moved}"
        );
        assert!(moved.contains("Sign Work in with l"), "{moved}");
        let console = console_note("Work");
        assert!(
            console.contains("Console sign-in without an API key"),
            "{console}"
        );
        assert!(console.contains("claude auth login --console"), "{console}");
    }

    #[test]
    fn a_session_on_the_old_folder_says_to_sign_in_again() {
        let home = std::path::Path::new("/x/homes/work");
        let note = start_note(home, home, "Work").unwrap();
        assert!(note.contains("press l on Work to sign in again"), "{note}");
        assert!(
            note.contains("asks before every edit in ~/.claude"),
            "{note}"
        );
        assert_eq!(start_note(&home.join(".claude"), home, "Work"), None);
        assert!(note.contains("(skills, CLAUDE.md, memory)"), "{note}");
    }

    #[test]
    fn a_session_on_the_old_folder_is_told_in_herdr() {
        let home = std::path::Path::new("/x/homes/work");
        let (title, body) = old_folder_notice(Kind::Subscription, home, home, "Work").unwrap();
        assert!(title.contains("Work"), "names the account: {title}");
        for part in [
            "~/.claude",
            "skills",
            "CLAUDE.md",
            "memory",
            "press l on Work",
        ] {
            assert!(body.contains(part), "{part}: {body}");
        }
        assert!(body.contains("accounts list"), "{body}");
    }

    #[test]
    fn no_herdr_notice_off_the_old_folder() {
        let home = std::path::Path::new("/x/homes/work");
        let new = home.join(mirror::NEW);
        assert_eq!(
            old_folder_notice(Kind::Subscription, &new, home, "Work"),
            None
        );
        // The main login and API keys have no folder of the plugin's.
        let main = std::path::Path::new("/x/homes/main");
        assert_eq!(old_folder_notice(Kind::Main, main, main, "Main"), None);
        let key = std::path::Path::new("/x/homes/key");
        assert_eq!(old_folder_notice(Kind::ApiKey, key, key, "Key"), None);
    }

    #[test]
    fn only_the_session_the_user_started_tells_in_herdr() {
        assert!(tells_in_herdr(true, &Source::Active, true));
        assert!(tells_in_herdr(true, &Source::Explicit, true));
        assert!(tells_in_herdr(true, &Source::Space("Work".into()), true));
        // A start inside a running session (a subagent, a headless run)
        // belongs to a session that was told already.
        assert!(!tells_in_herdr(true, &Source::Inherited, true));
        assert!(!tells_in_herdr(true, &Source::Active, false));
        assert!(!tells_in_herdr(false, &Source::Active, true));
    }

    #[test]
    fn signing_in_again_ends_the_herdr_notice() {
        let root = std::env::temp_dir().join(format!("hm-old-notice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("homes").join("work");
        std::fs::create_dir_all(&home).unwrap();
        let signed_in = r#"{"oauthAccount":{"emailAddress":"alex@example.com"}}"#;
        // Signed in only on the old folder by version 1.0.0.
        std::fs::write(home.join(".claude.json"), signed_in).unwrap();
        let dir = mirror::folder_in(&home);
        assert!(old_folder_notice(Kind::Subscription, &dir, &home, "Work").is_some());
        // Signed in again with l: the new folder, and no notice.
        let new = home.join(mirror::NEW);
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join(".claude.json"), signed_in).unwrap();
        let dir = mirror::folder_in(&home);
        assert_eq!(dir, new);
        assert_eq!(
            old_folder_notice(Kind::Subscription, &dir, &home, "Work"),
            None
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_that_stays_separate_says_what_to_do() {
        let dir = std::path::Path::new("/x/homes/work/.claude");
        let line = separate_note("skills", "Work", dir);
        assert!(line.contains("skills in the Work folder"), "{line}");
        assert!(line.contains("/x/homes/work/.claude/skills"), "{line}");
        assert!(line.contains("into ~/.claude/skills"), "{line}");
        assert!(line.contains("the next start links it"), "{line}");
    }
}
