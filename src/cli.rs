//! The command line, for scripts and AI agents: `VibeSpace-cli.exe <command> [arguments]`
//! (contract 2, the same in every VibeWare app), a console program beside the window's exe. It
//! answers with exactly one JSON document on stdout and an exit code, and does nothing else: no
//! window, dialog, tray, elevation, release-list check or prefs write. VibeSpace's command line is
//! read-only: it lists the drives, scans a folder with the window's own scanner (`scan::scan`,
//! the same walker and the same rules for links, cloud placeholders, hard links, compressed and
//! sparse files and folders it cannot read) and builds the window's lists from the tree it made
//! (folders, types, largest files, the CSV), and it reads the move journal (`moves`). Deleting and
//! move-and-link stay the window's. The files it writes are `--out`'s and `--csv`'s.
//!
//! The family's shared plumbing does the rest (`cli_core`: the command table below is what the
//! parser takes and what `help` says, the envelope, `--out` and `--csv` checked before any work,
//! the panic document; `cli_guard`: the path rule and the writers). This file is VibeSpace's
//! commands, their bodies and their sentences.
//!
//! What it reads of the app's own data, read-only: the move journal (its folder held as the app's
//! own through `cli_guard::own_folder`, each file opened as itself and judged by the window's own
//! parser: `read_moves`; never the window's reader, never its lock), and prefs.json's `recent`
//! list, only to know which servers the person scans (a share path elsewhere is refused before
//! anything opens it: `cli_guard`, rule F13).
//!
//! VibeSpace-cli.exe's `main` (src/bin/vibespace-cli.rs) hands over its arguments and the real
//! services (`Services::real`) and exits with the code `run` gives back; the tests hand over fakes.
//!
//! An error's `message` is always one of the fixed sentences here or in `cli_core`: what the
//! caller typed and what came from the disk goes beside it, in `path`, `value`, `detail`, `state`
//! and `lossy`.

use crate::cli_core::{self as core, Arg, Call, Cmd, Def, Failure, Opt, Outcome, Type, lossy, lossy_os, pct};
use crate::cli_guard::{self as guard, AtError, Checked, Places, Protected, ReadRefusal, Refusal, WalkRefusal};
use crate::drives::{Drive, Info, Kind};
use crate::relocate::journal::{MAX_JOURNAL, Phase, Record, Unreadable as BadJournal, parse as parse_journal};
use crate::scan::Done;
use crate::tree::{self, Metric, NONE, Tree};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

pub use crate::cli_core::{CONTRACT, Usage};
pub use crate::cli_guard::Probe;


/// How long `drives` waits for the drives to answer: a network drive whose server is gone takes
/// ~21 s to say so, and a script must not wait for ever on one that never does.
pub const DRIVE_WAIT: Duration = Duration::from_secs(30);
/// How many of the folders a scan could not read are named (all are counted).
const UNREADABLE_NAMED: usize = 20;
/// A panic's one sentence (`internal`): nothing of the panic's own text, which may hold anything.
pub const INTERNAL: &str = "Something went wrong inside VibeSpace; this is a bug.";
/// Every `note` a scan can give: the window's tag words for a finished scan (`view::tag`).
pub const NOTE_VALUES: [&str; 10] = ["no access", "could not be read in full", "not read", "link, not followed", "link", "hard link, counted once", "online only, not listed", "online only", "compressed", "sparse"];
/// A scan's time limit unless `--max` says otherwise: under the two minutes an agent's command
/// usually gets, so a whole drive or a slow share answers with what was counted (`partial`)
/// instead of being killed with nothing. The table's default for `--max` says the same.
pub const MAX_DEFAULT: Duration = Duration::from_secs(110);
/// How long a scan stopped at its limit gets to hand back its tree before the answer goes out
/// without it (a share that does not answer keeps a call waiting ~21 s).
const STOP_GRACE: Duration = Duration::from_secs(5);
/// The most folder rows `tree` holds, however `--depth` and `--top` are set; the rest is in `rest`
/// entries and `truncated` says so.
pub const TREE_ROWS: usize = 2000;
/// The most `--ext` values in one scan.
const EXT_MAX: usize = 32;
/// `moves --limit`: default and ceiling.
const MOVES_LIMIT: u32 = 50;
/// The most entries of the move journal folder looked at (the guard's own prune ceiling): the
/// window keeps one file per move, so a folder holding more is not one it keeps, and is not read.
const JOURNAL_ENTRIES: usize = 100_000;
/// The most of prefs.json read (the window's own is a few hundred bytes) and of its `recent`
/// entries looked at (the window keeps 8).
const PREFS_CAP: u64 = 1 << 20;
const RECENT_MAX: usize = 64;
/// The lists' defaults: a tree 2 levels deep, each folder's 15 biggest, the 20 largest files, the
/// 15 biggest types.
const DEPTH: u32 = 2;
const TOP: u32 = 15;
const FILES: u32 = 20;
const TYPES: u32 = 15;

// ---------- the command table: what the parser takes and what help says ----------

/// The list options' ceilings: the window's 1 000 largest for files and types, a tree 16 levels
/// deep.
const LISTS: Type = Type::Number { min: 0, max: 1000 };

const DRIVES: Cmd = Cmd {
    name: "drives",
    purpose: "List every drive with its label, file system, size, free space and kind, as VibeSpace's first screen does.",
    examples: &["drives", "drives --out drives.json --overwrite"],
    result: "drives [ { root, kind, label, file_system, total_bytes, free_bytes, error } ], in drive-letter order. kind is fixed, removable, network, optical, ram or unknown. free_bytes is the space this user can use. A drive that could not say (no disc, a network drive whose server is gone, no answer within 30 s) has null for label, file_system and both sizes and the reason in error; error is null otherwise. label is \"\" for a drive without one.",
    ..Cmd::EMPTY
};

const SCAN: Cmd = Cmd {
    name: "scan",
    purpose: "Scan a folder or a whole drive with VibeSpace's scanner and say what takes the room: the biggest folders as a tree, the largest files and the file types. Read-only; stops at a time limit with what it counted.",
    args: &[Arg {
        name: "folder",
        ty: Type::Path,
        required: true,
        many: false,
        meaning: "The folder or drive to scan (C:\\ or C:, D:\\Photos, or \\\\server\\share\\folder on a server this PC already uses: see the notes), exactly as named: a name that ends in a dot or a space is that folder, and a path from this command's own answer reaches the same folder again. A file stands for the folder it is in. A path starting with - is read as an option: write .\\-name instead.",
    }],
    options: &[
        Opt::value("--depth", Type::Number { min: 1, max: 16 }, Def::Num(DEPTH as u64), "How many levels of folders the tree goes down (1: only the scanned folder's own subfolders)."),
        Opt::value("--top", LISTS, Def::Num(TOP as u64), "How many of each folder's biggest subfolders are listed; the others are summed in one rest entry. However --depth and --top are set, the tree holds at most 2000 folders (listed level by level, biggest first); past that, truncated is true."),
        Opt::value("--files", LISTS, Def::Num(FILES as u64), "How many of the largest files are listed."),
        Opt::value("--types", LISTS, Def::Num(TYPES as u64), "How many file types (extensions) are listed, biggest first."),
        Opt::value("--metric", Type::Words(&["disk", "size"]), Def::Text("disk"), "What everything is sorted by and what share_pct is a share of: disk is the room on the disk (what deleting would free), size is what the files hold."),
        Opt {
            name: "--ext",
            kind: core::Kind::Repeat(EXT_MAX),
            ty: Type::Text("file type"),
            default: Def::None,
            meaning: "Only files of this type in largest_files (mp4 or .mp4, any case; . alone for files without an extension), and ext_totals with each asked type's count, sizes and share. types still lists every type.",
        },
        Opt::value(
            "--csv",
            Type::File(&[".csv"]),
            Def::None,
            "Also save the window's \"Save the 1 000 largest as CSV\" of this scan to that file: the 1 000 largest folders and files with exact bytes, in this user's list separator, UTF-8 with a BOM, a path a spreadsheet would run as a formula starting with an apostrophe. --ext does not filter it. The same rules as --out (but the name ends in .csv), checked before the scan, and never the same file as --out. Written also when the scan stopped at --max (it then holds what was counted, as the window's export of a cancelled scan). csv_file in the result names it once written.",
        ),
        Opt::value(
            "--max",
            Type::Duration { min_ms: 1000, max_ms: 24 * 3_600_000 },
            Def::Text("110s"),
            "The scan's time limit. A scan still going then stops and answers with what it counted: ok false, error.code partial, the result kept with cancelled true (exit 1). The default stays under the two minutes a caller's command often gets.",
        ),
    ],
    examples: &["scan D:\\Downloads", "scan D:\\ --depth 1 --top 10 --files 50 --types 0", "scan D:\\ --ext mp4 --ext mkv --files 30 --csv D:\\space.csv", "scan \"D:\\My Projects\" --metric size --max 5m --out scan.json"],
    result: "summary (sizes, counts and shares in plain words; never a file or folder name), root (the folder scanned; a file given becomes its folder), metric, volume { root, kind (fixed, network, other or unknown), file_system, free_bytes, total_bytes } (the drive the folder is on, free_bytes the space this user can use), totals { bytes, on_disk_bytes, files, folders }, elapsed_ms, max_ms (the time limit), cancelled (true: stopped at the time limit, see --max), hard_links_counted_once (false on network drives and file systems without trusted file ids: there a hard-linked file counts each time), unreadable { count, first [ { path, reason } ] } (count: every folder it could not read; up to 20 named; reason is no access or could not be read in full), not_reached_folders (folders found but never read because the scan stopped at its time limit; 0 when it did not), online_only_folders (cloud placeholders that are not on this disk, never listed: listing them would download), tree [ { name, path, bytes, on_disk_bytes, files, folders, share_pct, note, children } | { rest { count, unknown, bytes, on_disk_bytes } } ], truncated (the 2000-folder budget cut the tree), largest_files [ { name, path, bytes, on_disk_bytes, modified, note } ], largest_files_total (how many files there were to choose from: every file, or with --ext the files of those types), ext_totals [ { ext, files, bytes, on_disk_bytes, share_pct } ] (with --ext only), types [ { ext, files, bytes, on_disk_bytes, share_pct, largest { name, path } } ], types_total (how many types the scan found), csv_file (with --csv, once written). share_pct is a folder's share of the folder it is in (in types and ext_totals: of the whole scan), by the metric. files and folders count everything under a folder at any depth, every name of a hard-linked file included; its bytes count such a file once. children is null below --depth, for folders not gone into, and for folders the 2000-folder budget did not reach (truncated is then true); [] for a folder with no subfolders. A folder it could not read has null sizes, counts and share. note is null or one of note_values, the window's words (links and junctions are never followed: they count 0; a hard link, counted once, adds 0 bytes). ext is lower case without the dot, \"\" for files without one. modified is local time with its offset, null when unknown. rest sums the sizes of the cut folders that are known; unknown counts the cut folders whose size is not known, and its sizes are null when none is known.",
    values: &[("note", &NOTE_VALUES)],
    ..Cmd::EMPTY
};

const MOVES: Cmd = Cmd {
    name: "moves",
    purpose: "List the folders VibeSpace moved to another drive (its move journal), and any move or move back that did not finish. Read-only: it never finishes, puts back or forgets a move (the window does that).",
    options: &[core::limit(1, 1000, MOVES_LIMIT as u64, "How many moves, and how many unreadable journal files, are listed at most.")],
    examples: &["moves", "moves --limit 10 --out moves.json"],
    result: "summary (counts in plain words), moves [ { id, state, phase, folder, target, files, bytes, started } ] (moves not finished first, then the newest), moves_total, unreadable [ { file, why } ] (journal files that could not be read as one: file is the file's name in the journal folder; why is too_big, not_a_journal, bad_id, bad_path, bad_permissions, name_differs, link (a symbolic link, a junction or another name of a file: never read), not_a_file (a folder, an online-only file or another kind of entry: never opened) or unreadable), unreadable_total, more (true when either list was cut at --limit). state is moved, move_unfinished or move_back_unfinished; phase is the journal's step: copying, aside, linking, removing, done, back_copying, back_aside or back_swapped. Both are what the journal says on disk now, not whether a VibeSpace window is acting on that move at this moment. folder is the moved folder's own path (a link to target once moved). started is local time with its offset. The journal folder is read only as VibeSpace's own folder on this PC: when it, or VibeSpace's data folder it is in, is a link (link), on a share (network), online only (placeholder) or otherwise not a plain folder, or holds more than 100 000 entries (too_big), nothing in it is read and the command answers with that error (refused). No journal folder at all is no move.",
    ..Cmd::EMPTY
};

/// VibeSpace's command line as `cli_core` takes it.
pub static APP: core::App = core::App {
    name: "vibespace",
    title: "VibeSpace",
    exe: "VibeSpace-cli.exe",
    version: crate::VERSION,
    purpose: "Shows what takes the room on a drive or in a folder: the biggest folders, the largest files and the file types, and the folders VibeSpace moved to another drive. Its command line only reads: it never deletes, moves or links anything.",
    internal: INTERNAL,
    servers: "with no drive letter mapped to it that VibeSpace has not scanned lately",
    commands: &[core::HELP, core::VERSION, DRIVES, SCAN, MOVES],
    // A scan stopped at --max; the guard's words for a move journal folder not read (`read_moves`:
    // `link` and `too_big` are core's, the others the walk's, `cli_guard::WALK_STATES`); every
    // other word VibeSpace says is core's (the guard's refusals); `moves` with VibeSpace's own
    // folder not on this PC (PROFILE_OFF_PC).
    states: &["time_limit", "link", "too_big", "network", "odd_name", "placeholder", "too_deep", PROFILE_OFF_PC],
    notes: &[
        "Read-only: VibeSpace's command line never deletes, moves, links or changes anything on disk but the --out and --csv files. Deleting, Move to another drive and Move back are in the window only. It reads VibeSpace's move journal (moves) and its \"Scanned lately\" list (to know which servers you scan), never changing either.",
        "It never opens a window, dialog or tray icon, never asks for administrator rights and never changes the window's settings. Network traffic only as the command needs it: drives asks every drive, mapped network drives included, for its label and size, and scan reads the path you give, a network path too (on a server with a drive letter mapped to it, or one in \"Scanned lately\"). No update or release-list check. VibeSpace's own folders are named without Windows checking them, and a profile kept on a server is never opened: moves then answers profile_off_pc, and an output into those folders is refused (own_folder) by its text alone.",
        "A scan's names and paths are the answer, so they leave with the output.",
        "Sizes are bytes, durations milliseconds (keys ending in _ms), shares percentages 0 to 100 with at most two decimals. Unknown is null, never a made-up 0. Only summary uses words for numbers.",
        "Paths and names are exactly as on disk. One that is not valid Unicode comes lossy (U+FFFD in place of what JSON cannot hold) with \"lossy\": true beside it (root_lossy for root).",
    ],
    ..core::App::EMPTY
};

/// A scan of a folder within a time limit: the tree and how it ended.
pub type ScanFn = Box<dyn Fn(&Path, Duration) -> (Arc<RwLock<Tree>>, Done)>;
/// An output file written whole or not at all (path, bytes, may replace, protected folders).
pub type WriteFn = Box<core::Writer>;
/// The move journal's records and the files that could not be read as one (`read_moves`).
pub type Journals = (Vec<Record>, Vec<BadJournal>);
/// The move journal as it is on disk, or why it was not read at all.
pub type MovesFn = Box<dyn Fn() -> Result<Journals, NotRead>>;

/// What the commands use from the outside world: the real ones in `main`, fakes in the tests.
pub struct Services {
    /// Every drive letter in use (`drives::list`).
    pub drives: Box<dyn Fn() -> Vec<Drive>>,
    /// One drive's label, file system and space (`drives::info`): slow for a dead network drive,
    /// so each is asked on a thread of its own, as on the first screen.
    pub drive_info: Arc<dyn Fn(&str) -> Info + Send + Sync>,
    /// How long `drives` waits for them all (`DRIVE_WAIT`).
    pub drive_wait: Duration,
    /// A scan of a folder, stopped at its time limit (`scan_bounded`).
    pub scan: ScanFn,
    /// `--out` and `--csv`: the file written whole or not at all (`cli_guard::write_output`);
    /// true: it may replace a file that is there.
    pub write: WriteFn,
    /// What is at a path now (`cli_guard::probe`), asked only of a path the path rule took.
    pub probe: Box<dyn Fn(&Checked) -> Probe>,
    /// The app's own folders (`folders`), which nothing is written into.
    pub own: Vec<PathBuf>,
    /// VibeSpace's local data folder (one of `own`), where the move journal is: when it is not on
    /// this PC, `moves` opens nothing and answers `profile_off_pc`.
    pub local_data: PathBuf,
    /// Whether the companion's token is elevated (`cli_guard::elevation`), for the document;
    /// None when it cannot be read (the document says null).
    pub elevated: Option<bool>,
    /// Whether Windows, Program Files and the Startup folders are protected: unless the token
    /// clearly says it is not elevated (`cli_guard::elevation`: one that cannot be read protects).
    pub protect_system: bool,
    /// The servers of the folders in the window's "Scanned lately" (`recent_servers`).
    pub remembered: Box<dyn Fn() -> Vec<String>>,
    /// The servers of this logon session's connections (`cli_guard::session_servers`).
    pub connected: Box<dyn Fn() -> Vec<String>>,
    /// The move journal as it is on disk (`read_moves`, never the window's reader or its lock),
    /// or why it was not read at all.
    pub moves: MovesFn,
    /// The user's list separator and decimal sign for `--csv` (`host::csv_format`).
    pub csv_format: Box<dyn Fn() -> crate::csvformat::CsvFormat>,
}

impl Services {
    pub fn real() -> Services {
        let p = folders();
        let (prefs, local) = (p.config.join("prefs.json"), p.local_data.clone());
        Services {
            drives: Box::new(crate::drives::list),
            drive_info: Arc::new(crate::drives::info),
            drive_wait: DRIVE_WAIT,
            scan: Box::new(scan_bounded),
            write: Box::new(guard::write_output),
            probe: Box::new(guard::probe),
            own: vec![p.config, p.local_data.clone()],
            local_data: p.local_data,
            elevated: guard::elevation(),
            protect_system: guard::elevation() != Some(false),
            remembered: Box::new(move || recent_servers(&prefs)),
            connected: Box::new(guard::session_servers),
            moves: Box::new(move || read_moves(&local)),
            csv_format: Box::new(crate::host::csv_format),
        }
    }
}

impl Places for Services {
    fn remembered(&self) -> Vec<String> {
        (self.remembered)()
    }
    fn connected(&self) -> Vec<String> {
        (self.connected)()
    }
}

/// The app's own folders, as the window has them: its settings and its local data
/// (`host::paths_unverified`: named without Windows checking them, so a profile redirected to a
/// share is never contacted to find them; their text is judged where they are used,
/// `protected_with`, `on_this_pc`), or a dev home's in a dev-hooks build with VIBESPACE_DEV_HOME
/// set, as the window's `main` takes it. The command line writes nothing there and reads only the
/// move journal and prefs.json's `recent`.
pub fn folders() -> crate::host::Paths {
    #[allow(unused_mut)]
    let mut p = crate::host::paths_unverified();
    // Live checks only: a dev home stands in for the profile's folders. Never in a shipped build.
    #[cfg(feature = "dev-hooks")]
    if let Some(home) = std::env::var_os("VIBESPACE_DEV_HOME").map(PathBuf::from) {
        p = crate::host::Paths { config: home.join("config"), local_data: home.join("local") };
    }
    p
}

/// prefs.json read only for its `recent` list.
#[derive(Deserialize)]
struct RecentOnly {
    #[serde(default)]
    recent: Vec<Value>,
}

/// The servers of the share paths in the window's "Scanned lately" (prefs.json `recent`): read
/// read-only through the capped reader (`cli_guard::read_capped`), parsed here and never through
/// the window's store (which sets a garbled file aside). Anything unreadable is no server.
pub fn recent_servers(prefs: &Path) -> Vec<String> {
    // A settings folder that is not on this PC (a profile kept on a server, also through a mapped
    // drive letter) is never opened: no list.
    if !prefs.parent().is_some_and(on_this_pc) {
        return Vec::new();
    }
    // The app's own file, still through the path rule: a `Checked` is the only thing the guard
    // opens (a dev home or a profile on a share the person does not use is no list).
    let cwd = std::env::current_dir().unwrap_or_default();
    let Ok(prefs) = guard::check_path(prefs, &cwd, &guard::NoPlaces) else { return Vec::new() };
    let Ok(body) = guard::read_capped(&prefs, PREFS_CAP) else { return Vec::new() };
    let Ok(p) = serde_json::from_slice::<RecentOnly>(&body) else { return Vec::new() };
    let mut out: Vec<String> = p.recent.iter().take(RECENT_MAX).filter_map(Value::as_str).filter_map(guard::server_of).collect();
    out.dedup();
    out
}

// ---------- the app's own folders, judged by their text ----------

/// Why a command that needs VibeSpace's own folder did nothing: that folder is not on this PC
/// (this user's profile is kept on a server, also through a drive letter mapped to it), and
/// nothing there is opened.
pub const PROFILE_OFF_PC: &str = "profile_off_pc";

/// No server at all, not even a mapped one: the app's own folders are judged as if none were
/// known, so one on a share is refused by its text, never contacted (a drive letter mapped to a
/// share passes the text and is refused by the guard's walk, which asks Windows' drive table,
/// never the share).
struct NoServer;

impl Places for NoServer {
    fn remembered(&self) -> Vec<String> {
        Vec::new()
    }
    fn connected(&self) -> Vec<String> {
        Vec::new()
    }
}

/// Whether one of the app's own folders is on this PC, nothing contacted: its text by the path
/// rule with no server known, then the guard's walk from the drive down (a junction onto a folder
/// of a local drive is judged and passed, nothing followed). Not there at all is on this PC (the
/// window makes it there); every other answer of the walk (a share, a mapped drive, a symbolic
/// link, a junction onto anything else, Windows' own error) is not.
pub fn on_this_pc(p: &Path) -> bool {
    let Ok(c) = guard::check_path(p, Path::new(""), &NoServer) else { return false };
    matches!(guard::walk(&c, guard::WalkRules { junctions: true, ..guard::WalkRules::default() }), Ok(_) | Err(WalkRefusal::Missing { .. }))
}

/// The folders no output may go into (`Protected`), and the app's own folders that are NOT on
/// this PC (`on_this_pc`). `Protected::new` opens the own folders as given when an output is
/// checked, so one not on this PC is left out of it and never contacted; an output inside it is
/// refused by its text alone instead (`off_pc_refusal`), so a session connected to that server
/// cannot replace the window's files through a share spelling. The system folders are the
/// guard's (fetched unverified, one off this PC kept as text).
fn protected_with(own: &[PathBuf], protect_system: bool) -> (Protected, Vec<PathBuf>) {
    let (here, off): (Vec<PathBuf>, Vec<PathBuf>) = own.iter().cloned().partition(|p| on_this_pc(p));
    (Protected::new(here, protect_system), off)
}

/// What Windows' drive table says a drive letter is (`QueryDosDeviceW` on `X:`: the table of this
/// logon session, read locally; nothing is opened or contacted): its first target, as units.
fn dos_target(letter: u16) -> Option<Vec<u16>> {
    use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;
    let name = [letter, u16::from(b':'), 0];
    let mut buf = vec![0u16; 1024];
    // SAFETY: a NUL-ended device name and a buffer of the length given.
    let n = unsafe { QueryDosDeviceW(name.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(n);
    buf.truncate(end);
    Some(buf)
}

/// A path's text for comparing with a folder off this PC, nothing opened: absolute and verbatim
/// (`cli_guard::verbatim`, text), the verbatim prefix taken off (`\\?\UNC\srv` is `\\srv`), a drive
/// letter that `table` maps to a share written as that share (`\Device\LanmanRedirector\;Z:…\srv\
/// share`, the newer `\Device\Mup\;LanmanRedirector\;Z:…\srv\share`, `\??\UNC\srv\share` for a
/// `subst` onto one) and a `subst` onto a local path followed (at most four times), then lower
/// case with no trailing separator.
fn share_key(p: &Path, table: &dyn Fn(u16) -> Option<Vec<u16>>) -> String {
    use std::os::windows::ffi::OsStrExt;
    let w = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let starts = |v: &[u16], pre: &str| v.len() >= pre.len() && String::from_utf16_lossy(&v[..pre.encode_utf16().count()]).eq_ignore_ascii_case(pre);
    let mut v: Vec<u16> = guard::verbatim(p, Path::new("")).as_os_str().encode_wide().collect();
    for _ in 0..4 {
        if starts(&v, r"\\?\UNC\") {
            v = [w(r"\\"), v[8..].to_vec()].concat();
        } else if starts(&v, r"\\?\") {
            v = v[4..].to_vec();
        }
        let letter = v.len() >= 2 && v[1] == u16::from(b':') && v[0] < 128 && (v[0] as u8).is_ascii_alphabetic();
        let Some(target) = letter.then(|| table(v[0])).flatten() else { break };
        let rest = v[2..].to_vec();
        if starts(&target, r"\??\UNC\") {
            v = [w(r"\\"), target[8..].to_vec(), rest].concat();
            break;
        }
        if starts(&target, r"\??\") {
            v = [target[4..].to_vec(), rest].concat();
            continue;
        }
        // A redirector's name for the drive: the share follows its `\;X:<id>` part.
        let t = String::from_utf16_lossy(&target);
        if let Some(at) = t.rfind(r"\;").and_then(|i| t[i + 2..].find('\\').map(|j| i + 2 + j + 1)) {
            v = [w(r"\\"), w(&t[at..]), rest].concat();
        }
        break;
    }
    String::from_utf16_lossy(&v).to_lowercase().trim_end_matches('\\').to_string()
}

/// `path` is one of `folders` or inside one, by text only (`share_key`, whole parts).
fn inside_by_share(path: &Path, folders: &[PathBuf], table: &dyn Fn(u16) -> Option<Vec<u16>>) -> bool {
    let k = share_key(path, table);
    folders.iter().map(|f| share_key(f, table)).any(|f| !f.is_empty() && (k == f || k.strip_prefix(&f).is_some_and(|r| r.starts_with('\\'))))
}

/// The refusal of an output file inside an own folder that is not on this PC (`protected_with`'s
/// second value), by its text alone, in core's shape (`own_folder`), before core runs the command
/// and before anything is opened: `--out` first, then the command's other output files (options,
/// then positionals), as core judges them. A refused `--out` is not written; another refused
/// file's document goes to `--out` when core would write `--out` (its own checks pass), as core
/// does. None: core judges the line as always (a wrong line, a refused text and every other
/// refusal stay core's).
fn off_pc_refusal(args: &[OsString], s: &Services, protected: &Protected, off_pc: &[PathBuf], table: &dyn Fn(u16) -> Option<Vec<u16>>) -> Option<(String, i32)> {
    let p = core::parse(&APP, args).ok()?;
    let cwd = std::env::current_dir().unwrap_or_default();
    let inside = |v: &std::ffi::OsStr| guard::check_path(Path::new(v), &cwd, s).is_ok_and(|c| inside_by_share(c.as_path(), off_pc, table));
    let refusal = |option: &str, allowed: &[&str], v: &std::ffi::OsStr| core::render::<()>(&APP, s.elevated, Some(p.name()), None, Some(&core::file_refusal(&APP, option, allowed, Path::new(v), Refusal::OwnFolder)));
    let opts: Vec<&Opt> = p.command.options.iter().chain(p.via.map_or(&[][..], |w| w.options)).collect();
    let has_out = opts.iter().any(|o| o.name == "--out") || (p.via.is_none() && !p.command.hidden);
    let out = if has_out { p.text("--out") } else { None };
    if let Some(v) = out
        && inside(v)
    {
        return Some((refusal("--out", &[".json"], v), 1));
    }
    let mut files: Vec<(&str, &[&str], &std::ffi::OsStr)> = opts.iter().filter_map(|o| if let (Type::File(a), false) = (o.ty, o.name == "--out") { p.text(o.name).map(|v| (o.name, a, v)) } else { None }).collect();
    files.extend(p.command.args.iter().zip(&p.args).filter_map(|(a, v)| if let Type::File(al) = a.ty { Some((a.name, al, v.as_os_str())) } else { None }));
    let (option, allowed, v) = files.into_iter().find(|f| inside(f.2))?;
    let doc = refusal(option, allowed, v);
    if let Some(o) = out {
        // As core: `--out` is judged first; a refused `--out` is core's to answer.
        let overwrite = p.given("--overwrite");
        let c = guard::check_path(Path::new(o), &cwd, s).ok()?;
        guard::check_output(&c, &[".json"], overwrite, protected, &*s.probe).ok()?;
        let _ = (s.write)(&c, doc.as_bytes(), overwrite, protected);
    }
    Some((doc, 1))
}

/// A scan of `root` with the window's scanner, stopped at `max` through its own cancel flag: what
/// it counted by then comes back with `cancelled` set (the scanner's word: it stopped with
/// folders still to read). A scan that ends by itself as the time runs out is complete. When even
/// the stopped scan does not hand back its tree within a few seconds (a share that does not
/// answer), the answer is the tree as it stands.
pub fn scan_bounded(root: &Path, max: Duration) -> (Arc<RwLock<Tree>>, Done) {
    let (tx, rx) = std::sync::mpsc::channel();
    let tx = Mutex::new(tx);
    let notify: Arc<dyn Fn(crate::scan::Event) + Send + Sync> = Arc::new(move |e| {
        if let crate::scan::Event::Done(d) = e
            && let Ok(t) = tx.lock()
        {
            let _ = t.send(d);
        }
    });
    let (tree, scan) = crate::scan::scan(root, notify);
    match rx.recv_timeout(max) {
        Ok(d) => (tree, d),
        Err(_) => {
            scan.cancel();
            let d = rx.recv_timeout(STOP_GRACE).unwrap_or_else(|_| {
                let volume = scan.volume.lock().map(|v| v.clone()).unwrap_or_default();
                Done { elapsed: scan.started.elapsed(), cancelled: true, volume, ..Done::default() }
            });
            (tree, d)
        }
    }
}

// ---------- the command line, typed ----------

#[derive(Debug, PartialEq)]
pub enum Command {
    Help,
    Version,
    Drives,
    Scan(ScanArgs),
    Moves(MovesArgs),
}

#[derive(Debug, PartialEq)]
pub struct ScanArgs {
    /// The folder (or drive, or a file standing for its folder) exactly as the shell handed it
    /// over (a `"` left over from cmd's quoting of a trailing backslash taken off: no Windows name
    /// holds one). `cli_guard::check_path` judges it and makes the scanner's form of it.
    pub path: PathBuf,
    pub depth: u32,
    pub top: u32,
    pub files: u32,
    pub types: u32,
    pub metric: Metric,
    /// File types for `largest_files` and `ext_totals` (lower case, no dot, "" for none).
    pub ext: Vec<String>,
    /// `--csv`: the window's CSV of the 1 000 largest folders and files, to this file.
    pub csv: Option<PathBuf>,
    /// The scan's time limit.
    pub max: Duration,
}

#[derive(Debug, PartialEq)]
pub struct MovesArgs {
    pub limit: u32,
}

/// A command line that makes sense: the command, `--out`'s file, and whether `--out` and
/// `--csv` may replace a file.
#[derive(Debug, PartialEq)]
pub struct Line {
    pub command: Command,
    pub out: Option<PathBuf>,
    pub overwrite: bool,
}

/// The arguments after the exe's name: the table's parser (`cli_core::parse`: exactly what the
/// table declares, never a guess), then what only VibeSpace knows (`line`).
pub fn parse(args: &[OsString]) -> Result<Line, Usage> {
    line(&core::parse(&APP, args)?)
}

/// A parsed line as VibeSpace's own command: the scan path exactly as given but for cmd's
/// leftover quote, and `--ext`'s types.
fn line(p: &core::Parsed) -> Result<Line, Usage> {
    let cmd = Some(p.name());
    // The table gives each of these a default and bounds within u32.
    let number = |o: &str| p.number(o).unwrap_or_default() as u32;
    let command = match p.name() {
        "help" => Command::Help,
        "version" => Command::Version,
        "drives" => Command::Drives,
        "moves" => Command::Moves(MovesArgs { limit: number("--limit") }),
        _ => {
            // Exactly as given: only a `"` that cmd's quoting left at the end goes (`"D:\My
            // Files\"` arrives as `D:\My Files"`), since no Windows name holds one.
            use std::os::windows::ffi::{OsStrExt, OsStringExt};
            let mut units: Vec<u16> = p.args.first().map(|a| a.encode_wide().collect()).unwrap_or_default();
            if units.last() == Some(&u16::from(b'"')) {
                units.pop();
            }
            // Empty or only spaces: no path at all (SPACE-CLI-17). A leading space otherwise is
            // part of the name.
            if units.iter().all(|&c| c == u16::from(b' ')) {
                return Err(core::usage(&APP, cmd, "The folder cannot be empty.", None));
            }
            let mut ext: Vec<String> = Vec::new();
            for v in p.texts("--ext") {
                // `.mp4` and `mp4` alike; `.` alone: files without an extension.
                let raw = v.to_str().unwrap_or("\u{0}");
                let e = raw.strip_prefix('.').unwrap_or(raw).to_ascii_lowercase();
                if e.len() > 64 || e.chars().any(|c| c.is_control() || ".\\/:*?\"<>|".contains(c)) || (e.is_empty() && raw != ".") {
                    return Err(core::usage(&APP, cmd, "--ext takes one file type, such as mp4, or . for files without one.", Some(v)));
                }
                if !ext.contains(&e) {
                    ext.push(e);
                }
            }
            Command::Scan(ScanArgs {
                path: PathBuf::from(OsString::from_wide(&units)),
                depth: number("--depth"),
                top: number("--top"),
                files: number("--files"),
                types: number("--types"),
                metric: if p.word("--metric") == Some("size") { Metric::Size } else { Metric::OnDisk },
                ext,
                csv: p.text("--csv").map(PathBuf::from),
                max: p.duration("--max").unwrap_or(MAX_DEFAULT),
            })
        }
    };
    Ok(Line { command, out: p.text("--out").map(PathBuf::from), overwrite: p.flag("--overwrite") })
}

// ---------- the document ----------

fn is_false(b: &bool) -> bool {
    !*b
}

/// A command's result (`help` and `version` are `cli_core`'s).
#[derive(Serialize)]
#[serde(untagged)]
enum Res {
    Drives(DrivesResult),
    Scan(Box<ScanResult>),
    Moves(MovesResult),
}

/// Unix seconds as RFC 3339 local time with its offset (`2026-11-23T14:00:00+01:00`); None for 0
/// (unknown). `cli_core::rfc3339` for the times VibeSpace keeps (u32 seconds).
pub fn rfc3339(unix: u32) -> Option<String> {
    core::rfc3339(i64::from(unix))
}

// ---------- running ----------

/// The whole run with the real stdout (`cli_core::run`: the panic hook first, then the services
/// built by `services`, so a panic while building them still answers, then the document printed
/// once) and its exit code back, for `main`.
pub fn run(args: &[OsString], services: impl FnOnce() -> Services) -> i32 {
    let code = core::run(&APP, services, |s| execute(args, s));
    // Live checks only: stay a moment, so a late panic asked for (VIBESPACE_DEV_PANIC=late) comes
    // while the process lives. Never in a shipped build.
    #[cfg(feature = "dev-hooks")]
    if std::env::var("VIBESPACE_DEV_PANIC").as_deref() == Ok("late") {
        std::thread::sleep(Duration::from_millis(800));
    }
    code
}

/// The document a panic answers with: `internal`, the fixed sentence, and where in the code it
/// happened in `detail` (never the panic's own text).
pub fn panic_doc(command: Option<&str>, at: Option<String>) -> String {
    core::panic_doc(&APP, command, at)
}

/// The fixed sentence for a refused scan path.
fn path_message(r: Refusal) -> &'static str {
    match r {
        Refusal::Device => "That path names a device, not a folder.",
        Refusal::Relative => "That relative path could not be made into a full one.",
        Refusal::VerbatimShare => "Network paths in the \\\\?\\UNC\\ form are not taken.",
        Refusal::ServerForm => "That network path names its server in a form that is not taken.",
        Refusal::UnknownServer => "That network path is on a server with no drive letter mapped to it that VibeSpace has not scanned lately, so it was not opened.",
        Refusal::Stream => "That path names an alternate data stream, not a folder.",
        Refusal::LinkElsewhere => "That path leads through a link to another drive or server than the one it names, so it was not scanned.",
        Refusal::UnknownFolder => "That path could not be opened to tell what is there, so it was not scanned.",
        _ => "That is not a path VibeSpace can use.",
    }
}

/// The document and the exit code for a command line (`cli_core::execute`): 0 did everything
/// asked, 1 did not (the document says what happened), 2 the line was wrong. `--out` gets the
/// same document on every outcome but a wrong line and a refused `--out`.
pub fn execute(args: &[OsString], s: &Services) -> (String, i32) {
    let write: &core::Writer = &*s.write;
    // The own folders not on this PC are never opened; an output into one is refused by its text.
    let (protected, off_pc) = protected_with(&s.own, s.protect_system);
    if !off_pc.is_empty()
        && let Some(refused) = off_pc_refusal(args, s, &protected, &off_pc, &dos_target)
    {
        return refused;
    }
    let journal_off_pc = off_pc.contains(&s.local_data);
    let world = core::World { places: s, probe: &*s.probe, write, protected, elevated: s.elevated, cwd: std::env::current_dir().unwrap_or_default() };
    let prepare = |p: &core::Parsed| {
        // Live checks only: a panic on purpose, to see the hook answer (pe.rs). Never in a shipped
        // build.
        #[cfg(feature = "dev-hooks")]
        match std::env::var("VIBESPACE_DEV_PANIC").as_deref() {
            Ok("late") => {
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_millis(200));
                    panic!("a late panic asked for by VIBESPACE_DEV_PANIC");
                });
            }
            Ok("twice") => {
                for _ in 0..2 {
                    std::thread::spawn(|| panic!("one of two panics asked for by VIBESPACE_DEV_PANIC"));
                }
                std::thread::sleep(Duration::from_secs(3));
            }
            // `body`: in the command's body, once --out is checked (the hook writes it there too).
            Ok("body") => {}
            Ok(_) => panic!("a panic asked for by VIBESPACE_DEV_PANIC"),
            Err(_) => {}
        }
        line(p)
    };
    core::execute(&APP, args, &world, prepare, |l: Line, call: &Call| match l.command {
        #[cfg(feature = "dev-hooks")]
        _ if std::env::var("VIBESPACE_DEV_PANIC").as_deref() == Ok("body") => panic!("a panic in the body asked for by VIBESPACE_DEV_PANIC"),
        Command::Drives => Outcome::ok(Res::Drives(drives(s))),
        // The journal's folder is not on this PC: nothing there is opened.
        Command::Moves(_) if journal_off_pc => Outcome::fail(Failure::refused("VibeSpace's own folder is not on this PC (this user's profile is kept on a server), so the move journal was not read.", PROFILE_OFF_PC)),
        Command::Moves(a) => match moves(&a, s) {
            Ok(r) => Outcome::ok(Res::Moves(r)),
            Err(n) => Outcome::fail(not_read(n)),
        },
        Command::Scan(a) => scan(&a, s, call),
        // `cli_core` answers these itself.
        Command::Help | Command::Version => Outcome { result: None, error: None },
    })
}

// ---------- drives ----------

#[derive(Serialize)]
struct DrivesResult {
    drives: Vec<DriveRow>,
}

#[derive(Serialize)]
struct DriveRow {
    root: String,
    kind: &'static str,
    label: Option<String>,
    file_system: Option<String>,
    total_bytes: Option<u64>,
    free_bytes: Option<u64>,
    error: Option<String>,
}

fn kind_word(k: Kind) -> &'static str {
    match k {
        Kind::Fixed => "fixed",
        Kind::Removable => "removable",
        Kind::Network => "network",
        Kind::Optical => "optical",
        Kind::Ram => "ram",
        Kind::Unknown => "unknown",
    }
}

/// Every drive, in the first screen's order, each asked on a thread of its own (one that does
/// not answer holds up no other); the ones still silent after `drive_wait` say so.
fn drives(s: &Services) -> DrivesResult {
    let list = (s.drives)();
    let (tx, rx) = std::sync::mpsc::channel();
    for (i, d) in list.iter().enumerate() {
        let (tx, info, root) = (tx.clone(), s.drive_info.clone(), d.root.clone());
        std::thread::spawn(move || {
            let _ = tx.send((i, info(&root)));
        });
    }
    drop(tx);
    let mut got: Vec<Option<Info>> = vec![None; list.len()];
    let end = Instant::now() + s.drive_wait;
    while got.iter().any(Option::is_none) {
        match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok((i, info)) => got[i] = Some(info),
            Err(_) => break,
        }
    }
    let wait = s.drive_wait.as_secs().max(1);
    let drives = list
        .iter()
        .zip(got)
        .map(|(d, i)| {
            let row = |label, file_system, total_bytes, free_bytes, error| DriveRow { root: d.root.clone(), kind: kind_word(d.kind), label, file_system, total_bytes, free_bytes, error };
            match i {
                None => row(None, None, None, None, Some(format!("It did not answer within {wait} s"))),
                Some(i) if !i.error.is_empty() => row(None, None, None, None, Some(i.error)),
                // A drive that answered but whose space could not be asked has 0 for both:
                // unknown, not an empty disk.
                Some(i) => {
                    let space = i.total > 0;
                    row(Some(i.label), (!i.fs.is_empty()).then_some(i.fs), space.then_some(i.total), space.then_some(i.free), None)
                }
            }
        })
        .collect();
    DrivesResult { drives }
}

// ---------- scan ----------

/// A path's text for the document, and whether it had to be made lossy.
fn shown(p: &Path) -> (String, bool) {
    lossy_os(p.as_os_str())
}

#[derive(Serialize)]
struct ScanResult {
    summary: String,
    root: String,
    #[serde(skip_serializing_if = "is_false")]
    root_lossy: bool,
    metric: &'static str,
    volume: VolumeInfo,
    totals: Totals,
    elapsed_ms: u64,
    max_ms: u64,
    cancelled: bool,
    hard_links_counted_once: bool,
    unreadable: Unreadable,
    not_reached_folders: u64,
    online_only_folders: u64,
    tree: Vec<Item>,
    truncated: bool,
    largest_files: Vec<FileItem>,
    largest_files_total: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    ext_totals: Option<Vec<ExtTotal>>,
    types: Vec<TypeItem>,
    types_total: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    csv_file: Option<String>,
}

/// The drive the scan is on, as the window's summary strip has it (FREE).
#[derive(Serialize)]
struct VolumeInfo {
    root: Option<String>,
    kind: &'static str,
    file_system: Option<String>,
    free_bytes: Option<u64>,
    total_bytes: Option<u64>,
}

#[derive(Serialize)]
struct Totals {
    bytes: u64,
    on_disk_bytes: u64,
    files: u64,
    folders: u64,
}

#[derive(Serialize)]
struct Unreadable {
    count: u64,
    first: Vec<Unread>,
}

#[derive(Serialize)]
struct Unread {
    path: String,
    #[serde(skip_serializing_if = "is_false")]
    lossy: bool,
    reason: &'static str,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Item {
    Folder(Box<Folder>),
    Rest { rest: Rest },
}

#[derive(Serialize)]
struct Folder {
    name: String,
    path: String,
    #[serde(skip_serializing_if = "is_false")]
    lossy: bool,
    bytes: Option<u64>,
    on_disk_bytes: Option<u64>,
    files: Option<u64>,
    folders: Option<u64>,
    share_pct: Option<f64>,
    note: Option<&'static str>,
    children: Option<Vec<Item>>,
}

/// The cut folders: how many, how many of them have an unknown size (not read), and the sizes of
/// the known ones; null when every cut folder is unknown.
#[derive(Serialize)]
struct Rest {
    count: u64,
    unknown: u64,
    bytes: Option<u64>,
    on_disk_bytes: Option<u64>,
}

#[derive(Serialize)]
struct FileItem {
    name: String,
    path: String,
    #[serde(skip_serializing_if = "is_false")]
    lossy: bool,
    bytes: u64,
    on_disk_bytes: u64,
    modified: Option<String>,
    note: Option<&'static str>,
}

#[derive(Serialize)]
struct ExtTotal {
    ext: String,
    files: u64,
    bytes: u64,
    on_disk_bytes: u64,
    share_pct: Option<f64>,
}

#[derive(Serialize)]
struct TypeItem {
    ext: String,
    files: u64,
    bytes: u64,
    on_disk_bytes: u64,
    share_pct: Option<f64>,
    largest: Option<Named>,
}

#[derive(Serialize)]
struct Named {
    name: String,
    path: String,
    #[serde(skip_serializing_if = "is_false")]
    lossy: bool,
}

fn fail(code: &'static str, message: &str, state: Option<&'static str>, path: (String, bool), detail: Option<String>) -> Outcome<Res> {
    Outcome { result: None, error: Some(Failure { code, message: message.into(), state, path: Some(path.0), lossy: path.1, detail, ..Failure::default() }) }
}

/// The window's words for an item's state (no access, link, hard link, compressed, ...).
fn note(t: &Tree, n: u32) -> Option<&'static str> {
    Some(crate::controller::tag(t, n, false).0).filter(|w| !w.is_empty())
}

/// A folder nothing is known of (no access, not read, online only and not listed): its size and
/// counts are unknown, not 0 (the window shows a dash).
fn unknown(t: &Tree, n: u32) -> bool {
    t.node(n).flags & (tree::NO_ACCESS | tree::PENDING | tree::ONLINE) != 0 && !t.has_children(n)
}

/// A scan path that is not scanned: the error's code, its fixed sentence and the word for it.
#[derive(Debug, PartialEq)]
pub struct NotScanned {
    pub code: &'static str,
    pub message: &'static str,
    pub state: Option<&'static str>,
}

/// The folder the scanner gets for what was named, or why there is none. First the family's path
/// rule on the text alone (`cli_guard::check_path`, F13: a share only on a server the person uses,
/// no device, object or verbatim-share form, no stream), so nothing is opened for a path it
/// refuses; that gives the exact path made absolute and verbatim (SPACE-CLI-1, -15). Then a file
/// stands for the folder it is in, decided on that same absolute path. A device is refused;
/// nothing at the path (or a name no file can have) is not_found (SPACE-CLI-17); a path that,
/// opened, leads through a link off the drive or server it names is refused (`link_elsewhere`).
pub fn scan_target(given: &Path, cwd: &Path, places: &dyn Places, probe: &dyn Fn(&Checked) -> Probe) -> Result<Checked, NotScanned> {
    let path = guard::check_path(given, cwd, places).map_err(|r| NotScanned { code: "refused", message: path_message(r), state: Some(r.word()) })?;
    match probe(&path) {
        Probe::Missing => Err(NotScanned { code: "not_found", message: "There is no folder or file at that path.", state: None }),
        Probe::File => Ok(path.parent().unwrap_or(path)),
        Probe::Device => Err(NotScanned { code: "refused", message: "That path names a device, not a folder.", state: Some("device") }),
        Probe::Elsewhere => Err(NotScanned { code: "refused", message: path_message(Refusal::LinkElsewhere), state: Some(Refusal::LinkElsewhere.word()) }),
        // A probe with no answer is a refusal (the family's rule): where the path leads was never
        // checked.
        Probe::Unknown => Err(NotScanned { code: "refused", message: path_message(Refusal::UnknownFolder), state: Some(Refusal::UnknownFolder.word()) }),
        Probe::Folder => Ok(path),
    }
}

fn scan(a: &ScanArgs, s: &Services, call: &Call) -> Outcome<Res> {
    let path = match scan_target(&a.path, &call.world.cwd, s, &*s.probe) {
        Ok(p) => p,
        Err(n) => return fail(n.code, n.message, n.state, shown(&a.path), None),
    };
    let (tree, d) = (s.scan)(path.as_path(), a.max);
    let t = tree.read().unwrap_or_else(|e| e.into_inner());
    let m = a.metric;
    if let Some(e) = &d.root_error {
        // Gone means not found with its own folder answering (the scanner's rule); anything else
        // could not be read. Windows' own words (after the path in the scanner's text) go in
        // `detail`.
        let root = lossy(&t.path_units(0));
        if d.gone.contains(&0) {
            return fail("not_found", "There is no folder or file at that path.", None, root, None);
        }
        let why = e.rsplit_once(": ").map_or(e.as_str(), |x| x.1);
        return fail("io", "VibeSpace could not read that folder.", None, root, Some(why.to_string()));
    }
    let (root, root_lossy) = lossy(&t.path_units(0));
    let r = t.node(0);
    let (files, folders) = t.counts(0);
    // The folders it could not read, all counted, the first few named (by path, so the same
    // scan names the same ones); apart from them the folders it found but never reached (still
    // waiting when the time limit stopped the scan), counted only.
    let live_dirs = || t.dirs.iter().map(|x| x.node).filter(|&n| !t.node(n).has(tree::GONE));
    let not_reached = live_dirs().filter(|&n| t.node(n).flags & (tree::NO_ACCESS | tree::UNREADABLE | tree::PENDING) == tree::PENDING).count() as u64;
    let mut unread: Vec<Unread> = live_dirs()
        .filter_map(|n| {
            let x = t.node(n);
            let reason = if x.has(tree::NO_ACCESS) {
                "no access"
            } else if x.has(tree::UNREADABLE) {
                "could not be read in full"
            } else {
                return None;
            };
            let (path, lossy) = lossy(&t.path_units(n));
            Some(Unread { path, lossy, reason })
        })
        .collect();
    unread.sort_unstable_by(|x, y| x.path.cmp(&y.path).then(x.reason.cmp(y.reason)));
    let count = unread.len() as u64;
    unread.truncate(UNREADABLE_NAMED);
    let whole = r.value(m);
    // `--ext`: the asked types' ids in this tree (an extension never seen has none).
    let ext_ids: Option<Vec<u32>> = (!a.ext.is_empty()).then(|| t.exts.iter().enumerate().filter(|(_, e)| a.ext.iter().any(|x| x.as_str() == &***e)).map(|(i, _)| i as u32).collect());
    let file_row = |n: u32| {
        let x = t.node(n);
        let (name, l1) = lossy(&t.name_units(n));
        let (path, l2) = lossy(&t.path_units(n));
        FileItem { name, path, lossy: l1 || l2, bytes: x.size, on_disk_bytes: x.alloc, modified: rfc3339(x.modified), note: note(&t, n) }
    };
    let (largest_files, largest_files_total) = match &ext_ids {
        None => (crate::types::largest(&t, a.files as usize, m).into_iter().map(file_row).collect::<Vec<_>>(), files),
        Some(ids) => {
            let mut v: Vec<u32> = t.live().filter(|(_, x)| !x.is_dir() && ids.contains(&x.aux)).map(|(i, _)| i).collect();
            let total = v.len() as u64;
            v.sort_unstable_by(|&x, &y| t.compare(x, y, m));
            v.truncate(a.files as usize);
            (v.into_iter().map(file_row).collect(), total)
        }
    };
    let stats = crate::types::by_type(&t, m);
    let ext_totals = ext_ids.as_ref().map(|_| {
        a.ext
            .iter()
            .map(|e| {
                let st = stats.iter().find(|st| &*t.exts[st.ext as usize] == e.as_str());
                let (files, bytes, on_disk_bytes, value) = st.map_or((0, 0, 0, 0), |st| (st.count, st.size, st.alloc, st.value(m)));
                ExtTotal { ext: e.clone(), files, bytes, on_disk_bytes, share_pct: pct(value, whole) }
            })
            .collect::<Vec<_>>()
    });
    let types_total = stats.len() as u64;
    let types = stats
        .iter()
        .take(a.types as usize)
        .map(|st| TypeItem {
            ext: t.exts[st.ext as usize].to_string(),
            files: st.count,
            bytes: st.size,
            on_disk_bytes: st.alloc,
            share_pct: pct(st.value(m), whole),
            largest: (st.largest != NONE).then(|| {
                let (name, l1) = lossy(&t.name_units(st.largest));
                let (path, l2) = lossy(&t.path_units(st.largest));
                Named { name, path, lossy: l1 || l2 }
            }),
        })
        .collect();
    let rows = rows(&t, a);
    let tree_items = level(&t, 0, 1, a, &rows);
    let v = &d.volume;
    let volume = VolumeInfo {
        root: (!v.root.is_empty()).then(|| v.root.clone()),
        kind: if v.remote {
            "network"
        } else if v.fixed {
            "fixed"
        } else if v.root.is_empty() {
            "unknown"
        } else {
            "other"
        },
        file_system: (!v.fs.is_empty()).then(|| crate::tree::clean_max(&v.fs, 64)),
        free_bytes: v.free,
        total_bytes: v.total,
    };
    let online = t.skipped().online;
    let elapsed_ms = d.elapsed.as_millis().min(u64::MAX as u128) as u64;
    // The biggest folder's share and the biggest file, by the metric, for the summary only.
    let biggest_dir = t.sorted_children(0, m).into_iter().find(|&c| t.node(c).is_dir() && !unknown(&t, c)).map(|c| t.node(c).value(m));
    let biggest_file = crate::types::largest(&t, 1, m).first().map(|&n| t.node(n).value(m));
    let asked = ext_totals.as_ref().map(|e| (e.iter().map(|x| x.files).sum::<u64>(), e.iter().map(|x| if m == Metric::OnDisk { x.on_disk_bytes } else { x.bytes }).sum::<u64>()));
    let summary = scan_summary(&Said { m, whole, files, folders, biggest_dir, biggest_file, unread: count, not_reached, online, asked, cancelled: d.cancelled, elapsed_ms });
    let mut result = ScanResult {
        summary,
        root,
        root_lossy,
        metric: if m == Metric::OnDisk { "disk" } else { "size" },
        volume,
        totals: Totals { bytes: r.size, on_disk_bytes: r.alloc, files, folders },
        elapsed_ms,
        max_ms: a.max.as_millis().min(u64::MAX as u128) as u64,
        cancelled: d.cancelled,
        hard_links_counted_once: t.seen.on,
        unreadable: Unreadable { count, first: unread },
        not_reached_folders: not_reached,
        online_only_folders: online,
        tree: tree_items,
        truncated: rows.truncated,
        largest_files,
        largest_files_total,
        ext_totals,
        types,
        types_total,
        csv_file: None,
    };
    // A scan stopped at its limit is a result and an error at once (F1's `partial`): what was
    // counted, exactly, and that it is not all.
    let mut error = d.cancelled.then(|| Failure {
        code: "partial",
        message: "The scan reached its time limit (--max) and stopped, so the result covers only the part of the folder it read.".into(),
        state: Some("time_limit"),
        ..Failure::default()
    });
    // `--csv`: the window's export of the same tree, a stopped scan's too (the window exports
    // whatever it shows).
    if let Some(f) = call.file("--csv") {
        let body = crate::controller::csv(&t, m, crate::controller::CSV_TOP, &(s.csv_format)());
        match call.write("--csv", body.as_bytes()) {
            Ok(()) => result.csv_file = Some(shown(&f.given).0),
            Err(e) => core::add_failure(&mut error, "--csv", e),
        }
    }
    Outcome { result: Some(Res::Scan(Box::new(result))), error }
}

/// What the summary is made of: numbers only, never a name.
struct Said {
    m: Metric,
    whole: u64,
    files: u64,
    folders: u64,
    biggest_dir: Option<u64>,
    biggest_file: Option<u64>,
    unread: u64,
    not_reached: u64,
    online: u64,
    asked: Option<(u64, u64)>,
    cancelled: bool,
    elapsed_ms: u64,
}

/// One or a few plain sentences, sizes, counts and shares only (F3): no file or folder name ever
/// goes into VibeSpace's own words; the names are in `tree` and `largest_files`, as data.
fn scan_summary(x: &Said) -> String {
    use crate::format::{bytes, pct as share, plural};
    let mut out = Vec::new();
    if x.cancelled {
        out.push(format!("The scan stopped at its time limit after {}; these numbers cover only what it read by then.", crate::format::took(u128::from(x.elapsed_ms))));
    }
    let measure = if x.m == Metric::OnDisk { "on disk" } else { "of data" };
    out.push(format!("{} {measure} in {} and {}.", bytes(x.whole), plural(x.files, "file", "files"), plural(x.folders, "folder", "folders")));
    // A share of nothing says nothing: no share when the whole is 0.
    match (x.biggest_dir.filter(|_| x.whole > 0), x.biggest_file) {
        (Some(dir), Some(file)) => out.push(format!("The biggest folder holds {} of it; the biggest file is {}.", share(dir, x.whole), bytes(file))),
        (Some(dir), None) => out.push(format!("The biggest folder holds {} of it.", share(dir, x.whole))),
        (None, Some(file)) => out.push(format!("The biggest file is {}.", bytes(file))),
        (None, None) => {}
    }
    if let Some((n, b)) = x.asked {
        out.push(format!("Files of the asked types: {}, {} {measure}.", plural(n, "file", "files"), bytes(b)));
    }
    if x.unread > 0 {
        out.push(format!("{} could not be read.", plural(x.unread, "folder", "folders")));
    }
    if x.not_reached > 0 {
        out.push(format!("{} not reached.", plural(x.not_reached, "folder was", "folders were")));
    }
    if x.online > 0 {
        out.push(format!("{} online only, not listed.", plural(x.online, "folder is", "folders are")));
    }
    out.join(" ")
}

/// Which folders `tree` lists within `TREE_ROWS`: level by level from the top (each level's
/// biggest first, `--top` of each folder), so a budget that runs out cuts the deepest rows, never
/// a top-level folder for a deep one. `expanded`: the folders whose subfolders were looked at
/// (all listed, or the ones past the budget summed in `rest`); a folder the budget never reached
/// has `children` null. `truncated`: the budget cut something.
struct Rows {
    listed: std::collections::HashSet<u32>,
    expanded: std::collections::HashSet<u32>,
    truncated: bool,
}

/// The subfolders of `d`, largest first by the metric (the tree's total order).
fn dir_kids(t: &Tree, d: u32, m: Metric) -> Vec<u32> {
    t.sorted_children(d, m).into_iter().filter(|&c| t.node(c).is_dir()).collect()
}

/// A folder whose subfolders are known and listed: read, not a link.
fn counted(t: &Tree, c: u32) -> bool {
    !unknown(t, c) && !t.node(c).has(tree::LINK)
}

fn rows(t: &Tree, a: &ScanArgs) -> Rows {
    let mut r = Rows { listed: Default::default(), expanded: Default::default(), truncated: false };
    let mut left = TREE_ROWS;
    let mut queue = std::collections::VecDeque::from([(0u32, 0u32)]);
    while let Some((d, k)) = queue.pop_front() {
        if k >= a.depth {
            continue;
        }
        let kids = dir_kids(t, d, a.metric);
        if kids.is_empty() || a.top == 0 {
            r.expanded.insert(d);
            continue;
        }
        if left == 0 {
            r.truncated = true;
            continue;
        }
        r.expanded.insert(d);
        for &c in kids.iter().take(a.top as usize) {
            if left == 0 {
                r.truncated = true;
                break;
            }
            left -= 1;
            r.listed.insert(c);
            if counted(t, c) {
                queue.push_back((c, k + 1));
            }
        }
    }
    r
}

/// The subfolders of `d` at `depth` (1: the scanned folder's own), largest first by the metric:
/// the ones `rows` listed (`--top` biggest within the row budget), then one `rest` entry for those
/// cut. Each one's share is of `d`, as the window's tree shows it; its children down to `--depth`
/// (null below that, and for a folder the row budget never reached: not listed here, where `[]`
/// says it has none).
fn level(t: &Tree, d: u32, depth: u32, a: &ScanArgs, rows: &Rows) -> Vec<Item> {
    let m = a.metric;
    let whole = t.node(d).value(m);
    let kids = dir_kids(t, d, m);
    let shown: Vec<u32> = kids.iter().take(a.top as usize).copied().filter(|c| rows.listed.contains(c)).collect();
    let mut out: Vec<Item> = shown
        .iter()
        .map(|&c| {
            let x = t.node(c);
            let (name, l1) = lossy(&t.name_units(c));
            let (path, l2) = lossy(&t.path_units(c));
            let unknown = unknown(t, c);
            let counted = !unknown && !x.has(tree::LINK);
            let (files, folders) = t.counts(c);
            Item::Folder(Box::new(Folder {
                name,
                path,
                lossy: l1 || l2,
                bytes: (!unknown).then_some(x.size),
                on_disk_bytes: (!unknown).then_some(x.alloc),
                // A link is not gone into: it counts 0 (help says so), never null (unreadable).
                files: (!unknown).then_some(if counted { files } else { 0 }),
                folders: (!unknown).then_some(if counted { folders } else { 0 }),
                share_pct: if unknown { None } else { pct(x.value(m), whole) },
                note: note(t, c),
                children: (counted && depth < a.depth && rows.expanded.contains(&c)).then(|| level(t, c, depth + 1, a, rows)),
            }))
        })
        .collect();
    if kids.len() > shown.len() {
        let cut = &kids[shown.len()..];
        let known: Vec<&tree::Node> = cut.iter().filter(|&&c| !unknown(t, c)).map(|&c| t.node(c)).collect();
        let (bytes, on_disk_bytes) = known.iter().fold((0u64, 0u64), |(b, o), x| (b + x.size, o + x.alloc));
        let any = !known.is_empty();
        let unknown = (cut.len() - known.len()) as u64;
        out.push(Item::Rest { rest: Rest { count: cut.len() as u64, unknown, bytes: any.then_some(bytes), on_disk_bytes: any.then_some(on_disk_bytes) } });
    }
    out
}

// ---------- moves ----------

#[derive(Serialize)]
struct MovesResult {
    summary: String,
    moves: Vec<MoveRow>,
    moves_total: u64,
    unreadable: Vec<BadRow>,
    unreadable_total: u64,
    more: bool,
}

#[derive(Serialize)]
struct MoveRow {
    id: String,
    state: &'static str,
    phase: &'static str,
    folder: String,
    target: String,
    files: u64,
    bytes: u64,
    started: Option<String>,
}

#[derive(Serialize)]
struct BadRow {
    file: String,
    #[serde(skip_serializing_if = "is_false")]
    lossy: bool,
    why: &'static str,
}

/// A move's state as the journal says it (never whether a window is acting on it right now).
fn state_word(p: Phase) -> &'static str {
    match p {
        Phase::Done => "moved",
        Phase::Copying | Phase::Aside | Phase::Linking | Phase::Removing => "move_unfinished",
        Phase::BackCopying | Phase::BackAside | Phase::BackSwapped => "move_back_unfinished",
    }
}

/// The journal's phase as a word.
fn phase_word(p: Phase) -> &'static str {
    match p {
        Phase::Copying => "copying",
        Phase::Aside => "aside",
        Phase::Linking => "linking",
        Phase::Removing => "removing",
        Phase::Done => "done",
        Phase::BackCopying => "back_copying",
        Phase::BackAside => "back_aside",
        Phase::BackSwapped => "back_swapped",
    }
}

/// Why a journal file was not read, as a word: the journal reader's own reasons
/// (`relocate::journal::parse`, `read_all`), never its text (which can quote a path from the file).
pub fn why_word(why: &str) -> &'static str {
    if why.starts_with("it is larger than") {
        "too_big"
    } else if why.starts_with("not a journal") {
        "not_a_journal"
    } else if why.starts_with("its id is not") {
        "bad_id"
    } else if why.starts_with("a path in it") {
        "bad_path"
    } else if why.starts_with("its permissions") {
        "bad_permissions"
    } else if why.starts_with("its name and its id differ") {
        "name_differs"
    } else if why == WHY_LINK {
        "link"
    } else if why == WHY_NOT_A_FILE {
        "not_a_file"
    } else {
        "unreadable"
    }
}

/// `read_moves`' own reasons for a file it did not read (`why_word` turns them into words).
const WHY_LINK: &str = "it is a link or another name of a file, never read";
const WHY_NOT_A_FILE: &str = "it is not a plain file, never opened";

/// Why the move journal was not read at all (`read_moves`).
#[derive(Debug, PartialEq)]
pub enum NotRead {
    /// The guard refused the journal folder or a folder on its way (its word: `link`, `network`,
    /// `placeholder`, `not_a_folder`, ...), with Windows' error code for `unknown_folder`.
    Refused(&'static str, Option<u32>),
    /// More than JOURNAL_ENTRIES entries: no folder the window keeps.
    TooMany,
    /// Windows refused to list it (its error code).
    Io(Option<i32>),
}

/// The move journal as `moves` reads it, through the family's guard (B-Space-1), never through
/// the window's reader (`Journal::read_all` lists and opens by path, following a link at `moves`
/// or at a file in it). The folder `moves` is held from the drive down as the app's own
/// (`cli_guard::own_folder` with VibeSpace's data folder itself as `data`; never made: none is no
/// journal), so a link from the data folder down, a share or a placeholder means nothing is read
/// (`NotRead`). Then one listing; each `*.json` in it is judged by its entry first (a link of any
/// kind, or anything but a plain file, is never opened), opened as itself through the held folder
/// (`open_at`), refused unread when it has another name (a hard link: its bytes are some other
/// file's too), and read at most MAX_JOURNAL and one byte for the window's own parser to judge.
/// The folder is held only while this runs.
pub fn read_moves(local_data: &Path) -> Result<Journals, NotRead> {
    use std::io::Read;
    let own = match guard::own_folder(local_data, &["moves"], false) {
        Ok(o) => o,
        Err(WalkRefusal::Missing { .. }) => return Ok((Vec::new(), Vec::new())),
        Err(r) => return Err(NotRead::Refused(r.word(), r.os_error())),
    };
    let listing = own.list(JOURNAL_ENTRIES).map_err(|e| match e {
        AtError::Io(e) => NotRead::Io(e.raw_os_error()),
        e => NotRead::Refused(e.word(), None),
    })?;
    if listing.cut {
        return Err(NotRead::TooMany);
    }
    let (mut out, mut bad) = (Vec::new(), Vec::new());
    for e in &listing.entries {
        let name = Path::new(&e.name);
        if name.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let not = |why: &str| BadJournal { file: PathBuf::from(&e.name), why: why.into() };
        if e.is_link() {
            bad.push(not(WHY_LINK));
            continue;
        }
        if !e.is_plain_file() {
            bad.push(not(WHY_NOT_A_FILE));
            continue;
        }
        let mut f = match guard::open_at(own.held(), &e.name) {
            Ok(f) => f,
            // Gone since the listing (a move put back meanwhile): no journal.
            Err(ReadRefusal::Missing) => continue,
            Err(ReadRefusal::Link) => {
                bad.push(not(WHY_LINK));
                continue;
            }
            Err(ReadRefusal::NotAFile | ReadRefusal::Device) => {
                bad.push(not(WHY_NOT_A_FILE));
                continue;
            }
            Err(_) => {
                bad.push(not("unreadable"));
                continue;
            }
        };
        match names_of(&f) {
            Some(1) => {}
            Some(_) => {
                bad.push(not(WHY_LINK));
                continue;
            }
            None => {
                bad.push(not("unreadable"));
                continue;
            }
        }
        let mut b = Vec::new();
        let read = (&mut f).take(MAX_JOURNAL + 1).read_to_end(&mut b);
        drop(f);
        if read.is_err() {
            bad.push(not("unreadable"));
            continue;
        }
        match parse_journal(&b) {
            Ok(r) if name.file_stem().is_some_and(|s| s.to_string_lossy() == r.id) => out.push(r),
            Ok(_) => bad.push(not("its name and its id differ")),
            Err(why) => bad.push(not(&why)),
        }
    }
    out.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.id.cmp(&b.id)));
    Ok((out, bad))
}

/// How many names (hard links) an opened file has, asked through its handle; None when Windows
/// does not say.
fn names_of(f: &std::fs::File) -> Option<u32> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{FILE_STANDARD_INFO, FileStandardInfo, GetFileInformationByHandleEx};
    // SAFETY: a plain C struct of numbers, for which all zero bytes is a valid value.
    let mut s: FILE_STANDARD_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: the open file's handle (kept open by `f` for the call) and a struct of the size given.
    let ok = unsafe { GetFileInformationByHandleEx(f.as_raw_handle() as _, FileStandardInfo, (&mut s as *mut FILE_STANDARD_INFO).cast(), size_of::<FILE_STANDARD_INFO>() as u32) } != 0;
    ok.then_some(s.NumberOfLinks)
}

/// The journal not read at all, as the document's error: the guard's word in `state`.
fn not_read(n: NotRead) -> Failure {
    const REFUSED: &str = "VibeSpace's move journal folder is not a plain folder of its own on this PC, so nothing in it was read.";
    match n {
        NotRead::Refused(word, code) => {
            let f = Failure::refused(REFUSED, word);
            match code {
                Some(c) => f.with_detail(crate::scan::error_text(c)),
                None => f,
            }
        }
        NotRead::TooMany => Failure::refused("VibeSpace's move journal folder holds more entries than VibeSpace ever writes there, so nothing in it was read.", "too_big"),
        NotRead::Io(code) => {
            let f = Failure::new("io", "VibeSpace's move journal folder could not be listed.");
            match code {
                Some(c) => f.with_detail(crate::scan::error_text(c as u32)),
                None => f,
            }
        }
    }
}

/// The move journal, read only (`read_moves`: never renamed, removed or locked): the moves not
/// finished first, then the newest; at most `--limit` of each list. Not read at all: why
/// (`not_read` makes the error of it).
fn moves(a: &MovesArgs, s: &Services) -> Result<MovesResult, NotRead> {
    let (mut records, bad) = (s.moves)()?;
    records.sort_by(|x, y| (x.phase == Phase::Done).cmp(&(y.phase == Phase::Done)).then(y.at.cmp(&x.at)).then(x.id.cmp(&y.id)));
    let count = |w: &str| records.iter().filter(|r| state_word(r.phase) == w).count() as u64;
    let (moved, open, back) = (count("moved"), count("move_unfinished"), count("move_back_unfinished"));
    let limit = a.limit as usize;
    let more = records.len() > limit || bad.len() > limit;
    let (moves_total, unreadable_total) = (records.len() as u64, bad.len() as u64);
    let rows = records
        .iter()
        .take(limit)
        .map(|r| MoveRow {
            id: r.id.clone(),
            state: state_word(r.phase),
            phase: phase_word(r.phase),
            folder: r.source.clone(),
            target: r.target.clone(),
            files: r.files,
            bytes: r.bytes,
            started: u32::try_from(r.at).ok().and_then(rfc3339),
        })
        .collect();
    let unreadable = bad
        .iter()
        .take(limit)
        .map(|b| {
            // A name from the folder's listing: cleaned of invisible characters and capped, as a
            // name the volume can store is never longer.
            let (file, lossy) = shown(Path::new(b.file.file_name().unwrap_or(b.file.as_os_str())));
            BadRow { file: crate::tree::clean_max(&file, 255), lossy, why: why_word(&b.why) }
        })
        .collect();
    use crate::format::plural;
    let mut said = Vec::new();
    if records.is_empty() {
        said.push("No folder has been moved with VibeSpace.".to_string());
    } else {
        said.push(format!("{} moved to another drive.", plural(moved, "folder", "folders")));
    }
    if open > 0 {
        said.push(format!("{} did not finish.", plural(open, "move", "moves")));
    }
    if back > 0 {
        said.push(format!("{} back did not finish.", plural(back, "move", "moves")));
    }
    if !bad.is_empty() {
        said.push(format!("{} could not be read.", plural(bad.len() as u64, "journal file", "journal files")));
    }
    Ok(MovesResult { summary: said.join(" "), moves: rows, moves_total, unreadable, unreadable_total, more })
}
