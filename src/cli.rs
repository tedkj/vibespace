//! The command line, for scripts and AI agents: `VibeSpace-cli.exe <command> [arguments]`
//! (contract 2, the same in every VibeWare app), a console program beside the window's exe. It
//! answers with exactly one JSON document on stdout and an exit code, and does nothing else: no
//! window, dialog, tray, elevation, release-list check or prefs write. It lists the drives, scans a
//! folder with the window's own scanner (`scan::scan`, the same walker and the same rules for
//! links, cloud placeholders, hard links, compressed and sparse files and folders it cannot read)
//! and builds the window's lists from the tree it made (folders, types, largest files, the CSV),
//! and it reads the move journal (`moves`). `recycle` (2026-11-26) moves files and
//! folders to the Recycle Bin as the window's Move to Recycle Bin does, plan then apply, with the
//! window's own checks (`before`/`after`, `doomed`) and the shell's Recycle Bin behind a progress
//! sink that refuses any item the shell would delete for good (`shell::recycle_guarded`, measured).
//! `plan move` / `plan move-back` / `apply` / `finish` / `forget` (2026-11-30) are the
//! window's Move to another drive, Move back, Finish / Put it back and Forget this record, done by the
//! window's own engine and journal around folders held for the whole command (`Hold`, `Confined`);
//! `start apply|finish`, `status`, `stop` and `runs` run them in the background (`cli_runs`). The
//! files it writes are `--out`'s, `--csv`'s, its plans and runs, and the move journal it shares with
//! the window.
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
//! anything opens it: `cli_guard`, the family's path rule).
//!
//! VibeSpace-cli.exe's `main` (src/bin/vibespace-cli.rs) hands over its arguments and the real
//! services (`Services::real`) and exits with the code `run` gives back; the tests hand over fakes.
//!
//! An error's `message` is always one of the fixed sentences here or in `cli_core`: what the
//! caller typed and what came from the disk goes beside it, in `path`, `value`, `detail`, `state`
//! and `lossy`.

use crate::cli_core::{self as core, Arg, Call, Cmd, Def, Failure, Opt, Outcome, Type, lossy, lossy_os, pct};
use crate::cli_guard::{self as guard, AtError, Checked, Places, ReadRefusal, Refusal, WalkRefusal};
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
    purpose: "List the folders VibeSpace moved to another drive (its move journal), and any move or move back that did not finish. Read-only: finish completes a move that did not finish and forget drops its record, as the window's Finish and Forget this record do.",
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
    purpose: "Shows what takes the room on a drive or in a folder: the biggest folders, the largest files and the file types, and the folders VibeSpace moved to another drive; moves files and folders to the Recycle Bin, and moves a big folder to another drive leaving a link at its old path (and back again), as the window does (plan, then apply). What it removes is never the only copy: recycle sends to the Recycle Bin; a move removes the original only once every file of it is read and found in the copy; finish puts an unfinished move back, removing its copy, only once every file of that copy is read and found to be a copy of the original, cut short at most; the folder a move (or a move back) was making when it failed itself, or was put back, goes by the identity it recorded when it made it.",
    internal: INTERNAL,
    servers: "with no drive letter mapped to it that VibeSpace has not scanned lately",
    commands: &[core::HELP, core::VERSION, DRIVES, SCAN, MOVES, RECYCLE, PLAN, APPLY, FINISH, FORGET, START, STATUS, STOP, RUNS, DETACHED],
    // A scan stopped at --max; the guard's words for a move journal folder not read (`read_moves`:
    // `link` and `too_big` are core's, the others the walk's, `cli_guard::WALK_STATES`); every
    // other word VibeSpace says is core's (the guard's refusals); `moves` with VibeSpace's own
    // folder not on this PC (PROFILE_OFF_PC).
    // recycle's own words: an elevated shell, a plan applied already or too old or not
    // VibeSpace's, and the held-folder writer's and reader's words for its plans folder.
    // The moves' words (plan, apply, finish, forget: the engine's refusals and failures as words,
    // `MOVE_REFUSALS`, `MOVE_FAILED`), and the run module's (start, status, stop, runs).
    states: &[
        "time_limit",
        "link",
        "too_big",
        "network",
        "odd_name",
        "placeholder",
        "too_deep",
        PROFILE_OFF_PC,
        "elevated",
        "applied",
        "expired",
        "not_a_plan",
        "not_a_file",
        "busy",
        "not_found",
        "device",
        "link_elsewhere",
        "not_a_folder",
        "unreadable",
        // moves
        "special_folder",
        "online_only",
        "drive",
        "journal_place",
        "system_folder",
        "own_folder",
        "onedrive",
        "not_fixed",
        "no_links_on_drive",
        "needs_admin",
        "in_use",
        "may_not_link",
        "inside_itself",
        "same_drive",
        "unknown_drive",
        "removable",
        "exists",
        "links_inside",
        "special_inside",
        "online_inside",
        "too_big_for_fat",
        "no_room",
        "another_move",
        "in_use_unknown",
        "link_changed",
        "copy_changed",
        "in_the_way",
        "not_movable",
        "stopped",
        "changed",
        "changed_while_moving",
        "verify_failed",
        "copy_failed",
        "link_failed",
        "journal",
        "unfinished",
        "not_done",
        "stuck",
        "moved",
        "dev_home",
        // the run module's (start, status, stop, runs)
        "interrupted",
        "cap",
        "record_broken",
        "bad_settle",
        "live_run",
        "lock_broken",
        "slot_broken",
        "not_begun",
        "ended_at_start",
        "not_prepared",
        "not_ours",
        "not_ended",
        "bad_config",
        "place_refused",
        "place_moved",
        "place_unpinned",
        "other_build",
        "bad_name",
        "pending",
        "bad_body",
        "relative_place",
        "not_run_file",
        "running",
        "gone",
        "not_finished",
    ],
    // A run file named by its path is read as an input file (status).
    reads_files: true,
    run_id: Some(crate::cli_runs::is_id),
    on_panic: Some(panic_marks_run),
    on_refused: Some(copy_refused),
    notes: &[
        "VibeSpace's command line changes nothing on disk but the --out and --csv files, what recycle moves to the Recycle Bin, what apply and finish move (a folder copied to another drive with a link left at its old path, or moved back), and its own files in VibeSpace's folder (plans, runs, and the move journal it shares with the window). It reads VibeSpace's \"Scanned lately\" list (to know which servers you scan), never changing it.",
        "It never opens a window, dialog or tray icon, never asks for administrator rights and never changes the window's settings; plan, apply, finish, forget and recycle run from an ordinary shell only (elevated otherwise). It never starts a program but its own background copy (start). Network traffic only as the command needs it: drives asks every drive, mapped network drives included, for its label and size, and scan reads the path you give, a network path too (on a server with a drive letter mapped to it, or one in \"Scanned lately\"); a move never reaches beyond this PC's own drives. No update or release-list check. VibeSpace's own folders are named without Windows checking them, and a profile kept on a server is never opened: moves and the move commands then answer profile_off_pc, and an output into those folders is refused (own_folder) by its text alone.",
        "Moves: plan move (or plan move-back) shows what the window's plan dialog shows and saves a plan; apply carries it out once, with the window's own engine and journal; start apply runs it in the background (status, stop, runs). A move that did not finish (a kill, a power cut) is listed by moves and completed by finish, or by the window's Finish; forget drops the record of one, as the window's Forget this record. The window and the command line act on each other's moves; one move is worked on by one of them at a time (busy). A link at VibeSpace's own runs folder refuses background runs.",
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
    /// A portable copy's exe folder, where `VibeSpace-data` is made right before the first write
    /// (`make_data_root`); None for an installed copy.
    pub portable: Option<PathBuf>,
    /// The move journal's folder below `local_data`, as parts (`relocate::moves_parts`: a folder
    /// per PC for a portable copy).
    pub moves_parts: Vec<String>,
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
    /// Whether a drive root (`X:\`, from a path's text) is a fixed drive of this PC (`fixed_root`:
    /// the drive table only, nothing contacted).
    pub fixed: FixedFn,
    /// The Recycle Bin's settings and room on the drive of a root (`shell::bin_of`).
    pub bin: Box<dyn Fn(&Path) -> crate::shell::Bin>,
    /// The shell's Recycle Bin with the guard (`shell::recycle_guarded`, `guarded_flags`).
    pub recycle: RecycleFn,
    /// OneDrive's folders, compared by text only (`relocate::onedrive_folders`).
    pub onedrive: Box<dyn Fn() -> Vec<PathBuf>>,
    /// The disk a move goes through (`relocate::fs::Real`; the engine's fake drives in the tests
    /// and, in a dev-hooks build, `relocate_disk`).
    pub relocate_fs: Arc<dyn crate::relocate::fs::Fs>,
    /// What a move refuses to touch and where its journal is (`relocate::Env::system_by`, the known
    /// folders fetched unverified), made when a move command needs it.
    pub relocate_env: Box<dyn Fn() -> crate::relocate::Env>,
    /// `start`: a detached copy of this exe (`cli_runs::spawn_detached`; a stand-in in tests).
    pub spawn: SpawnFn,
    /// Whether a process (pid, start) still runs (`cli_runs::process_alive`).
    pub alive: Box<dyn Fn(u32, Option<i64>) -> bool>,
    /// A dev-hooks build started without VIBESPACE_DEV_HOME: the move and run commands refuse
    /// (`dev_home`), so a test build never works in the real profile's folders.
    pub dev_home_missing: bool,
}

/// A detached copy of this exe started with these arguments in this folder.
pub type SpawnFn = Box<dyn Fn(&[OsString], &Path) -> Result<crate::cli_runs::Process, String>>;

impl Services {
    pub fn real() -> Services {
        let Home { paths: p, portable, also } = folders();
        let (prefs, local) = (p.config.join("prefs.json"), p.local_data.clone());
        let (env_local, env_config) = (p.local_data.clone(), p.config.clone());
        // A portable copy keeps each PC's moves apart (`relocate::moves_parts`).
        let per_pc = portable.is_some();
        let moves_parts = crate::relocate::moves_parts(per_pc);
        let parts = moves_parts.clone();
        let home = dev_home();
        let relocate_fs = relocate_disk(home.as_deref());
        Services {
            relocate_fs,
            relocate_env: Box::new(move || crate::relocate::Env::system_by(&env_local, &env_config, &crate::host::known_folder_unverified).per_pc(per_pc, &env_local)),
            spawn: Box::new(crate::cli_runs::spawn_detached),
            alive: Box::new(crate::cli_runs::process_alive),
            dev_home_missing: cfg!(feature = "dev-hooks") && home.is_none(),
            drives: Box::new(crate::drives::list),
            drive_info: Arc::new(crate::drives::info),
            drive_wait: DRIVE_WAIT,
            scan: Box::new(scan_bounded),
            write: Box::new(guard::write_output),
            probe: Box::new(guard::probe),
            own: [p.config, p.local_data.clone()].into_iter().chain(also).collect(),
            local_data: p.local_data,
            elevated: guard::elevation(),
            protect_system: guard::elevation() != Some(false),
            // A portable copy's list came from every PC the stick visited: its servers widen the path
            // rule nowhere.
            remembered: if per_pc { Box::new(Vec::new) } else { Box::new(move || recent_servers(&prefs)) },
            connected: Box::new(guard::session_servers),
            moves: Box::new(move || read_moves(&local, &parts)),
            portable,
            moves_parts,
            csv_format: Box::new(crate::host::csv_format),
            fixed: Box::new(fixed_root),
            bin: Box::new(crate::shell::bin_of),
            recycle: Box::new(|sent: &[crate::shell::Sent]| crate::shell::recycle_guarded(sent, crate::shell::guarded_flags())),
            onedrive: Box::new(crate::relocate::onedrive_folders),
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

/// The app's folders as the command line takes them: the ones in use (`paths`), a portable
/// copy's exe folder (where `VibeSpace-data` is made right before the first write), and the other
/// place the window's folders could be (`also`: the app's own too).
pub struct Home {
    pub paths: crate::host::Paths,
    pub portable: Option<PathBuf>,
    pub also: Vec<PathBuf>,
}

/// The app's own folders, as the window has them: its settings and its local data
/// (`host::paths_unverified`: named without Windows checking them, so a profile redirected to a
/// share is never contacted to find them; their text is judged where they are used,
/// `cli_guard::protected_on_pc`, `cli_guard::on_this_pc`), or a portable copy's beside the exe (a
/// `portable` file there, or a removable disk, decided from the exe's final path without writing
/// a probe file, which the window's check does), or a dev home's in a dev-hooks build with
/// VIBESPACE_DEV_HOME set, as the window's `main` takes it. The command line reads prefs.json's
/// `recent` and the move journal there, and writes its plans, the move journal and its background
/// runs.
pub fn folders() -> Home {
    let exe = crate::portable::final_path(&std::env::current_exe().unwrap_or_default());
    let installed = crate::host::paths_unverified();
    let beside = exe.parent().map(crate::portable::paths);
    #[allow(unused_mut)]
    let mut home = match crate::portable::portable_dir(&exe) {
        Some(d) => Home { paths: crate::portable::paths(&d), portable: Some(d), also: vec![installed.config, installed.local_data] },
        None => Home { paths: installed, portable: None, also: beside.map(|b| vec![b.config, b.local_data]).unwrap_or_default() },
    };
    // Live checks only: a dev home stands in for the profile's folders. Never in a shipped build.
    if let Some(h) = dev_home() {
        home = Home { paths: crate::host::Paths { config: h.join("config"), local_data: h.join("local") }, portable: None, also: Vec::new() };
    }
    home
}

/// A dev-hooks build's dev home (VIBESPACE_DEV_HOME); always None in a shipped build.
fn dev_home() -> Option<PathBuf> {
    #[cfg(feature = "dev-hooks")]
    if let Some(home) = std::env::var_os("VIBESPACE_DEV_HOME").filter(|h| !h.is_empty()) {
        return Some(PathBuf::from(home));
    }
    None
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
    if !prefs.parent().is_some_and(guard::on_this_pc) {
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
/// nothing there is opened (core's word). The own folders are split by
/// `cli_guard::protected_on_pc` and an output inside one off this PC is refused by its text
/// alone (`cli_core::off_pc_refusal`).
pub use crate::cli_core::PROFILE_OFF_PC;

/// The refusal for a command whose own folder is not on this PC, ending with what was not done
/// (`then`). A portable copy's folder is VibeSpace-data beside the exe, so there the reason is
/// where the copy runs from, not where the profile is kept.
fn own_off_pc(s: &Services, then: &str) -> Failure {
    let why = if s.portable.is_some() {
        "VibeSpace-data is not on this PC (this portable copy runs from a network share)"
    } else {
        "VibeSpace's own folder is not on this PC (this user's profile is kept on a server)"
    };
    Failure::refused(format!("{why}, so {then}."), PROFILE_OFF_PC)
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
    Recycle(RecycleArgs),
    Move(MoveLine),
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
        "plan" | "apply" | "finish" | "forget" | "status" | "stop" | "runs" => Command::Move(move_line(p)?),
        "recycle" => {
            use std::os::windows::ffi::OsStrExt;
            let step = match p.args.first().and_then(|s| s.to_str()) {
                Some("plan") => Step::Plan,
                Some("apply") => Step::Apply,
                _ => Step::History,
            };
            let targets: Vec<OsString> = p.args.iter().skip(1).cloned().collect();
            match step {
                Step::Plan if targets.is_empty() => return Err(core::usage(&APP, cmd, "recycle plan needs the files and folders to move to the Recycle Bin.", None)),
                Step::Plan if targets.len() > RECYCLE_MAX => return Err(core::usage(&APP, cmd, "recycle plan takes at most 1000 files and folders.", None)),
                Step::Plan => {
                    if let Some(t) = targets.iter().find(|t| t.is_empty() || t.encode_wide().all(|c| c == u16::from(b' '))) {
                        return Err(core::usage(&APP, cmd, "A file or folder to move cannot be empty.", Some(t)));
                    }
                }
                Step::Apply if targets.len() != 1 || !targets[0].to_str().is_some_and(is_plan_id) => {
                    return Err(core::usage(&APP, cmd, "recycle apply takes one plan id, as recycle plan gave it.", targets.first().map(OsString::as_os_str)));
                }
                Step::History if targets.len() > 1 || targets.first().is_some_and(|t| !t.to_str().is_some_and(is_plan_id)) => return Err(core::usage(&APP, cmd, "recycle history takes nothing or one plan id.", Some(&targets[0]))),
                _ => {}
            }
            Command::Recycle(RecycleArgs { step, targets, limit: number("--limit") as usize })
        }
        _ => {
            // Exactly as given: only a `"` that cmd's quoting left at the end goes (`"D:\My
            // Files\"` arrives as `D:\My Files"`), since no Windows name holds one.
            use std::os::windows::ffi::{OsStrExt, OsStringExt};
            let mut units: Vec<u16> = p.args.first().map(|a| a.encode_wide().collect()).unwrap_or_default();
            if units.last() == Some(&u16::from(b'"')) {
                units.pop();
            }
            // Empty or only spaces: no path at all. A leading space otherwise is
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
    // The background copy's line has no --out or --overwrite (its run file is its answer).
    if p.started_by() == Some(CHILD) {
        return Ok(Line { command, out: None, overwrite: false });
    }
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
    RecyclePlan(Box<RecyclePlanResult>),
    RecycleApply(RecycleApplyResult),
    RecycleHistory(RecycleHistoryResult),
    J(core::J),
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
    // The hooks write into the runs folder (a background copy's refusal, its panic): only one on
    // this PC is handed to them, and never a portable one behind a link (`data_link_refusal`).
    let home = folders();
    if guard::on_this_pc(&home.paths.local_data) && !home.portable.as_deref().is_some_and(crate::portable::data_root_is_link) {
        let _ = LOCAL_DATA.set(home.paths.local_data);
    }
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


/// The document and the exit code for a command line (`cli_core::execute`): 0 did everything
/// asked, 1 did not (the document says what happened), 2 the line was wrong. `--out` gets the
/// same document on every outcome but a wrong line and a refused `--out`.
pub fn execute(args: &[OsString], s: &Services) -> (String, i32) {
    let write: &core::Writer = &*s.write;
    // The own folders not on this PC are never opened; an output into one is refused by its text.
    let (protected, off_pc) = guard::protected_on_pc(&s.own, s.protect_system);
    let world = core::World { places: s, probe: &*s.probe, write, protected, elevated: s.elevated, cwd: std::env::current_dir().unwrap_or_default() };
    if let Some(refused) = core::off_pc_refusal(&APP, args, &world, &off_pc) {
        return refused;
    }
    // Keyed on the folder `moves` and recycle's plans really open (local data): settings kept
    // on a server (Roaming) stop neither.
    let journal_off_pc = off_pc.contains(&s.local_data);
    // A portable copy whose VibeSpace-data, or its config or local, is a link: the commands that
    // read or write those folders refuse, as the window goes read-only (checked as each starts).
    let data_link = s.portable.as_deref().and_then(crate::portable::data_link);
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
        Command::Moves(_) | Command::Recycle(_) | Command::Move(_) if data_link.is_some() => Outcome::fail(data_link_refusal(data_link.as_deref().unwrap_or(Path::new("")))),
        // The journal's folder is not on this PC: nothing there is opened.
        Command::Moves(_) if journal_off_pc => Outcome::fail(own_off_pc(s, "the move journal was not read")),
        Command::Moves(a) => match moves(&a, s) {
            Ok(r) => Outcome::ok(Res::Moves(r)),
            Err(n) => Outcome::fail(not_read(n)),
        },
        Command::Scan(a) => scan(&a, s, call),
        Command::Recycle(a) => recycle(&a, s, journal_off_pc),
        Command::Move(m) => moving(m, call, s, journal_off_pc),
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

/// A folder nothing is known of (no access, could not be read, not read, online only and not
/// listed): its size and counts are unknown, not 0 (the window shows a dash).
fn unknown(t: &Tree, n: u32) -> bool {
    t.node(n).flags & (tree::NO_ACCESS | tree::PENDING | tree::ONLINE | tree::UNREADABLE) != 0 && !t.has_children(n)
}

/// A scan path that is not scanned: the error's code, its fixed sentence (a refusal's is core's,
/// the family's words for a refused input path: `cli_core::role_refusal`) and the word for it.
#[derive(Debug, PartialEq)]
pub struct NotScanned {
    pub code: &'static str,
    pub message: String,
    pub state: Option<&'static str>,
}

/// The folder the scanner gets for what was named, or why there is none. First the family's path
/// rule on the text alone (`cli_guard::check_path`: a share only on a server the person uses,
/// no device, object or verbatim-share form, no stream), so nothing is opened for a path it
/// refuses; that gives the exact path made absolute and verbatim. Then a file
/// stands for the folder it is in, decided on that same absolute path. A device is refused;
/// nothing at the path (or a name no file can have) is not_found; a path that,
/// opened, leads through a link off the drive or server it names is refused (`link_elsewhere`).
pub fn scan_target(given: &Path, cwd: &Path, places: &dyn Places, probe: &dyn Fn(&Checked) -> Probe) -> Result<Checked, NotScanned> {
    // Core's input words, but for the two that speak of a file only (scan takes a folder or a
    // file standing for its folder).
    let refused = |r: Refusal| {
        let message = match r {
            Refusal::Device => "The folder path names a device, not a folder or a file, so nothing was done.".to_string(),
            Refusal::NotAPath => "The folder path is not a path VibeSpace can use, so nothing was done.".to_string(),
            _ => core::role_refusal(&APP, core::PathRole::Input, "folder", given, r).message,
        };
        NotScanned { code: "refused", message, state: Some(r.word()) }
    };
    let path = guard::check_path(given, cwd, places).map_err(refused)?;
    match probe(&path) {
        Probe::Missing => Err(NotScanned { code: "not_found", message: "There is no folder or file at that path.".into(), state: None }),
        Probe::File => Ok(path.parent().unwrap_or(path)),
        Probe::Device => Err(refused(Refusal::Device)),
        Probe::Elsewhere => Err(refused(Refusal::LinkElsewhere)),
        // A probe with no answer is a refusal (the family's rule): where the path leads was never
        // checked.
        Probe::Unknown => Err(refused(Refusal::UnknownFolder)),
        Probe::Folder => Ok(path),
    }
}

fn scan(a: &ScanArgs, s: &Services, call: &Call) -> Outcome<Res> {
    let path = match scan_target(&a.path, &call.world.cwd, s, &*s.probe) {
        Ok(p) => p,
        Err(n) => return fail(n.code, &n.message, n.state, shown(&a.path), None),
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
    // A scan stopped at its limit is a result and an error at once (`partial`): what was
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

/// One or a few plain sentences, sizes, counts and shares only: no file or folder name ever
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
    let mut dirs: Vec<u32> = t.children(d).filter(|&c| t.node(c).is_dir()).collect();
    dirs.sort_unstable_by(|&a, &b| t.compare(a, b, m));
    dirs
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
        // Once the budget is spent only the presence of subfolders matters. A folder
        // with none still has an empty list of children, even on the last row.
        if left == 0 && a.top != 0 && t.children(d).any(|c| t.node(c).is_dir()) {
            r.truncated = true;
            continue;
        }
        r.expanded.insert(d);
        if left == 0 || a.top == 0 {
            continue;
        }
        for c in dir_kids(t, d, a.metric).into_iter().take(a.top as usize) {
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

/// The move journal as `moves` reads it, through the family's guard, never through
/// the window's reader (`Journal::read_all` lists and opens by path, following a link at `moves`
/// or at a file in it). The folder `moves` is held from the drive down as the app's own
/// (`cli_guard::own_folder` with VibeSpace's data folder itself as `data`; never made: none is no
/// journal), so a link from the data folder down, a share or a placeholder means nothing is read
/// (`NotRead`). Then one listing; each `*.json` in it is judged by its entry first (a link of any
/// kind, or anything but a plain file, is never opened), opened as itself through the held folder
/// (`open_at`), refused unread when it has another name (a hard link: its bytes are some other
/// file's too), and read at most MAX_JOURNAL and one byte for the window's own parser to judge.
/// The folder is held only while this runs.
pub fn read_moves(local_data: &Path, parts: &[String]) -> Result<Journals, NotRead> {
    use std::io::Read;
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let own = match guard::own_folder(local_data, &parts, false) {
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

// ---------- recycle (2026-11-26) ----------

/// Items in one plan at most (the window's selection is a person's; a thousand covers a big one).
pub const RECYCLE_MAX: usize = 1000;
/// A plan can be applied for this long after it was made (the window acts on the scan on screen).
pub const PLAN_HOURS: u128 = 24;
/// Plans, marks and outcomes are kept this long, then pruned.
const PLAN_KEEP_DAYS: u128 = 30;
/// The most of a plan or an outcome file read.
const PLAN_CAP: u64 = 8 << 20;
/// How long `recycle plan` (and again `recycle apply`) spends scanning the folders, in all.
pub const RECYCLE_SCAN: Duration = Duration::from_secs(100);
/// How many hex digits of the plan's SHA-256 its id carries.
const PLAN_HASH_HEX: usize = 24;
/// A row's state in a plan: why an item is not in it (the guard's words, then VibeSpace's).
pub const RECYCLE_STATES: &[&str] = &[
    "not_a_path",
    "relative",
    "device",
    "verbatim_share",
    "server_form",
    "unknown_server",
    "stream",
    "unknown_folder",
    "link_elsewhere",
    "not_found",
    "link",
    "network",
    "odd_name",
    "placeholder",
    "too_deep",
    "not_a_folder",
    "unreadable",
    "drive",
    "online_only",
    "no_recycle_bin",
    "would_delete_for_good",
    "no_room_in_bin",
    "not_scanned",
    "inside_another",
    "not_sent",
    "not_for_the_bin",
];
/// What happened to an item at `recycle apply`.
pub const FATE_VALUES: &[&str] = &["moved", "deleted_for_good", "stayed", "already_gone", "changed", "would_delete_for_good", "no_room_in_bin", "not_checked", "unknown"];

const RECYCLE: Cmd = Cmd {
    name: "recycle",
    purpose: "Move files and folders to the Recycle Bin, as the window's Move to Recycle Bin does, in two steps: recycle plan <path>... looks at each item (what it is, its size, and for a folder what the scanner finds in it) and saves a plan; recycle apply <plan id> looks at each again and moves the ones that are still exactly as planned. recycle history lists what earlier applies did. An item the Recycle Bin might not keep is refused before Windows is asked.",
    args: &[
        Arg { name: "step", ty: Type::Words(&["plan", "apply", "history"]), required: true, many: false, meaning: "plan, apply or history." },
        Arg {
            name: "target",
            ty: Type::Text("path or plan id"),
            required: false,
            many: true,
            meaning: "plan: the files and folders to move to the Recycle Bin (1 to 1000), each exactly as named, on a fixed drive of this PC. apply: the plan's id, exactly as plan gave it. history accepts a plan id to show the saved outcome of each item.",
        },
    ],
    options: &[core::limit(1, 1000, MOVES_LIMIT as u64, "How many items or earlier applies to list. Use 1000 to see every item of a plan.")],
    examples: &["recycle plan D:\\Downloads\\old.iso \"D:\\Videos\\2019\"", "recycle apply 001764000000000-01234-0123456789abcdef01234567", "recycle history --limit 10"],
    result: "plan: summary (counts and sizes in plain words, never a name), plan_id (it carries a check of the saved plan: apply refuses a plan file that is not byte for byte the one it names), expires (local time with its offset: apply refuses the plan after it), ready (true when at least one item can go), items [ { path, kind (file or folder), bytes, on_disk_bytes, files, folders, synced, unread_folders } ], items_total, refused [ { path, state } ] (not in the plan, with why: state_values), refused_total, totals { items, bytes, on_disk_bytes, files, folders }, synced (items kept in step with the cloud: deleting them here deletes them from the cloud and every other device too, as the window warns), unread_folders (folders inside whose contents the scanner could not read: the totals may be low), more. apply: summary (an item deleted for good is said first), plan_id, items [ { path, fate, state } ] (fate of fate_values; state: the guard's or VibeSpace's word beside not_checked), moved, moved_bytes (what the Recycle Bin rule counted for the items moved: a file's size, a folder's size or size on disk, whichever is larger; not what the drive gets back), deleted_for_good, history_saved (false: the outcome could not be kept for history), more. history with a plan id returns the saved apply result. A shortened list shows permanent deletions first, followed by other exceptions. history without an id: summary, applies [ { plan_id, state (done, or interrupted: applied but no outcome was kept), at, moved, not_moved, moved_bytes } ], applies_total, more. on_disk_bytes is null for a file (the folder scan counts it). A path is the item's exact path as found on disk.",
    notes: &[
        "Everything goes to this user's Recycle Bin on the item's own drive, where it can be put back from, and the space comes back once the bin is emptied, as in the window. Only fixed drives of this PC, judged by the path's text before anything is opened (a removable, network or mapped drive has no Recycle Bin: no_recycle_bin). Windows itself would delete an item for good, without asking, when the bin cannot take it; so an item is refused before Windows is asked when the bin is switched off (on that drive, or by a policy) or its settings cannot be read (would_delete_for_good), or when the item (with the others going to the same bin) is bigger than the room left in that bin (no_room_in_bin: empty the bin first; a file with several names in a folder, hard links, counts there once for each name, though the totals shown count it once). That is stricter than Windows, which makes room by deleting the oldest items in the bin for good; VibeSpace never lets older items go to make room. At apply each folder is scanned again and its size now is what counts. Online-only items (OneDrive files that are not on this PC), and folders holding one, are left out (online_only), as the window leaves them out.",
        "apply moves an item only while it is still the one the plan saw (the same drive and file id, the same time and size for a file, the same size and counts for a folder): one that changed is left (changed), one deleted meanwhile is already_gone. Right before Windows acts on each item it is checked once more by its file id; an item Windows offers that is not one of those sent is refused (not_sent). Between a folder's scan at apply and Windows' move there is an instant nothing can close: a file put into the folder then goes to the Recycle Bin with the folder, unreported. If that makes the folder bigger than the room left in its bin but still not bigger than the whole bin, Windows deletes older items in that bin for good to make room, and that is not reported; only a folder bigger than the whole bin is itself deleted for good (deleted_for_good). What happened is what Windows reports for each item: moved when it made the item's copy in the Recycle Bin; deleted_for_good when it removed the item without one (ok false, said first: with the checks above it happens only in that instant, and is reported when it does). A plan is applied once. There is no undo command: the Recycle Bin is the undo, as in the window. Links and junctions are never followed and are not moved (link); a name ending in a dot or a space cannot be reached by Windows' shell (odd_name).",
        "From an elevated shell recycle refuses (elevated): the window moves things to the Recycle Bin with the person's own rights, and a plan file in VibeSpace's own folder could be written by any program of the account. Run it from an ordinary shell.",
    ],
    values: &[("state", RECYCLE_STATES), ("fate", FATE_VALUES)],
    ..Cmd::EMPTY
};

/// The step of `recycle`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Plan,
    Apply,
    History,
}

#[derive(Debug, PartialEq)]
pub struct RecycleArgs {
    pub step: Step,
    /// plan: the items exactly as given; apply and (optionally) history: the plan id.
    pub targets: Vec<OsString>,
    pub limit: usize,
}

/// Whether a drive root (`X:\`) is a fixed drive of this PC: `GetDriveTypeW`, which reads the
/// drive table and contacts nothing.
pub type FixedFn = Box<dyn Fn(&Path) -> Result<(), String>>;

/// The shell's Recycle Bin with the guard (`shell::recycle_guarded` with `guarded_flags`).
pub type RecycleFn = Box<dyn Fn(&[crate::shell::Sent]) -> Result<(Vec<crate::shell::Seen>, Result<(), String>), crate::shell::Refusal>>;

/// `GetDriveTypeW` on a drive root: Ok only for a fixed drive (`DRIVE_FIXED`).
pub fn fixed_root(root: &Path) -> Result<(), String> {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    let w = crate::host::wide_path(root);
    // SAFETY: a NUL-ended root.
    match unsafe { GetDriveTypeW(w.as_ptr()) } {
        3 => Ok(()),
        t => Err(format!("drive type {t}")),
    }
}

fn now_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis()
}

/// `<ms since 1970, 15 digits>-<process id, 5 digits>-<24 lower-case hex digits: the start of the
/// SHA-256 of the saved plan>`: checked before an id goes near the file system.
pub fn is_plan_id(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 22 + PLAN_HASH_HEX
        && b[15] == b'-'
        && b[21] == b'-'
        && b.iter().enumerate().all(|(i, c)| match i {
            15 | 21 => true,
            0..=20 => c.is_ascii_digit(),
            _ => c.is_ascii_digit() || (b'a'..=b'f').contains(c),
        })
}

/// The id of a plan saved as `body` under `base` (`<ms>-<pid>`): the base and the start of the
/// body's SHA-256.
pub fn plan_id_for(base: &str, body: &[u8]) -> Option<String> {
    let d = crate::relocate::win::sha256(body).ok()?;
    let hex: String = d.iter().map(|b| format!("{b:02x}")).collect();
    Some(format!("{base}-{}", &hex[..PLAN_HASH_HEX]))
}

fn plan_time(id: &str) -> Option<u128> {
    id.get(..15)?.parse().ok()
}

fn plan_file_id(name: &str) -> Option<&str> {
    name.strip_suffix(".json").or_else(|| name.strip_suffix(".applied")).or_else(|| name.strip_suffix(".done"))
}

/// One planned item, bound: its exact path as walked, what the scan saw, and the identity apply
/// compares.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PlanItem {
    /// The walked path (verbatim, the volume's stored names): apply judges it again.
    pub path: PathBuf,
    pub dir: bool,
    pub serial: u64,
    pub id: u64,
    pub modified: u32,
    pub size: u64,
    pub alloc: Option<u64>,
    pub files: u64,
    pub folders: u64,
    pub synced: bool,
    pub unread_folders: u64,
}

/// A saved plan. Its id is `base` and the start of the SHA-256 of these exact bytes.
#[derive(Debug, Serialize, Deserialize)]
pub struct PlanFile {
    pub format: u32,
    pub base: String,
    pub items: Vec<PlanItem>,
}

/// What an apply did, kept for `history`.
#[derive(Debug, Serialize, Deserialize)]
struct DoneFile {
    id: String,
    at: u64,
    moved: u64,
    not_moved: u64,
    moved_bytes: u64,
    /// Older applies kept the counts alone. An empty list is a recorded outcome too.
    #[serde(default)]
    items: Option<Vec<FateRow>>,
}

#[derive(Serialize)]
struct PlannedRow {
    path: String,
    #[serde(skip_serializing_if = "is_false")]
    lossy: bool,
    kind: &'static str,
    bytes: u64,
    on_disk_bytes: Option<u64>,
    files: u64,
    folders: u64,
    synced: bool,
    unread_folders: u64,
}

#[derive(Serialize)]
struct RefusedRow {
    path: String,
    #[serde(skip_serializing_if = "is_false")]
    lossy: bool,
    state: &'static str,
}

#[derive(Serialize)]
struct RecycleTotals {
    items: u64,
    bytes: u64,
    on_disk_bytes: u64,
    files: u64,
    folders: u64,
}

#[derive(Serialize)]
struct RecyclePlanResult {
    summary: String,
    plan_id: String,
    expires: Option<String>,
    ready: bool,
    items: Vec<PlannedRow>,
    items_total: u64,
    refused: Vec<RefusedRow>,
    refused_total: u64,
    totals: RecycleTotals,
    synced: u64,
    unread_folders: u64,
    more: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct FateRow {
    path: String,
    #[serde(default, skip_serializing_if = "is_false")]
    lossy: bool,
    fate: String,
    state: Option<String>,
}

/// Keep plan order when everything fits. Otherwise show permanent deletions first.
fn limited_fates(mut rows: Vec<FateRow>, limit: usize) -> Vec<FateRow> {
    if rows.len() > limit {
        rows.sort_by_key(|r| match r.fate.as_str() {
            "deleted_for_good" => 0,
            "moved" => 2,
            _ => 1,
        });
        rows.truncate(limit);
    }
    rows
}

#[derive(Serialize)]
struct RecycleApplyResult {
    summary: String,
    plan_id: String,
    items: Vec<FateRow>,
    moved: u64,
    moved_bytes: u64,
    deleted_for_good: u64,
    history_saved: bool,
    more: bool,
}

#[derive(Serialize)]
struct HistoryRow {
    plan_id: String,
    state: &'static str,
    at: Option<String>,
    moved: Option<u64>,
    not_moved: Option<u64>,
    moved_bytes: Option<u64>,
}

#[derive(Serialize)]
struct RecycleHistoryResult {
    summary: String,
    applies: Vec<HistoryRow>,
    applies_total: u64,
    more: bool,
}

/// An item as it is now: its exact (walked, verbatim) path, the form the shell is given, its
/// drive's root, and its identity (`scan::ident`, the window's own `before`/`after` read).
struct Look {
    exact: PathBuf,
    plain: PathBuf,
    root: PathBuf,
    now: crate::scan::Ident,
}

/// The drive root (`X:\`) of a judged path, by its text alone: only a drive letter's path has one
/// (a share, a volume GUID path or anything else has none).
fn drive_root(c: &Checked) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStrExt;
    let u: Vec<u16> = c.as_path().as_os_str().encode_wide().collect();
    let pre: Vec<u16> = r"\\?\".encode_utf16().collect();
    let rest = u.strip_prefix(pre.as_slice()).unwrap_or(&u);
    let letter = rest.first().is_some_and(|&l| l < 128 && (l as u8).is_ascii_alphabetic());
    (letter && rest.get(1) == Some(&u16::from(b':')) && rest.get(2).is_none_or(|&s| s == u16::from(b'\\'))).then(|| PathBuf::from(format!("{}:\\", char::from(rest[0] as u8).to_ascii_uppercase())))
}

/// A path judged and looked at as the window's Recycle Bin looks at an item, nothing followed. The
/// path rule first: a path the CALLER typed with the app's known servers (as `scan`), a path READ
/// FROM A PLAN with no server at all ("Scanned lately" is in a file any program
/// can write); then, by its text alone and before anything is opened, its drive must be a fixed
/// drive of this PC (`GetDriveTypeW` on its root, the drive table: a share, a mapped or other
/// network drive and a removable one are refused here); then the guard's walk (no link of any kind
/// passed, the item itself included: a link is never moved), released before anything else; then
/// its identity through the walked path; a drive behind a folder, an online-only item and a name
/// the shell cannot reach are refused. Err: the state word.
fn look(text: &Path, s: &Services, cwd: &Path, from_plan: bool) -> Result<Look, &'static str> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    let c = if from_plan { guard::check_path(text, cwd, &guard::NoPlaces) } else { guard::check_path(text, cwd, s) }.map_err(Refusal::word)?;
    let root = drive_root(&c).ok_or("no_recycle_bin")?;
    (s.fixed)(&root).map_err(|_| "no_recycle_bin")?;
    let mut w = guard::walk(&c, guard::WalkRules::default()).map_err(|r| match r {
        WalkRefusal::Missing { .. } => "not_found",
        r => r.word(),
    })?;
    w.release();
    let exact = w.as_path().to_path_buf();
    let units: Vec<u16> = exact.as_os_str().encode_wide().collect();
    let now = crate::scan::ident(&crate::scan::long(&units)).map_err(|e| if matches!(e, 2 | 3) { "not_found" } else { "unreadable" })?;
    if now.drive {
        return Err("drive");
    }
    if now.online {
        return Err("online_only");
    }
    // The shell's form: the walked path without its verbatim prefix, unit for unit (never lossy).
    let pre = |p: &str| p.encode_utf16().collect::<Vec<u16>>();
    if units.starts_with(&pre(r"\\?\UNC\")) {
        return Err("network");
    }
    let plain = if units.starts_with(&pre(r"\\?\")) { PathBuf::from(OsString::from_wide(&units[4..])) } else { exact.clone() };
    crate::host::plain_ok(&plain).map_err(|_| "odd_name")?;
    Ok(Look { exact, plain, root, now })
}

/// The Recycle Bin rule for an item of `bytes` (a file's size, a folder's `Found::in_bin`) on
/// the drive `root`: kept only while it fits the room left in that bin less a margin, counting what
/// this run already gives the same bin (`taken`); Err with the word otherwise (switched off or
/// unknown settings: `would_delete_for_good`; too big for the room: `no_room_in_bin`).
fn bin_keeps(s: &Services, root: &Path, bytes: u64, taken: &mut std::collections::HashMap<PathBuf, u64>) -> Result<(), &'static str> {
    let room = (s.bin)(root).room().ok_or("would_delete_for_good")?;
    let t = taken.entry(root.to_path_buf()).or_insert(0);
    if t.saturating_add(bytes) > room {
        return Err("no_room_in_bin");
    }
    *t += bytes;
    Ok(())
}

/// Whether `p` is in or holds one of OneDrive's folders (the window's `doomed`: deleting it here
/// deletes it from the cloud too), by text only.
fn in_cloud(p: &Path, roots: &[PathBuf]) -> bool {
    let n = crate::scan::normalize(p);
    roots.iter().any(|r| crate::relocate::within(&n, r) || crate::relocate::within(r, &n))
}

/// What `scan_folder` found in a folder.
struct Found {
    size: u64,
    alloc: u64,
    files: u64,
    folders: u64,
    online: bool,
    synced: bool,
    unread: u64,
    /// What the bin rule counts: the larger of its size and its size on disk with a hard-linked
    /// file counted for every name of it here, as each name is an item to the Recycle Bin.
    in_bin: u64,
}

/// What the window's scanner finds in a folder now, within `left`: its size, size on disk, files,
/// folders, whether it holds an online-only item or a synced one, and its unread folders. Err: the
/// word (`not_scanned` past the time, `unreadable`).
fn scan_folder(s: &Services, exact: &Path, left: Duration) -> Result<Found, &'static str> {
    if left.is_zero() {
        return Err("not_scanned");
    }
    // The walked path, verbatim, as `scan` hands the scanner a `Checked` (never the caller's text).
    let (tree, done) = (s.scan)(exact, left);
    if done.cancelled {
        return Err("not_scanned");
    }
    if done.root_error.is_some() {
        return Err("unreadable");
    }
    let t = tree.read().unwrap_or_else(|e| e.into_inner());
    let under = t.subtree(0);
    let online = under.iter().any(|&x| t.node(x).has(tree::ONLINE));
    let synced = under.iter().any(|&x| t.node(x).has(tree::CLOUD));
    let unread = under.iter().filter(|&&x| t.node(x).is_dir() && t.node(x).has(tree::NO_ACCESS | tree::UNREADABLE | tree::PENDING)).count() as u64;
    let (files, folders) = t.counts(0);
    // The scan gives the size to one name; its other names show 0.
    let (names_size, names_alloc) = under.iter().map(|&x| t.node(x)).filter(|n| !n.is_dir() && !n.has(tree::HARDLINK)).fold((0u64, 0u64), |a, n| {
        let names = u64::from(t.names_of(n.id));
        (a.0.saturating_add(n.size.saturating_mul(names)), a.1.saturating_add(n.alloc.saturating_mul(names)))
    });
    Ok(Found { size: t.node(0).size, alloc: t.node(0).alloc, files, folders, online, synced, unread, in_bin: names_size.max(names_alloc) })
}

/// The same item twice, or one inside another (the window's `tops`), by identity and by path:
/// the indexes to leave out, the inner one each time. Identities are compared only where both
/// are known: a file system without file ids gives every item 0, which says nothing of
/// sameness, so such items are the same only by path.
fn nested(items: &[PlanItem]) -> Vec<usize> {
    let key = |p: &Path| p.to_string_lossy().to_lowercase();
    let known = |x: &PlanItem| x.serial != 0 && x.serial != u64::MAX && x.id != 0 && x.id != u64::MAX;
    let mut out = Vec::new();
    for (i, it) in items.iter().enumerate() {
        let k = key(&it.path);
        let same = |o: &PlanItem| if known(o) && known(it) { o.serial == it.serial && o.id == it.id } else { key(&o.path) == k };
        let inner = items.iter().enumerate().any(|(j, o)| j != i && !out.contains(&j) && ((same(o) && j < i) || (o.dir && k.starts_with(&format!("{}\\", key(&o.path))))));
        if inner {
            out.push(i);
        }
    }
    out
}

/// `recycle plan`: each item judged (`look`, the caller's text); a folder scanned by the window's
/// scanner within what is left of `RECYCLE_SCAN` and split as the window's `doomed` splits a
/// selection; the bin rule (`bin_keeps`); an item inside another one of the plan (or the same item
/// twice) left out. Saved as `<id>.json` in the plans folder, never replacing; the id carries the
/// start of the SHA-256 of the saved bytes.
fn recycle_plan(a: &RecycleArgs, s: &Services, plans: &guard::OwnFolder) -> Outcome<Res> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let started = Instant::now();
    let roots: Vec<PathBuf> = (s.onedrive)().iter().map(|r| crate::scan::normalize(r)).collect();
    let mut items: Vec<(PlanItem, PathBuf, u64)> = Vec::new();
    let mut refused: Vec<(PathBuf, &'static str)> = Vec::new();
    for t in &a.targets {
        let given = PathBuf::from(t);
        let l = match look(&given, s, &cwd, false) {
            Ok(l) => l,
            Err(w) => {
                refused.push((given, w));
                continue;
            }
        };
        let mut it = PlanItem { path: l.exact.clone(), dir: l.now.dir, serial: l.now.serial, id: l.now.id, modified: l.now.modified, size: l.now.size, alloc: None, files: 1, folders: 0, synced: in_cloud(&l.plain, &roots), unread_folders: 0 };
        let mut in_bin = it.size;
        if l.now.dir {
            match scan_folder(s, &l.exact, RECYCLE_SCAN.saturating_sub(started.elapsed())) {
                Err(w) => {
                    refused.push((l.exact, w));
                    continue;
                }
                Ok(f) if f.online => {
                    refused.push((l.exact, "online_only"));
                    continue;
                }
                Ok(f) => {
                    (it.size, it.alloc, it.files, it.folders, it.unread_folders) = (f.size, Some(f.alloc), f.files, f.folders, f.unread);
                    it.synced |= f.synced;
                    in_bin = f.in_bin;
                }
            }
        }
        items.push((it, l.root, in_bin));
    }
    let leave = nested(&items.iter().map(|x| x.0.clone()).collect::<Vec<_>>());
    let mut kept: Vec<PlanItem> = Vec::new();
    let mut taken = std::collections::HashMap::new();
    for (i, (it, root, in_bin)) in items.into_iter().enumerate() {
        if leave.contains(&i) {
            refused.push((it.path, "inside_another"));
        } else if let Err(w) = bin_keeps(s, &root, in_bin, &mut taken) {
            refused.push((it.path, w));
        } else {
            kept.push(it);
        }
    }
    let base = format!("{:015}-{:05}", now_ms().min(999_999_999_999_999), std::process::id() % 100_000);
    let file = PlanFile { format: 2, base: base.clone(), items: kept.clone() };
    let body = serde_json::to_vec_pretty(&file).unwrap_or_default();
    let Some(id) = plan_id_for(&base, &body) else {
        return Outcome::fail(Failure::refused("The plan could not be sealed (no SHA-256 from Windows), so there is nothing to apply.", "unreadable"));
    };
    if let Err(e) = plans.write(&format!("{id}.json"), &body, false) {
        return Outcome::fail(Failure::refused("The plan could not be saved in VibeSpace's own folder, so there is nothing to apply.", e.word()));
    }
    let totals = RecycleTotals {
        items: kept.len() as u64,
        bytes: kept.iter().map(|i| i.size).sum(),
        on_disk_bytes: kept.iter().filter_map(|i| i.alloc).sum(),
        files: kept.iter().map(|i| i.files).sum(),
        folders: kept.iter().map(|i| i.folders + u64::from(i.dir)).sum(),
    };
    let synced = kept.iter().filter(|i| i.synced).count() as u64;
    let unread: u64 = kept.iter().map(|i| i.unread_folders).sum();
    let limit = a.limit;
    let more = kept.len() > limit || refused.len() > limit;
    let rows = kept
        .iter()
        .take(limit)
        .map(|i| {
            let (path, lossy) = shown(&shown_path(&i.path));
            PlannedRow { path, lossy, kind: if i.dir { "folder" } else { "file" }, bytes: i.size, on_disk_bytes: i.alloc, files: i.files, folders: i.folders, synced: i.synced, unread_folders: i.unread_folders }
        })
        .collect();
    let refused_rows = refused
        .iter()
        .take(limit)
        .map(|(p, w)| {
            let (path, lossy) = shown(&shown_path(p));
            RefusedRow { path, lossy, state: w }
        })
        .collect();
    use crate::format::{bytes, plural};
    let mut said = vec![if kept.is_empty() {
        "Nothing can go to the Recycle Bin: no item is in the plan.".to_string()
    } else {
        format!("{} can go to the Recycle Bin: {} ({} files, {} folders).", plural(totals.items, "item", "items"), bytes(totals.bytes), totals.files, totals.folders)
    }];
    if !refused.is_empty() {
        said.push(format!("{} left out (see refused).", plural(refused.len() as u64, "item", "items")));
    }
    if synced > 0 {
        said.push(format!("{} kept in step with the cloud (OneDrive): deleting here deletes there too.", plural(synced, "item is", "items are")));
    }
    if unread > 0 {
        said.push(format!("{} inside could not be read, so the totals may be low.", plural(unread, "folder", "folders")));
    }
    let expires = plan_time(&id).map(|ms| (ms / 1000 + PLAN_HOURS * 3600) as u32).and_then(rfc3339);
    Outcome::ok(Res::RecyclePlan(Box::new(RecyclePlanResult {
        summary: said.join(" "),
        plan_id: id,
        expires,
        ready: !kept.is_empty(),
        items: rows,
        items_total: kept.len() as u64,
        refused: refused_rows,
        refused_total: refused.len() as u64,
        totals,
        synced,
        unread_folders: unread,
        more,
    })))
}

/// A verbatim path as a person writes it (for documents only).
fn shown_path(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match s.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => p.to_path_buf(),
    }
}

fn units_of_path(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().collect()
}

/// `recycle apply <id>`. The plan is read ONCE (capped) and its bytes hashed: the id's hash part
/// must be the start of their SHA-256 (a rewritten file no longer matches the id
/// the caller holds), and that same buffer is parsed (its format, its base the id's, its age).
/// Marked applied BEFORE anything is moved (a second apply is refused). The same item twice or one
/// inside another is left out as in plan. Each item is judged again with no server known and its
/// drive fixed by text (`look`) and compared with what the plan saw (the
/// window's `as_seen`); a folder is scanned again and must have the size and counts the plan saw
/// (else `changed`), and the bin rule is applied to the item's size NOW. Then
/// the shell with the guard (`shell::recycle_guarded`: each item checked by its file id right
/// before the shell acts, anything not sent refused) and each item's fate from what the shell
/// reported for it (`PostDeleteItem`): moved only with its copy made in the bin; removed without
/// one is `deleted_for_good`, said first and `ok` false. The outcome is kept as `<id>.done`.
fn recycle_apply(a: &RecycleArgs, s: &Services, plans: &guard::OwnFolder) -> Outcome<Res> {
    let id = a.targets.first().and_then(|t| t.to_str()).unwrap_or_default().to_string();
    let gone = || Outcome::fail(Failure::new("not_found", "There is no plan with that id: it was never made, or it is more than 30 days old.").with_value(std::ffi::OsStr::new(&id)));
    let body = match plans.read_capped(&format!("{id}.json"), PLAN_CAP) {
        Ok(b) => b,
        Err(ReadRefusal::Missing) => return gone(),
        Err(r) => return Outcome::fail(Failure::refused("The plan could not be read from VibeSpace's own folder, so nothing was moved.", r.word())),
    };
    if plan_id_for(&id[..21], &body).as_deref() != Some(id.as_str()) {
        return Outcome::fail(Failure::refused("That plan file is not the one this id names (it was changed after it was made), so nothing was moved.", "not_a_plan"));
    }
    let plan: PlanFile = match serde_json::from_slice::<PlanFile>(&body) {
        Ok(p) if p.format == 2 && p.base == id[..21] && p.items.len() <= RECYCLE_MAX => p,
        _ => return Outcome::fail(Failure::refused("That plan file is not one VibeSpace wrote, so nothing was moved.", "not_a_plan")),
    };
    if plan_time(&id).is_none_or(|ms| now_ms().saturating_sub(ms) > PLAN_HOURS * 3_600_000) {
        return Outcome::fail(Failure::refused("That plan is more than 24 hours old: make a new one, so nothing was moved.", "expired"));
    }
    match plans.write(&format!("{id}.applied"), format!("{{\"at\": {}}}", now_ms()).as_bytes(), false) {
        Ok(()) => {}
        Err(guard::AtError::Exists) => return Outcome::fail(Failure::refused("That plan was applied already; a plan is applied once.", "applied")),
        Err(e) => return Outcome::fail(Failure::refused("The plan could not be marked applied in VibeSpace's own folder, so nothing was moved.", e.word())),
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    let started = Instant::now();
    let mut fates: Vec<(&'static str, Option<&'static str>)> = vec![("not_checked", None); plan.items.len()];
    for i in nested(&plan.items) {
        fates[i] = ("not_checked", Some("inside_another"));
    }
    let mut taken = std::collections::HashMap::new();
    let mut go: Vec<(usize, Look, u64)> = Vec::new();
    for (i, it) in plan.items.iter().enumerate() {
        if fates[i].1.is_some() {
            continue;
        }
        let l = match look(&it.path, s, &cwd, true) {
            // Not found with its folder answering: deleted since the plan (the window's `before`).
            // The path passed the path rule and the fixed-drive test in `look` before this.
            Err("not_found") => {
                let u = crate::scan::long(&units_of_path(&it.path));
                fates[i] = if crate::scan::folder_answers(crate::scan::parent_of(&u)) { ("already_gone", None) } else { ("not_checked", Some("not_found")) };
                continue;
            }
            Err(w) => {
                fates[i] = ("not_checked", Some(w));
                continue;
            }
            Ok(l) => l,
        };
        let n = &l.now;
        let known = |x: u64| x != 0 && x != u64::MAX;
        if !(known(it.serial) && known(n.serial) && known(it.id) && known(n.id)) {
            fates[i] = ("unknown", None);
            continue;
        }
        if it.serial != n.serial || it.dir != n.dir || it.id != n.id || (!it.dir && (it.modified != n.modified || it.size != n.size)) {
            fates[i] = ("changed", None);
            continue;
        }
        // A folder as it is now: scanned again; grown, shrunk or holding an online-only item since
        // the plan is changed, never sent.
        let (bytes, in_bin) = if it.dir {
            match scan_folder(s, &l.exact, RECYCLE_SCAN.saturating_sub(started.elapsed())) {
                Err(w) => {
                    fates[i] = ("not_checked", Some(w));
                    continue;
                }
                Ok(f) => {
                    if f.online || f.size != it.size || Some(f.alloc) != it.alloc || f.files != it.files || f.folders != it.folders {
                        fates[i] = ("changed", None);
                        continue;
                    }
                    (f.size.max(f.alloc), f.in_bin)
                }
            }
        } else {
            (n.size, n.size)
        };
        if let Err(w) = bin_keeps(s, &l.root, in_bin, &mut taken) {
            fates[i] = (w, None);
            continue;
        }
        go.push((i, l, bytes));
    }
    let sent: Vec<crate::shell::Sent> = go.iter().map(|(i, l, _)| crate::shell::Sent { plain: l.plain.clone(), serial: plan.items[*i].serial, id: plan.items[*i].id }).collect();
    let seen = if sent.is_empty() { Vec::new() } else { (s.recycle)(&sent).map(|(seen, _)| seen).unwrap_or_default() };
    let mut moved_bytes = 0u64;
    for (i, l, bytes) in &go {
        let mine = seen.iter().rev().find(|x| x.path.as_deref().is_some_and(|q| q.as_os_str().eq_ignore_ascii_case(l.plain.as_os_str())));
        fates[*i] = match mine {
            Some(x) if x.refused == Some("changed") => ("changed", None),
            Some(x) if x.refused.is_some() => ("not_checked", x.refused),
            Some(crate::shell::Seen { post: Some((hr, true, _)), .. }) if *hr >= 0 => {
                moved_bytes += bytes;
                ("moved", None)
            }
            Some(crate::shell::Seen { post: Some((hr, false, _)), .. }) if *hr >= 0 => ("deleted_for_good", None),
            Some(crate::shell::Seen { post: Some(_), .. }) => ("stayed", None),
            // Not reported: the operation stopped before it (or the shell said nothing of it). The
            // item is looked at: still there is stayed; anything else unknown.
            _ => match crate::scan::ident(&crate::scan::long(&units_of_path(&l.exact))) {
                Ok(_) => ("stayed", None),
                Err(_) => ("unknown", None),
            },
        };
    }
    let moved = fates.iter().filter(|f| f.0 == "moved").count() as u64;
    let nuked = fates.iter().filter(|f| f.0 == "deleted_for_good").count() as u64;
    let not_moved = plan.items.len() as u64 - moved;
    let limit = a.limit;
    let items = plan
        .items
        .iter()
        .zip(&fates)
        .map(|(it, f)| {
            let (path, lossy) = shown(&shown_path(&it.path));
            FateRow { path, lossy, fate: f.0.to_string(), state: f.1.map(str::to_string) }
        })
        .collect();
    let done = DoneFile { id: id.clone(), at: (now_ms() / 1000) as u64, moved, not_moved, moved_bytes, items: Some(items) };
    let history_saved = serde_json::to_vec(&done).is_ok_and(|b| plans.write(&format!("{id}.done"), &b, false).is_ok());
    let rows = limited_fates(done.items.unwrap_or_default(), limit);
    use crate::format::{bytes, plural};
    let mut said = Vec::new();
    if nuked > 0 {
        said.push(format!("{} deleted for good by Windows, not moved to the Recycle Bin.", plural(nuked, "item was", "items were")));
    }
    // moved_bytes is what the bin rule counted (for a folder the larger of its size and its size
    // on disk), not what the disk gets back, so it is never called "on disk".
    said.push(format!("Moved {} to the Recycle Bin ({}).", plural(moved, "item", "items"), bytes(moved_bytes)));
    if not_moved > nuked {
        said.push(format!("{} not moved (see items).", plural(not_moved - nuked, "item", "items")));
    }
    if !history_saved {
        said.push("This outcome could not be kept for recycle history.".into());
    } else if plan.items.len() > limit {
        said.push(format!("For every item, run recycle history {id} --limit 1000."));
    }
    let res = Res::RecycleApply(RecycleApplyResult { summary: said.join(" "), plan_id: id, items: rows, moved, moved_bytes, deleted_for_good: nuked, history_saved, more: plan.items.len() > limit });
    if nuked > 0 {
        let f = Failure::new("partial", "Windows deleted at least one item for good instead of moving it to the Recycle Bin. Permanent deletions come first in a shortened list.");
        return Outcome { result: Some(res), error: Some(f) };
    }
    if not_moved > 0 {
        let f = Failure::new("partial", "Some items of the plan were not moved to the Recycle Bin. See the item results for details.");
        return Outcome { result: Some(res), error: Some(f) };
    }
    Outcome::ok(res)
}

/// `recycle history`: the outcomes kept in the plans folder (`<id>.done`, each read capped and
/// parsed; one that is not VibeSpace's is skipped), and every plan marked applied that has none
/// (`interrupted`: the apply did not get to keep its outcome), newest first.
fn recycle_history(a: &RecycleArgs, plans: &guard::OwnFolder) -> Outcome<Res> {
    let read = |id: &str| plans.read_capped(&format!("{id}.done"), PLAN_CAP).ok().and_then(|b| serde_json::from_slice::<DoneFile>(&b).ok()).filter(|d| d.id == id && d.items.as_ref().is_none_or(|rows| rows.len() <= RECYCLE_MAX));
    if let Some(id) = a.targets.first().and_then(|t| t.to_str()) {
        let Some(DoneFile { id, items: Some(items), moved, moved_bytes, .. }) = read(id) else {
            return Outcome::fail(Failure::new("not_found", "No item results are available for that plan. Older versions kept only the counts."));
        };
        let deleted_for_good = items.iter().filter(|r| r.fate == "deleted_for_good").count() as u64;
        let more = items.len() > a.limit;
        let summary = format!("{} deleted for good. {} moved to the Recycle Bin.", deleted_for_good, moved);
        return Outcome::ok(Res::RecycleApply(RecycleApplyResult { summary, plan_id: id, items: limited_fates(items, a.limit), moved, moved_bytes, deleted_for_good, history_saved: true, more }));
    }
    let listing = match plans.list(100_000) {
        Ok(l) => l,
        Err(e) => return Outcome::fail(Failure::refused("VibeSpace's plans folder could not be listed.", e.word())),
    };
    let ids_with = |suffix: &str| -> Vec<String> { listing.entries.iter().filter(|e| e.is_plain_file()).filter_map(|e| e.name.to_str().and_then(|n| n.strip_suffix(suffix)).filter(|id| is_plan_id(id)).map(str::to_string)).collect() };
    let mut rows: Vec<HistoryRow> = ids_with(".done")
        .iter()
        .filter_map(|id| read(id))
        .map(|d| HistoryRow { plan_id: d.id, state: "done", at: u32::try_from(d.at).ok().and_then(rfc3339), moved: Some(d.moved), not_moved: Some(d.not_moved), moved_bytes: Some(d.moved_bytes) })
        .collect();
    // A torn or unreadable outcome must not hide the marker that the apply began.
    let done_ids: std::collections::HashSet<_> = rows.iter().map(|r| r.plan_id.clone()).collect();
    for id in ids_with(".applied").into_iter().filter(|id| !done_ids.contains(id)) {
        let at = plan_time(&id).map(|ms| (ms / 1000) as u32).and_then(rfc3339);
        rows.push(HistoryRow { plan_id: id, state: "interrupted", at, moved: None, not_moved: None, moved_bytes: None });
    }
    rows.sort_by(|x, y| y.plan_id.cmp(&x.plan_id));
    let total = rows.len() as u64;
    let more = rows.len() > a.limit;
    rows.truncate(a.limit);
    let interrupted = rows.iter().filter(|r| r.state == "interrupted").count() as u64;
    let mut summary = if total == 0 { "Nothing has been moved to the Recycle Bin with VibeSpace's command line.".to_string() } else { format!("{} kept.", crate::format::plural(total, "apply", "applies")) };
    if interrupted > 0 {
        summary.push_str(&format!(" {} did not keep its outcome.", crate::format::plural(interrupted, "apply", "applies")));
    }
    Outcome::ok(Res::RecycleHistory(RecycleHistoryResult { summary, applies: rows, applies_total: total, more }))
}

/// `recycle`: refused from an elevated shell (a plan file in VibeSpace's own folder can be written
/// by any program of the account; the window acts with the person's own rights) and with
/// VibeSpace's own folder off this PC; the plans folder held as VibeSpace's own (made by `plan`
/// only), old plans pruned; then the step.
fn recycle(a: &RecycleArgs, s: &Services, journal_off_pc: bool) -> Outcome<Res> {
    if s.elevated != Some(false) {
        return Outcome::fail(Failure::refused("recycle runs from an ordinary shell only: the window moves things to the Recycle Bin with the person's own rights, and this shell is elevated (or its rights cannot be read).", "elevated"));
    }
    if journal_off_pc {
        return Outcome::fail(own_off_pc(s, "no plan can be kept there"));
    }
    if a.step == Step::Plan
        && let Err(f) = make_data_root(s)
    {
        return Outcome::fail(f);
    }
    let plans = match guard::own_folder(&s.local_data, &["plans"], a.step == Step::Plan) {
        Ok(p) => p,
        Err(WalkRefusal::Missing { .. }) if a.step == Step::History && a.targets.is_empty() => return Outcome::ok(Res::RecycleHistory(RecycleHistoryResult { summary: "Nothing has been moved to the Recycle Bin with VibeSpace's command line.".into(), applies: Vec::new(), applies_total: 0, more: false })),
        Err(WalkRefusal::Missing { .. }) => {
            let id = a.targets.first().map(|t| t.to_string_lossy().into_owned()).unwrap_or_default();
            return Outcome::fail(Failure::new("not_found", "There is no plan with that id: it was never made, or it is more than 30 days old.").with_value(std::ffi::OsStr::new(&id)));
        }
        Err(r) => return Outcome::fail(Failure::refused("VibeSpace's plans folder is not a plain folder of its own on this PC, so nothing was read or written there.", r.word())),
    };
    let cutoff = now_ms().saturating_sub(PLAN_KEEP_DAYS * 86_400_000);
    let old = |n: &std::ffi::OsStr| n.to_str().and_then(plan_file_id).is_some_and(|id| is_plan_id(id) && plan_time(id).is_some_and(|ms| ms < cutoff));
    let _ = plans.prune(&old, Duration::ZERO);
    match a.step {
        Step::Plan => recycle_plan(a, s, &plans),
        Step::Apply => recycle_apply(a, s, &plans),
        Step::History => recycle_history(a, &plans),
    }
}

// ---------- Move to another drive, Move back, Finish, Forget (2026-11-30) ----------
//
// The window's own engine does every step (`relocate::plan`, `plan_back`, `run::move_planned`,
// `run::move_back_bound`, `run::recover_with`, `run::forget`), through the window's own journal and
// its per-move lock, so the window and the command line finish, put back and move back each other's
// moves. The engine works by path. Around it the command line holds, for the whole command, the
// folder the moved folder sits in and the folder its copy goes into (each opened as itself, by
// handle from its walked parent, shared for reading and writing but never deleting: neither they
// nor any folder above them can be renamed, removed or swapped while it works), lets the engine
// change nothing outside those two folders (`Confined`), proves at each step that each held folder
// is still at its place, and makes the one link a move leaves itself, by handle inside the held
// folder, new (never an existing name), leading where the plan said.

/// The run module's word for VibeSpace's background copy.
pub const CHILD: &str = "_detached";
/// A move plan can be applied this long after it was made; plans and marks are kept 30 days.
pub const MOVE_PLAN_HOURS: u128 = 24;
/// The most of a move plan file read (two paths, identities and numbers: a few KB).
const MOVE_PLAN_CAP: u64 = 64 * 1024;
/// A plan, apply or finish in the foreground runs at most this long; under start up to a day.
pub const MOVE_FOREGROUND_MAX: Duration = Duration::from_secs(600);
pub const MOVE_BACKGROUND_MAX: Duration = Duration::from_secs(24 * 3600);
/// A run file's read cap (the envelope, numbers and one file name: far below), how often a running
/// move rewrites it, and how often it looks for a stop request.
const RUN_FILE_CAP: u64 = 1 << 20;
const RUN_SAVE_MS: u64 = 1000;
const STOP_LOOK_MS: u64 = 100;

/// Why a move could not be planned or carried out, as words (the engine's sentences go beside, in
/// `detail`). The first match of each sentence's text, lower-cased, in this order, decides.
const REFUSAL_WORDS: &[(&str, &str)] = &[
    ("character windows allows but text cannot", "odd_name"),
    ("is a file, not a folder", "not_a_folder"),
    ("already a link to somewhere else", "link"),
    ("special folder windows treats on its own", "special_folder"),
    ("is an online-only (cloud) folder", "online_only"),
    ("a drive's root", "drive"),
    ("its journal names", "journal_place"),
    ("a folder windows keeps for itself", "system_folder"),
    ("vibespace itself or its own data", "own_folder"),
    ("a onedrive folder", "onedrive"),
    ("a system folder", "system_folder"),
    ("account's profile", "system_folder"),
    ("not on a fixed local drive", "not_fixed"),
    ("cannot hold a link", "no_links_on_drive"),
    ("needs administrator rights", "needs_admin"),
    ("a program is working inside this folder", "in_use"),
    ("cannot be renamed now", "in_use"),
    ("may not leave a link in", "may_not_link"),
    ("may not make a folder in", "may_not_link"),
    ("inside the folder itself", "inside_itself"),
    ("on the same drive", "same_drive"),
    ("cannot tell whether the destination is another drive", "unknown_drive"),
    ("is a network drive", "network"),
    ("is a removable drive", "removable"),
    ("not a drive a link should lead to", "not_fixed"),
    ("the destination is not a folder", "not_a_folder"),
    ("is already in", "exists"),
    ("holds links (junctions or symbolic links)", "links_inside"),
    ("holds special files", "special_inside"),
    ("online-only (cloud) files", "online_inside"),
    ("no file of 4 gb or more", "too_big_for_fat"),
    ("not enough room on", "no_room"),
    ("another move of this folder", "another_move"),
    ("a folder another move made", "another_move"),
    ("are in use by", "in_use"),
    ("could not ask which programs", "in_use_unknown"),
    ("no longer leads to", "link_changed"),
    ("is not the copy vibespace made", "copy_changed"),
    ("is in the way", "in_the_way"),
    ("cancelled", "time_limit"),
    ("could not be read", "unreadable"),
    ("could not be asked", "unreadable"),
    ("cannot tell whether", "unreadable"),
];
/// Every word `refusal_word` gives (help's `state_values` of plan).
pub const MOVE_REFUSALS: &[&str] = &[
    "odd_name",
    "not_a_folder",
    "link",
    "special_folder",
    "online_only",
    "drive",
    "journal_place",
    "system_folder",
    "own_folder",
    "onedrive",
    "not_fixed",
    "no_links_on_drive",
    "needs_admin",
    "in_use",
    "may_not_link",
    "inside_itself",
    "same_drive",
    "unknown_drive",
    "network",
    "removable",
    "exists",
    "links_inside",
    "special_inside",
    "online_inside",
    "too_big_for_fat",
    "no_room",
    "another_move",
    "in_use_unknown",
    "link_changed",
    "copy_changed",
    "in_the_way",
    "time_limit",
    "unreadable",
    "not_movable",
];
/// What a plan warns of, as words (the engine's sentence beside).
const WARNING_WORDS: &[(&str, &str)] = &[("by its letter", "letter_link"), ("sparse", "sparse"), ("cannot keep them encrypted", "encrypted_not_kept"), ("encrypted", "encrypted"), ("keeps no permissions", "no_permissions"), ("is a usb disk", "usb_disk")];
pub const MOVE_WARNINGS: &[&str] = &["letter_link", "sparse", "encrypted_not_kept", "encrypted", "no_permissions", "usb_disk", "other"];
/// Why a move or a move back that began did not happen, as words.
const FAILED_WORDS: &[(&str, &str)] = &[
    ("being handled in another vibespace window", "busy"),
    ("stopped while", "stopped"),
    ("cancelled", "stopped"),
    ("is no longer the folder that was planned", "changed"),
    ("is no longer the copy vibespace made", "changed"),
    ("journal changed since it was planned", "changed"),
    ("while it was copied", "changed_while_moving"),
    ("taken aside", "in_use"),
    ("in use by", "in_use"),
    ("does not read back the same", "verify_failed"),
    ("could not be read back", "verify_failed"),
    ("could not be copied", "copy_failed"),
    ("the link could not be made", "link_failed"),
    ("through the link", "link_failed"),
    ("does not lead to the copy", "link_failed"),
    ("journal could not be written", "journal"),
    ("has not finished: it is offered", "unfinished"),
];
/// Every word an apply or finish that did not happen can give (beside `MOVE_REFUSALS`).
pub const MOVE_FAILED: &[&str] = &["busy", "stopped", "changed", "changed_while_moving", "in_use", "verify_failed", "copy_failed", "link_failed", "journal", "unfinished", "not_done", "stuck", "moved", "dev_home"];
/// What an apply, finish or forget came to.
pub const MOVE_OUTCOMES: &[&str] = &["moved", "moved_back", "not_moved", "not_moved_back", "unfinished", "finished", "put_back", "nothing_to_do", "stuck", "forgotten"];
/// The places a move that cannot go on left something (`run::sides`), and what is found there.
pub const SIDE_PLACES: &[&str] = &["folder", "original", "copy", "copied_back", "copy_aside"];
const SIDE_WORDS: &[(&str, &str)] = &[
    ("the link to the copy", "link_to_copy"),
    ("a link vibespace did not make", "other_link"),
    ("a file, not the folder", "file"),
    ("another folder, not the one", "other_folder"),
    ("not the folder vibespace copied back", "not_copied_back"),
    ("the folder vibespace copied back", "copied_back"),
    ("the folder that was being moved", "original"),
    ("not the copy vibespace made", "not_copy"),
    ("the copy vibespace made", "copy"),
    ("not the original", "not_original"),
    ("what is left of the original", "part_of_original"),
    ("the original, taken aside", "original_aside"),
    ("nothing there", "nothing"),
    ("could not be read", "unreadable"),
];
pub const SIDE_STATES: &[&str] = &["link_to_copy", "other_link", "file", "other_folder", "not_copied_back", "copied_back", "original", "not_copy", "copy", "not_original", "part_of_original", "original_aside", "nothing", "unreadable", "other"];

fn word_of(table: &[(&str, &'static str)], text: &str, otherwise: &'static str) -> &'static str {
    let l = text.to_lowercase();
    table.iter().find(|(needle, _)| l.contains(needle)).map_or(otherwise, |(_, w)| w)
}

/// An engine refusal (`Plan::refusals`) as its word.
pub fn refusal_word(why: &str) -> &'static str {
    word_of(REFUSAL_WORDS, why, "not_movable")
}

/// A plan warning as its word.
pub fn warning_word(why: &str) -> &'static str {
    word_of(WARNING_WORDS, why, "other")
}

/// A move or move back that began and did not happen (`run::Failed::why`) as its word: "Nothing was
/// moved: <the plan's refusal>" by that refusal, anything else by `FAILED_WORDS`.
pub fn failed_word(why: &str) -> &'static str {
    let l = why.to_lowercase();
    if let Some(rest) = l.strip_prefix("nothing was moved: ").or_else(|| l.strip_prefix("nothing was moved back: ")) {
        let w = word_of(FAILED_WORDS, rest, "");
        if !w.is_empty() {
            return w;
        }
        return refusal_word(rest);
    }
    word_of(FAILED_WORDS, why, "not_done")
}

const MOVE_ID: Arg = Arg { name: "move id", ty: Type::Text("move id"), required: true, many: false, meaning: "The move's id, as moves lists it (6 hex digits)." };

const PLAN: Cmd = Cmd {
    name: "plan",
    purpose: "Plan the window's Move to another drive (plan move <folder> --to <folder>) or Move back (plan move-back <move id>): what goes where, its size, the room left after it, the link that is left, and what is in the way, as the window's plan dialog shows it. It changes nothing but its plan file; apply carries the plan out.",
    args: &[
        Arg { name: "what", ty: Type::Words(&["move", "move-back"]), required: true, many: false, meaning: "move: move a folder to another drive and leave a link at its old path. move-back: move a moved folder back to its old path (its link goes)." },
        Arg { name: "target", ty: Type::Text("folder or move id"), required: true, many: false, meaning: "move: the folder to move, exactly as named. move-back: the move's id, as moves lists it (6 hex digits)." },
    ],
    options: &[
        Opt::value("--to", Type::Path, Def::None, "move: the folder on the other drive the folder goes INTO, under its own name (what the window's folder picker asks for). Not for move-back."),
        Opt::value("--max", Type::Duration { min_ms: 1000, max_ms: 600_000 }, Def::Text("110s"), "How long the look may take (every file's size is read and Windows is asked which programs have files open): past it nothing is planned (time_limit)."),
    ],
    examples: &["plan move D:\\Games\\Steam --to E:\\", "plan move \"D:\\My Videos\\Raw\" --to E:\\Moved", "plan move-back 3fa2c1"],
    result: "summary (sizes and counts in plain words, never a name), plan_id (null when nothing can be moved: no plan is saved then; it carries a check of the saved plan: apply refuses a plan file that is not byte for byte the one it names), expires (local time with its offset), ready, kind (move or move_back), move_id (move_back: the move's id), folder (move: the folder that moves, as its drive stores the name; move_back: its old path, now the link), into (move: the folder it goes into), to (where the data goes), link { at, leads_to, kind } (the link a move leaves: kind junction, at the old path, leading to the copy; null for a move back), files, folders, bytes, on_disk_bytes (what the drive it leaves gains), needs_bytes (what it takes where it goes, in whole clusters), free_bytes (free there now), free_after_bytes (free there after it; negative: it does not fit), from_drive, to_drive, to_file_system, warnings [ { warning, detail } ] (warning_values), refusals [ { state, detail } ] (why it cannot be moved: state_values; detail is the window's own sentence), other_move (the id of an unfinished move that is in the way: finish or forget it first). Each detail is the engine's sentence: names in it are data.",
    notes: &[
        "What the window's plan refuses, plan refuses (the same engine): Windows' and other accounts' folders, Program Files, VibeSpace's own, OneDrive's (as the folder and as the destination), a drive's root, a folder that is a link or holds links, special files or online-only files, a destination on the same drive, a network or removable drive, a FAT drive and a file of 4 GB or more, too little room (64 MB are kept free beyond the copy), a name already taken at the destination, a folder an unfinished move holds, and files in use. To learn which programs have files open, VibeSpace asks Windows' Restart Manager, as the window does: it reads the list of programs and never closes or restarts any; while it asks, Windows keeps a short-lived session entry under HKCU\\Software\\Microsoft\\RestartManager, which a command killed at that moment can leave behind (harmless: nothing reads it).",
        "The folder moved must be on a fixed drive of this PC and the destination on another fixed drive (a USB disk counts and is warned of: unplugged, programs find nothing at the old path). Both are judged by the path rule, then walked from the drive down (a junction on the way onto a local folder is followed to where it leads: the plan names that real place; a symbolic link, a share or an online-only folder on the way is refused), then held for the whole command. A move-back's places come from the move's journal and are walked with no server known; a journal whose folders are reached through a junction is refused (link): the window can move those back.",
    ],
    values: &[("state", MOVE_REFUSALS), ("warning", MOVE_WARNINGS)],
    ..Cmd::EMPTY
};

const APPLY: Cmd = Cmd {
    name: "apply",
    purpose: "Carry out a move plan, once, as the window's Move (or Move back) button does: everything is looked at again and must be what the plan saw, then every file is copied, read back and checked, and only then is the original replaced by the link (a move back: the link by the folder) and removed. A big move runs for a long time: start apply runs it in the background.",
    args: &[Arg { name: "plan id", ty: Type::Text("plan id"), required: true, many: false, meaning: "The id plan printed. Plans are read from VibeSpace's own folder only, while they are at most 24 hours old." }],
    options: &[Opt::value(
        "--max",
        Type::Duration { min_ms: 1000, max_ms: 86_400_000 },
        Def::Text("110s"),
        "While files are still being copied, the move is cancelled at this time and nothing changes (time_limit), as the window's Cancel; while the copy is being checked against the original, that check is stopped, as the window's Stop. Past those the move cannot be stopped and finishes. At most 10m in the foreground, 24h under start.",
    )],
    examples: &["apply 001764000000000-01234-0123456789abcdef01234567", "apply 001764000000000-01234-0123456789abcdef01234567 --max 5m"],
    result: "summary, plan_id, kind (move or move_back), move_id (the move's id in the journal: for moves, finish and plan move-back; null when no journal was made), outcome (outcome_values: moved, moved_back, not_moved, not_moved_back, or unfinished: it began and did not finish, its journal keeps it), folder, to, files, bytes, notes [ text ] (what the window says beside it: things left over or not carried; data). error when it was not done: refused (the plan's words in state, as plan gives them; applied, expired, not_a_plan), changed (the folder, the destination or the move's journal is not what the plan saw: nothing was done), stopped (time_limit or stopped: nothing was moved; a check that was stopped keeps both, see finish), busy (the window or another command works on that move), partial with state unfinished (finish <move id> or the window's Finish completes it), or with another word from state_values; detail holds the engine's own words.",
    notes: &[
        "A plan is applied once (marked before anything changes). The window's engine does every step, with the window's journal and per-move lock, so a move made here can be finished, put back or moved back in the window and the other way round: the journal is on disk before each step that changes something, every file is read back and hashed before the original goes, the link is made and proven before the original is removed, and a failure puts everything back. What a stop or a kill leaves is what the window's own interrupted-move handling expects: finish (or the window's Finish) completes it; moves lists it.",
        "While apply runs, the folder the moved folder sits in and the folder its copy goes into (and every folder above each) cannot be renamed, moved or removed: the command holds them open, so none can be swapped for another place under it; folders inside them work as usual. The engine is let change nothing outside those two folders, each held folder is proved at its place at every step, and the link it leaves is made by the command itself inside the held folder, as a new entry (never over anything there), leading to the copy the plan names. The moved folder itself is held the same way while its files are copied (it cannot be renamed or swapped for a link then), and is proved again on the handle that renames it aside. Every removal (the original once the copy holds it, an unfinished copy, a link) goes by handle, folder by folder: each entry opened as itself through its held folder and proved the one listed, a link deleted as the link, never followed; an entry whose name ends in a dot or a space is removed by path, as the window does. Inside the moved folder the copy and the checks read by path, as the window does: a folder inside swapped for a link while files are copied is read through (its files land in the copy) and is then found by the compare before the original goes, which puts everything back; the original is removed only after every file of it is read and found in the copy. VibeSpace runs only with this account's own rights, never from an elevated shell.",
    ],
    values: &[("outcome", MOVE_OUTCOMES), ("state", MOVE_FAILED)],
    startable: true,
    ends: true,
    default_notes: &[("--max", "110s; under start: 24h")],
    ..Cmd::EMPTY
};

const FINISH: Cmd = Cmd {
    name: "finish",
    purpose: "Complete a move or move back that did not finish (a kill, a power cut, a stop), with the one safe action the window offers for it: Finish (the copy was made and checked: the link is made again if it is missing, the copy is checked to hold the original, and only then is the original removed; a move back's last steps are done again) or Put it back (the original goes back in its place and the unfinished copy goes; a move back stays moved). moves lists the moves that did not finish.",
    args: &[MOVE_ID],
    options: &[Opt::value(
        "--max",
        Type::Duration { min_ms: 1000, max_ms: 86_400_000 },
        Def::Text("110s"),
        "The reading before anything is removed (Finish: the copy against what is left of the original; Put it back: the copy against the original, every file and stream) is stopped at this time, as the window's Stop: nothing is removed, both are kept, and so is the journal (stopped); finish carries on later. At most 10m in the foreground, 24h under start.",
    )],
    examples: &["finish 3fa2c1", "finish 3fa2c1 --max 5m"],
    result: "summary, move_id, action (finish or put_back: what the journal's step calls for, as the window's button), outcome (finished, put_back, nothing_to_do, or stuck), folder, to, sides [ { place, path, state } ] (when it could not go on: where each side is now, looked at; place_values, state_values), notes [ text ]. error when it was not done: refused stuck (detail says why in the engine's words; forget drops the record, as the window's Forget this record), refused journal_place (the journal names a place VibeSpace never moves: nothing done), stopped (both kept, the journal too), busy (the window or another command works on that move), refused moved (that move finished: nothing to do).",
    notes: &[
        "finish acts on the journal as it is on disk when it starts, under the move's lock, and looks at everything it will touch before it touches anything, as the window's Finish and Put it back do. It holds the folders the original and the copy are in, as apply does, and removes by handle as apply does.",
        "What finish trusts of a journal (a file any program of this account could write): only what it can check. The places it names must not be folders VibeSpace never moves; the original and the copy must have the identities it records; Put it back removes the copy only when no folder of it carries a named stream (VibeSpace never copies a folder's streams) and every file of it, and every named stream of each, is a copy of its namesake in the original cut short at most (equal; shorter and reading the same as its start; or of its length, reading the same up to a point and zeros from there to its end, the shape a copy cut inside a file leaves), so removing it loses no byte, and only while it is still the folder of the identity the journal records, judged on the handle that removes it. A copy that reads otherwise is kept with the journal and the answer is stuck, with where each side is (the original is in its place: if nothing in the copy is needed, remove the copy and finish again); one that could not be read (a program holds a file of it without sharing) is kept the same way: close that program and finish again. The files are not held between that reading and the removal: a program of this account that changes one in that instant could as well delete the folder itself. Finish removes the original only after every file of it is read and found in the copy. A move back that is put back removes the folder it was copying back by its identity: that folder is named after the move, beside the link, and the copy stays the data.",
    ],
    values: &[("outcome", MOVE_OUTCOMES), ("place", SIDE_PLACES), ("state", SIDE_STATES)],
    startable: true,
    ends: true,
    default_notes: &[("--max", "110s; under start: 24h")],
    ..Cmd::EMPTY
};

const FORGET: Cmd = Cmd {
    name: "forget",
    purpose: "Forget VibeSpace's record of a move that did not finish, as the window's Forget this record: only its journal file goes and nothing on the disk is touched; what is left where (the original, the copy, a link) stays as it is, yours to keep or remove by hand, and VibeSpace can no longer finish it, put it back or move it back.",
    args: &[MOVE_ID],
    examples: &["forget 3fa2c1", "forget 3fa2c1 --max 5m"],
    options: &[Opt::value("--max", Type::Duration { min_ms: 1000, max_ms: 600_000 }, Def::Text("110s"), "How long forget reads the copy against the original to say copy_holds_more (every file and stream: a big copy takes a while). Past it the read stops, copy_holds_more is null and the summary says so, and the record is forgotten anyway. At most 10m.")],
    result: "summary, move_id, outcome (forgotten, nothing_to_do, or stuck: the record was not forgotten, and error says why), folder, to, copy_holds_more (true: the copy holds files the original does not, or that could not be told, so once the record goes nothing in VibeSpace points to the only place of them; false: the original holds all of it; null: no copy of VibeSpace's, its folders are not on this PC, or the read did not end within --max), sides [ { place, path, state } ] (each place as it is, left as it is; empty when its folders are not on this PC).",
    notes: &["A finished move's record is never forgotten (refused, moved): it is what Move back works from, and the window never offers that. The window offers Forget once Finish or Put it back could not go on; forget does it when asked."],
    values: &[("outcome", MOVE_OUTCOMES), ("place", SIDE_PLACES), ("state", SIDE_STATES)],
    ..Cmd::EMPTY
};

const START: Cmd = Cmd {
    purpose: "Start apply or finish in the background and answer at once with the run's id: for a move too big to finish within a caller's timeout. status, stop and runs follow it.",
    result: "summary, run { id, file, pid, pid_started, command, plan, move_id }. The run file (in VibeSpace's runs folder, or at start's --out; status reads it) says state waiting, running (progress { stage (copying, checking, finishing), copied_bytes, checked_bytes, total_bytes, check { files_done, files, bytes_done, bytes } while the copy is checked against the original; numbers only, never a file's name }), then done, stopped, failed or interrupted, with outcome and move_id at the end. While a run is going its file is replaced whole now and then: a reader that finds it missing for an instant should try once more. The plan or move is checked before anything is started, and again by the background copy. A link at VibeSpace's own runs folder refuses background runs (error.state link).",
    ..core::START
};

const STATUS: Cmd = Cmd {
    purpose: "The state of a background apply or finish, rebuilt from its run file.",
    result: "summary, state, stale (true: a going run whose process is gone), quiet_ms, settled (true: this status found the run's process gone and marked its run file interrupted), run { id, file, pid, pid_started, command, plan, move_id }, progress { stage, copied_bytes, checked_bytes, total_bytes, check }, outcome (null until it ends), error { code, message, state } when it did not do everything. Everything is rebuilt from the file's checked fields; a run file holds numbers and ids, never a file's name. A run that was interrupted (its process killed, the PC off) leaves its move as the window's journal says: moves shows it, finish completes it.",
    values: &[("state", &["waiting", "running", "done", "stopped", "failed", "interrupted"])],
    ..core::STATUS
};

const STOP: Cmd = Cmd {
    purpose: "Ask a background apply or finish to stop at the next point the window lets a person stop: while files are copied, the move is cancelled and nothing changes (the window's Cancel); while the copy is checked against the original, the check stops and both are kept (the window's Stop). Past those it finishes. No process is ended.",
    result: "id, state (the state the run ended in; for a run that had ended already, that state), move_id. A run that does not answer within 10 seconds (it is past the last point it can stop, or a read hangs on a failing disk) is left running: busy, state not_finished; it stops at the next point it can, or finishes.",
    ..core::STOP
};

const RUNS: Cmd = Cmd {
    purpose: "List the background applies and finishes, newest first.",
    result: "summary, runs [ { id, file, state, stale, quiet_ms, command, plan, move_id, progress, outcome, summary } ], runs_total, cut (true when the runs folder held more entries than one listing reads: runs_total is then only the runs among those read, at least that many), skipped (run files that could not be read), more. A run whose process is gone is marked interrupted as it is listed. Run files go 30 days after they were made.",
    ..core::RUNS
};

/// The background copy of `start apply|finish`: `_detached <id> <file> <command> ...`.
const DETACHED: Cmd = Cmd {
    name: CHILD,
    hidden: true,
    starts: true,
    args: &[
        Arg { name: "id", ty: Type::RunId, required: true, many: false, meaning: "" },
        Arg { name: "file", ty: Type::Path, required: true, many: false, meaning: "" },
        Arg { name: "command", ty: Type::Text("command name"), required: true, many: false, meaning: "" },
    ],
    ..Cmd::EMPTY
};

/// A move command's line, checked.
#[derive(Debug, PartialEq)]
pub enum MoveLine {
    PlanMove { folder: OsString, to: OsString, max: Duration },
    PlanBack { id: String, max: Duration },
    Apply { plan: String, max: Duration },
    Finish { id: String, max: Duration },
    Forget { id: String, max: Duration },
    Status(OsString),
    Stop(String),
    Runs(usize),
}

/// A move's id as the journal makes it: 6 hex digits.
pub fn is_move_id(s: &str) -> bool {
    s.len() == 6 && s.bytes().all(|c| c.is_ascii_hexdigit())
}

/// `--max` as the line has it: given, else 24h under start (and in its background copy), else 110s;
/// over 10m in the foreground is a usage error.
fn move_max(p: &core::Parsed) -> Result<Duration, Usage> {
    let started = p.started_by().is_some();
    let max = match p.duration("--max") {
        Some(m) if p.given("--max") => m,
        _ if started => MOVE_BACKGROUND_MAX,
        _ => MAX_DEFAULT,
    };
    if !started && max > MOVE_FOREGROUND_MAX && p.name() != "plan" {
        let shown = format!("{}s", max.as_secs());
        return Err(core::usage(&APP, Some(p.name()), "--max goes up to 10m in the foreground; start runs it in the background for up to 24h.", Some(std::ffi::OsStr::new(&shown))));
    }
    Ok(max)
}

/// The move commands' lines (`line`'s part for them).
fn move_line(p: &core::Parsed) -> Result<MoveLine, Usage> {
    let cmd = Some(p.name());
    let id_of = |a: Option<&OsString>| -> Result<String, Usage> {
        match a.and_then(|s| s.to_str()) {
            Some(s) if is_move_id(s) => Ok(s.to_ascii_lowercase()),
            _ => Err(core::usage(&APP, cmd, "That is not a move id (6 hex digits, as moves lists it).", a.map(OsString::as_os_str))),
        }
    };
    Ok(match p.name() {
        "plan" => {
            let max = move_max(p)?;
            if p.args.first().and_then(|a| a.to_str()) == Some("move-back") {
                if p.given("--to") {
                    return Err(core::usage(&APP, cmd, "plan move-back takes no --to: the move's journal says where the folder goes back to.", None));
                }
                MoveLine::PlanBack { id: id_of(p.args.get(1))?, max }
            } else {
                let Some(to) = p.text("--to") else { return Err(core::usage(&APP, cmd, "plan move needs --to, the folder on the other drive it goes into.", None)) };
                let folder = p.args.get(1).cloned().unwrap_or_default();
                use std::os::windows::ffi::OsStrExt;
                if folder.encode_wide().all(|c| c == u16::from(b' ')) {
                    return Err(core::usage(&APP, cmd, "The folder to move cannot be empty.", None));
                }
                MoveLine::PlanMove { folder, to: to.to_os_string(), max }
            }
        }
        "apply" => {
            let first = p.args.first();
            if !first.and_then(|a| a.to_str()).is_some_and(is_plan_id) {
                return Err(core::usage(&APP, cmd, "That is not a plan id (as plan printed it).", first.map(OsString::as_os_str)));
            }
            MoveLine::Apply { plan: first.and_then(|a| a.to_str()).unwrap_or_default().to_string(), max: move_max(p)? }
        }
        "finish" => MoveLine::Finish { id: id_of(p.args.first())?, max: move_max(p)? },
        "forget" => MoveLine::Forget { id: id_of(p.args.first())?, max: move_max(p)? },
        "status" => MoveLine::Status(p.args.first().cloned().unwrap_or_default()),
        "stop" => MoveLine::Stop(p.args.first().map(|a| a.to_string_lossy().into_owned()).unwrap_or_default()),
        _ => MoveLine::Runs(p.number("--limit").map_or(20, |n| usize::try_from(n).unwrap_or(usize::MAX))),
    })
}

/// A folder held for a whole move command: walked from its drive down (a junction onto a local
/// folder passed by its target), then opened as itself by handle from its walked parent with
/// traverse and attribute access, shared for reading and writing, never deleting, and proved the
/// folder the walk reached (its file id). While it lives neither it nor any folder above it can be
/// renamed or removed. A drive's root is held by the walk itself (a root cannot be renamed).
struct Hold {
    /// Where it is, plain (`X:\...`), as the drive stores its names.
    root: PathBuf,
    file: Option<std::fs::File>,
    walked: Option<guard::Walked>,
}

/// A raw handle lent to the guard's handle operations (the owner keeps it open).
struct Raw(std::os::windows::io::RawHandle);

impl std::os::windows::io::AsRawHandle for Raw {
    fn as_raw_handle(&self) -> std::os::windows::io::RawHandle {
        self.0
    }
}

impl Hold {
    fn raw(&self) -> Option<Raw> {
        use std::os::windows::io::AsRawHandle;
        match (&self.file, &self.walked) {
            (Some(f), _) => Some(Raw(f.as_raw_handle())),
            (None, Some(w)) => w.folder().map(|h| Raw(h.as_raw_handle())),
            _ => None,
        }
    }

    /// Still at its place: the path Windows gives for the held handle is `root`.
    fn still(&self) -> bool {
        use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
        let Some(h) = self.raw() else { return false };
        let mut buf = vec![0u16; 32 * 1024];
        // SAFETY: the held handle (kept open by `self`) and a buffer of the length given.
        let n = unsafe { GetFinalPathNameByHandleW(h.0 as _, buf.as_mut_ptr(), buf.len() as u32, 0) } as usize;
        if n == 0 || n >= buf.len() {
            return false;
        }
        use std::os::windows::ffi::OsStringExt;
        let p = crate::scan::normalize(&PathBuf::from(OsString::from_wide(&buf[..n])));
        crate::relocate::same_path(&p, &self.root)
    }
}

/// A walk's refusal as its word (not there is `not_found`).
fn walk_word(r: WalkRefusal) -> &'static str {
    match r {
        WalkRefusal::Missing { .. } => "not_found",
        r => r.word(),
    }
}

/// A walked verbatim path in its plain form (`X:\...`), or None when it is no drive path.
fn plain_drive_path(p: &Path) -> Option<PathBuf> {
    let n = crate::scan::normalize(p);
    let s = n.as_os_str().encode_wide_vec();
    (s.len() >= 3 && s[1] == u16::from(b':') && s[2] == u16::from(b'\\') && s[0] < 128 && (s[0] as u8).is_ascii_alphabetic()).then_some(n)
}

trait WideVec {
    fn encode_wide_vec(&self) -> Vec<u16>;
}

impl WideVec for std::ffi::OsStr {
    fn encode_wide_vec(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().collect()
    }
}

/// `c` held for the command (`Hold`). Err: the word.
fn hold_folder(c: &Checked) -> Result<Hold, &'static str> {
    let rules = guard::WalkRules { junctions: true, ..guard::WalkRules::default() };
    let w = guard::walk(c, rules).map_err(walk_word)?;
    if !w.is_folder() {
        return Err("not_a_folder");
    }
    let root = plain_drive_path(w.as_path()).ok_or("network")?;
    let id = w.folder().ok_or("unreadable")?.stat().map_err(|e| e.word())?.id;
    let Some(name) = w.names().last().cloned() else { return Ok(Hold { root, file: None, walked: Some(w) }) };
    let parent = w.as_path().parent().ok_or("unreadable")?;
    let pc = guard::check_path(parent, Path::new(""), &guard::NoPlaces).map_err(Refusal::word)?;
    let pw = guard::walk(&pc, rules).map_err(walk_word)?;
    let ph = pw.folder().ok_or("unreadable")?;
    // FILE_TRAVERSE | FILE_READ_ATTRIBUTES; FILE_OPEN; FILE_DIRECTORY_FILE.
    let how = guard::OpenIn { access: 0x20 | 0x80, share: 1 | 2, disposition: 1, options: 1, attributes: 0 };
    let f = guard::open_in(ph, &name, how).map_err(|e| e.word())?;
    let e = guard::stat_handle(&f).map_err(|e| e.word())?;
    if e.is_link() || !e.is_folder() {
        return Err("link");
    }
    if id == [0; 16] || e.id != id {
        return Err("changed");
    }
    Ok(Hold { root, file: Some(f), walked: None })
}

/// The name a held folder stores for the entry `name` (its case; a short 8.3 alias is refused as
/// `odd_name`, never taken for the entry it stands for). Err: the word.
fn stored_name(h: &Hold, name: &std::ffi::OsStr) -> Result<OsString, &'static str> {
    let raw = h.raw().ok_or("unreadable")?;
    // FILE_READ_ATTRIBUTES, shared every way; FILE_OPEN; as itself.
    let how = guard::OpenIn { access: 0x80, share: 7, disposition: 1, options: 0, attributes: 0 };
    let f = guard::open_in(&raw, name, how).map_err(|e| match e {
        AtError::Missing => "not_found",
        AtError::Name => "odd_name",
        e => e.word(),
    })?;
    let e = guard::stat_handle(&f).map_err(|e| e.word())?;
    Ok(if e.name.is_empty() { name.to_os_string() } else { e.name })
}

/// A guard error of the held operations as an I/O error for the engine.
fn at_io(e: AtError) -> std::io::Error {
    match e {
        AtError::Io(e) => e,
        AtError::Exists => std::io::Error::from_raw_os_error(183),
        AtError::Busy => std::io::Error::from_raw_os_error(32),
        AtError::Missing => std::io::Error::from_raw_os_error(2),
        e => std::io::Error::other(e.word()),
    }
}

/// The junction at `name` inside the folder held by `parent`, leading to `target`: made new by
/// that handle (FILE_CREATE: never over anything there, a link of that name included), its reparse
/// data set on the handle that made it; removed by that handle again when the data cannot be set.
fn junction_at(parent: &Raw, name: &std::ffi::OsStr, target: &Path) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;
    let buf = crate::relocate::win::junction_buffer(target)?;
    // GENERIC_WRITE | DELETE | FILE_READ_ATTRIBUTES; no sharing; FILE_CREATE; FILE_DIRECTORY_FILE.
    let how = guard::OpenIn { access: 0x4000_0000 | 0x0001_0000 | 0x80, share: 0, disposition: 2, options: 1, attributes: 0 };
    let f = guard::open_in(parent, name, how).map_err(at_io)?;
    let mut got = 0u32;
    // SAFETY: the folder just made (kept open by `f`), the reparse buffer of the length given.
    let ok = unsafe { DeviceIoControl(f.as_raw_handle() as _, FSCTL_SET_REPARSE_POINT, buf.as_ptr().cast(), buf.len() as u32, std::ptr::null_mut(), 0, &mut got, std::ptr::null_mut()) } != 0;
    if ok {
        return Ok(());
    }
    let e = std::io::Error::last_os_error();
    let _ = guard::delete_by_handle(&f, true);
    Err(e)
}

/// The engine's disk for one move command: the real one (or the engine's fake drives) with every
/// change, listing, copy and hash confined to the held folders, a place off this PC never looked
/// at, each held folder proved at its place at every step, and the one link this command may make
/// made by handle (`junction_at`). Anything else is refused as an I/O error, which the engine
/// answers as it answers any failure (it puts back what it began).
struct Confined<'a> {
    inner: &'a dyn crate::relocate::fs::Fs,
    holds: &'a [Hold],
    /// The link this command may make: at, leading to.
    link: Option<(PathBuf, PathBuf)>,
    broken: std::sync::atomic::AtomicBool,
    /// Told each step's name (a move's id is learned at "journaled").
    seen: &'a (dyn Fn(&str) + Sync),
    /// The folder being copied, held while its files are copied (`Grab`).
    grab: Grab,
}

/// The folder a move copies (the moved folder; a move back: the copy), opened as itself by its
/// held parent's handle and held without delete sharing while its files are copied (it
/// cannot be renamed or swapped for a link meanwhile). Taken at the step after the journal is
/// written ("journaled", "back-journaled": after the engine's own plan, which asks whether the
/// folder may be renamed), proved the plan's folder by its file id (else the copy's folder is
/// never made: nothing changes); let go at the step after the copy ("copied", "back-copied"), right
/// before the engine renames it aside on a handle that proves its identity again.
#[derive(Default)]
struct Grab {
    /// Which held folder it is in, its name, its identity.
    want: Mutex<Option<(usize, OsString, crate::relocate::win::Identity)>>,
    held: Mutex<Option<std::fs::File>>,
    failed: std::sync::atomic::AtomicBool,
}

fn outside() -> std::io::Error {
    std::io::Error::other("outside the folders this command holds")
}

impl Confined<'_> {
    fn inside(&self, p: &Path) -> std::io::Result<()> {
        use std::sync::atomic::Ordering;
        if self.broken.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("a folder this command holds is no longer at its place"));
        }
        if self.holds.iter().any(|h| crate::relocate::within(p, &h.root)) { Ok(()) } else { Err(outside()) }
    }

    /// A place outside the held folders is looked at only when it is on this PC (judged by its
    /// text and a walk that contacts nothing: `cli_guard::on_this_pc`).
    fn may_look(&self, p: &Path) -> std::io::Result<()> {
        if self.holds.iter().any(|h| crate::relocate::within(p, &h.root)) || guard::on_this_pc(p) { Ok(()) } else { Err(std::io::Error::from_raw_os_error(2)) }
    }
}

impl crate::relocate::fs::Fs for Confined<'_> {
    fn item(&self, p: &Path, follow: bool) -> std::io::Result<crate::relocate::win::Item> {
        self.may_look(p)?;
        self.inner.item(p, follow)
    }
    fn final_path(&self, p: &Path) -> std::io::Result<PathBuf> {
        self.may_look(p)?;
        self.inner.final_path(p)
    }
    fn volume(&self, p: &Path) -> std::io::Result<crate::relocate::win::Volume> {
        self.inside(p)?;
        self.inner.volume(p)
    }
    fn list(&self, dir: &Path) -> std::io::Result<Vec<crate::relocate::win::Entry>> {
        self.inside(dir)?;
        self.inner.list(dir)
    }
    fn holders(&self, files: &[PathBuf], stop: &dyn Fn() -> bool) -> Result<Vec<(u32, String)>, String> {
        if let Some(f) = files.iter().find(|f| self.inside(f).is_err()) {
            return Err(format!("{} is outside the folders this command holds", crate::relocate::show(f)));
        }
        self.inner.holders(files, stop)
    }
    fn may_rename(&self, dir: &Path) -> std::io::Result<()> {
        self.inside(dir)?;
        self.inner.may_rename(dir)
    }
    fn may_add(&self, dir: &Path) -> std::io::Result<()> {
        self.inside(dir)?;
        self.inner.may_add(dir)
    }
    fn create_dir(&self, p: &Path) -> std::io::Result<()> {
        self.inside(p)?;
        if self.grab.failed.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(std::io::Error::other("the folder to copy is not the one planned (it could not be held as itself)"));
        }
        self.inner.create_dir(p)
    }
    fn copy_dacl(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        self.inside(from)?;
        self.inside(to)?;
        self.inner.copy_dacl(from, to)
    }
    fn copy_dir_attributes(&self, from: &Path, to: &Path) {
        if self.inside(from).is_ok() && self.inside(to).is_ok() {
            self.inner.copy_dir_attributes(from, to)
        }
    }
    fn copy_dir_times(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        self.inside(from)?;
        self.inside(to)?;
        self.inner.copy_dir_times(from, to)
    }
    fn dacl(&self, p: &Path) -> std::io::Result<Option<String>> {
        self.inside(p)?;
        self.inner.dacl(p)
    }
    fn set_dacl(&self, p: &Path, sddl: &str) -> std::io::Result<()> {
        self.inside(p)?;
        self.inner.set_dacl(p, sddl)
    }
    fn flush(&self, p: &Path) -> std::io::Result<()> {
        self.inside(p)?;
        self.inner.flush(p)
    }
    fn copy(&self, src: &Path, dst: &Path, step: &dyn Fn(u64) -> bool) -> std::io::Result<bool> {
        self.inside(src)?;
        self.inside(dst)?;
        self.inner.copy(src, dst, step)
    }
    fn hash(&self, p: &Path, unbuffered: bool, stop: &dyn Fn() -> bool, read: &dyn Fn(u64)) -> std::io::Result<Option<crate::relocate::win::Digest>> {
        self.inside(p)?;
        self.inner.hash(p, unbuffered, stop, read)
    }
    fn rename_if(&self, from: &Path, to: &Path, is: &dyn Fn(&crate::relocate::win::Item) -> bool) -> std::io::Result<bool> {
        self.inside(from)?;
        self.inside(to)?;
        self.inner.rename_if(from, to, is)
    }
    fn junction(&self, at: &Path, target: &Path) -> std::io::Result<()> {
        self.inside(at)?;
        let ok = self.link.as_ref().is_some_and(|(a, t)| crate::relocate::same_path(a, at) && crate::relocate::same_path(t, target));
        if !ok {
            return Err(std::io::Error::other("not the link this command may make"));
        }
        let (Some(parent), Some(name)) = (at.parent(), at.file_name()) else { return Err(outside()) };
        let hold = self.holds.iter().find(|h| crate::relocate::same_path(&h.root, parent)).ok_or_else(outside)?;
        junction_at(&hold.raw().ok_or_else(outside)?, name, target)
    }
    fn junction_target(&self, at: &Path) -> std::io::Result<Option<PathBuf>> {
        self.inside(at)?;
        self.inner.junction_target(at)
    }
    fn remove_dir(&self, p: &Path) -> std::io::Result<()> {
        self.inside(p)?;
        remove_dir_held(p)
    }
    fn remove_tree(&self, p: &Path) -> std::io::Result<()> {
        self.inside(p)?;
        remove_tree_held(self.inner, p)
    }
    fn remove_tree_if(&self, p: &Path, is: &dyn Fn(&crate::relocate::win::Item) -> bool) -> std::io::Result<bool> {
        self.inside(p)?;
        remove_tree_held_if(self.inner, p, is)
    }
    fn same_prefix(&self, copy: &Path, original: &Path, stop: &dyn Fn() -> bool) -> std::io::Result<Option<bool>> {
        self.inside(copy)?;
        self.inside(original)?;
        self.inner.same_prefix(copy, original, stop)
    }
    fn streams(&self, p: &Path) -> std::io::Result<Vec<OsString>> {
        self.inside(p)?;
        self.inner.streams(p)
    }
    fn checkpoint(&self, at: &str) {
        if (at == "journaled" || at == "back-journaled")
            && let Some((i, name, id)) = self.grab.want.lock().ok().and_then(|mut w| w.take())
        {
            match self.holds.get(i).ok_or("unreadable").and_then(|h| hold_inside(h, &name, &id)) {
                Ok(f) => *self.grab.held.lock().unwrap_or_else(|e| e.into_inner()) = Some(f),
                Err(_) => self.grab.failed.store(true, std::sync::atomic::Ordering::Relaxed),
            }
        }
        if (at == "copied" || at == "back-copied")
            && let Ok(mut g) = self.grab.held.lock()
        {
            *g = None;
        }
        // Each step but the per-file ones: every held folder is still at its place.
        if !at.contains(' ') && !self.holds.iter().all(Hold::still) {
            self.broken.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        (self.seen)(at);
        self.inner.checkpoint(at);
    }
}

/// `p` walked from its drive down with no link passed at any step, and held (`cli_guard::walk`).
fn walk_held(p: &Path) -> std::io::Result<guard::Walked> {
    let c = guard::check_path(p, Path::new(""), &guard::NoPlaces).map_err(|r| std::io::Error::other(r.word()))?;
    guard::walk(&c, guard::WalkRules::default()).map_err(|r| match r {
        WalkRefusal::Missing { .. } => std::io::Error::from_raw_os_error(2),
        r => std::io::Error::other(r.word()),
    })
}

/// A name the guard's by-handle opens refuse (it ends in a dot or a space: Windows' own rules let
/// such a name exist, and only a verbatim path reaches it).
fn odd_tail(name: &std::ffi::OsStr) -> bool {
    use std::os::windows::ffi::OsStrExt;
    matches!(name.encode_wide().last(), Some(46 | 32))
}

/// FILE_DELETE | FILE_READ_ATTRIBUTES, shared every way, FILE_OPEN, as itself.
const DELETE_ME: guard::OpenIn = guard::OpenIn { access: 0x0001_0000 | 0x80, share: 7, disposition: 1, options: 0, attributes: 0 };

/// The engine's `remove_tree` for the command line, BY HANDLE: the folder above walked
/// and held, each entry looked at as itself through that handle, a folder walked as itself (no
/// link at any step) and held while its entries go, each entry opened as itself by its folder's
/// handle, proved the one listed (file id, kind) and deleted by that handle; a link goes as the
/// link, never through it. A swap between a look and a delete is refused, never followed. An
/// entry whose name ends in a dot or a space (which the by-handle opens refuse) is removed by path,
/// as the window removes it.
fn remove_tree_held(inner: &dyn crate::relocate::fs::Fs, p: &Path) -> std::io::Result<()> {
    let (Some(parent), Some(name)) = (p.parent(), p.file_name()) else { return Err(outside()) };
    if odd_tail(name) {
        return inner.remove_tree(p);
    }
    let pw = walk_held(parent)?;
    let ph = pw.folder().ok_or_else(outside)?;
    let e = guard::stat_at(ph, name).map_err(at_io)?;
    remove_entry(inner, ph, parent, &e)
}

/// `remove_tree_held` only while what `p` names is what `is` accepts: the entry opened as
/// itself by its held folder's handle, `is` asked of what that handle says (identity, kind), and
/// the file id it proved carried into every later step of the removal (each step compares the id
/// it opens with it). Ok(false): it is not, nothing removed. A name ending in a dot or a space goes
/// by the engine's own identity-checked route.
fn remove_tree_held_if(inner: &dyn crate::relocate::fs::Fs, p: &Path, is: &dyn Fn(&crate::relocate::win::Item) -> bool) -> std::io::Result<bool> {
    let (Some(parent), Some(name)) = (p.parent(), p.file_name()) else { return Err(outside()) };
    if odd_tail(name) {
        return inner.remove_tree_if(p, is);
    }
    let pw = walk_held(parent)?;
    let ph = pw.folder().ok_or_else(outside)?;
    let e = guard::stat_at(ph, name).map_err(at_io)?;
    // FILE_READ_ATTRIBUTES, shared every way, FILE_OPEN, as itself.
    let look = guard::OpenIn { access: 0x80, share: 7, disposition: 1, options: 0, attributes: 0 };
    let f = guard::open_in(ph, name, look).map_err(at_io)?;
    let held = crate::relocate::win::item_of_file(&f)?;
    drop(f);
    // `is` judges what the engine's disk says of it (its volume as that disk names it: the dev
    // seam's fake drives too); the handle binds it: the same file id as the entry listed.
    let it = inner.item(p, false)?;
    if !is(&it) || held.ident.file != e.id || it.ident.file != e.id || held.tag.is_some() {
        return Ok(false);
    }
    remove_entry(inner, ph, parent, &e).map(|()| true)
}

fn remove_entry(inner: &dyn crate::relocate::fs::Fs, ph: &guard::Held, parent: &Path, e: &guard::Entry) -> std::io::Result<()> {
    let here = parent.join(&e.name);
    if odd_tail(&e.name) {
        return inner.remove_tree(&here);
    }
    if e.is_folder() {
        let w = walk_held(&here)?;
        let h = w.folder().ok_or_else(outside)?;
        if h.stat().map_err(at_io)?.id != e.id {
            return Err(std::io::Error::other("a folder changed while it was removed"));
        }
        loop {
            let l = guard::list_at(h, 100_000).map_err(at_io)?;
            for c in &l.entries {
                remove_entry(inner, h, &here, c)?;
            }
            if !l.cut {
                break;
            }
        }
    }
    let f = guard::open_in(ph, &e.name, DELETE_ME).map_err(at_io)?;
    let now = guard::stat_handle(&f).map_err(at_io)?;
    if now.id != e.id || now.is_link() != e.is_link() || (now.attributes ^ e.attributes) & 0x10 != 0 {
        return Err(std::io::Error::other("an entry changed while it was removed"));
    }
    guard::delete_by_handle(&f, true).map_err(at_io)
}

/// The engine's `remove_dir` (an empty folder, or a link itself) for the command line, by handle:
/// the folder above walked and held, the entry opened as itself through it, a folder or a link to
/// one only, deleted by that handle (a folder that is not empty stays: ERROR_DIR_NOT_EMPTY).
fn remove_dir_held(p: &Path) -> std::io::Result<()> {
    let (Some(parent), Some(name)) = (p.parent(), p.file_name()) else { return Err(outside()) };
    let pw = walk_held(parent)?;
    let ph = pw.folder().ok_or_else(outside)?;
    let f = guard::open_in(ph, name, DELETE_ME).map_err(at_io)?;
    let now = guard::stat_handle(&f).map_err(at_io)?;
    if now.attributes & 0x10 == 0 {
        return Err(std::io::Error::from_raw_os_error(267));
    }
    guard::delete_by_handle(&f, true).map_err(at_io)
}

/// The folder `name` inside the held folder `h`, opened as itself and held without delete sharing
/// (traverse and attribute access; others may read and write in it), proved to be the folder of
/// file id `id`. Err: the word.
fn hold_inside(h: &Hold, name: &std::ffi::OsStr, id: &crate::relocate::win::Identity) -> Result<std::fs::File, &'static str> {
    // A FAT or exFAT identity is not full (its index in the first eight bytes, as the guard reads
    // it too): compared as read, never refused for that.
    if id.file == [0; 16] {
        return Err("changed");
    }
    let raw = h.raw().ok_or("unreadable")?;
    let how = guard::OpenIn { access: 0x20 | 0x80, share: 1 | 2, disposition: 1, options: 1, attributes: 0 };
    let f = guard::open_in(&raw, name, how).map_err(|e| e.word())?;
    let e = guard::stat_handle(&f).map_err(|e| e.word())?;
    if e.is_link() || !e.is_folder() || e.id != id.file {
        return Err("changed");
    }
    Ok(f)
}

/// A saved move plan. Its id is `base` and the start of the SHA-256 of these exact bytes.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct MovePlanFile {
    pub format: u32,
    pub base: String,
    /// `move` or `move_back`.
    pub kind: String,
    /// move: the folder that moves; move_back: its old path (the link).
    pub folder: PathBuf,
    /// move: the folder picked to go into.
    pub into: Option<PathBuf>,
    /// Where the data goes.
    pub to: PathBuf,
    /// The folder that moves (move: the original; move_back: the copy), as the plan saw it.
    pub ident: crate::relocate::win::Identity,
    /// move: the destination folder's identity.
    pub into_ident: Option<crate::relocate::win::Identity>,
    pub to_real: PathBuf,
    /// move_back: the move's id and the SHA-256 of its journal record as the plan read it.
    pub move_id: Option<String>,
    pub record: Option<String>,
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub to_root: String,
    pub to_fs: String,
}

/// A journal record's fingerprint (the SHA-256 of its JSON, as the engine serialises it).
fn record_hash(r: &Record) -> Option<String> {
    let body = serde_json::to_vec(r).ok()?;
    let d = crate::relocate::win::sha256(&body).ok()?;
    Some(d.iter().map(|b| format!("{b:02x}")).collect())
}

/// The plain path as a document shows it.
fn path_j(p: &Path) -> core::J {
    core::J::Str(shown(p).0)
}

fn opt_path_j(p: Option<&Path>) -> core::J {
    p.map_or(core::J::Null, path_j)
}

/// The engine's environment for a move command, with VibeSpace's move journal folder held as its
/// own for the command (a link, a share or a placeholder refuses it). `make`: made when missing
/// (apply, finish, forget); a plan makes nothing, and a missing folder is no move.
#[allow(clippy::result_large_err)] // core's Failure, handed straight on
fn move_env(s: &Services, make: bool) -> Result<(crate::relocate::Env, Option<guard::OwnFolder>), Failure> {
    if make {
        make_data_root(s)?;
    }
    let parts: Vec<&str> = s.moves_parts.iter().map(String::as_str).collect();
    let held = match guard::own_folder(&s.local_data, &parts, make) {
        Ok(h) => Some(h),
        Err(WalkRefusal::Missing { .. }) if !make => None,
        Err(r) => return Err(Failure::refused("VibeSpace's move journal folder is not a plain folder of its own on this PC, so nothing was read or written there.", walk_word(r))),
    };
    let env = (s.relocate_env)();
    if !env.journal.as_ref().is_some_and(|j| crate::relocate::same_path(&j.dir, &parts.iter().fold(s.local_data.clone(), |p, x| p.join(x)))) {
        return Err(Failure::new("internal", INTERNAL));
    }
    Ok((env, held))
}

/// A portable copy's `VibeSpace-data` beside the exe, made right before the first write: the
/// shared library makes the data folder and the parts below it, not the one above it. One that is
/// a link (a junction or a symbolic link), or has a link as its `config` or `local`, is refused:
/// the library would go through a junction there, and anyone holding the stick could send the
/// writes elsewhere.
#[allow(clippy::result_large_err)] // core's Failure, handed straight on
fn make_data_root(s: &Services) -> Result<(), Failure> {
    let Some(dir) = &s.portable else { return Ok(()) };
    if let Err(e) = crate::portable::make_data_root(dir) {
        return Err(Failure::new("io", format!("VibeSpace-data beside the exe could not be made ({}), so nothing was done.", core::os_words(&e))));
    }
    match crate::portable::data_link(dir) {
        Some(link) => Err(data_link_refusal(&link)),
        None => Ok(()),
    }
}

/// The refusal of a command that reads or writes a portable copy's folders when `VibeSpace-data`,
/// or its `config` or `local`, is a link: `path` names the one that is.
fn data_link_refusal(link: &Path) -> Failure {
    Failure::refused("VibeSpace-data beside the exe, or its config or local folder, leads elsewhere through a link (error.path is the link), which the command line never follows, so nothing was read or written there.", "link").with_path(link)
}

/// VibeSpace's move plans folder, held as its own (`make`: by plan only); 30-day prune.
#[allow(clippy::result_large_err)] // core's Failure, handed straight on
fn move_plans(s: &Services, make: bool) -> Result<guard::OwnFolder, Failure> {
    if make {
        make_data_root(s)?;
    }
    let plans = guard::own_folder(&s.local_data, &["move-plans"], make).map_err(|r| match r {
        WalkRefusal::Missing { .. } => Failure::new("not_found", "There is no plan with that id: it was never made, or it is more than 30 days old."),
        r => Failure::refused("VibeSpace's move plans folder is not a plain folder of its own on this PC, so nothing was read or written there.", r.word()),
    })?;
    let cutoff = now_ms().saturating_sub(PLAN_KEEP_DAYS * 86_400_000);
    let old = |n: &std::ffi::OsStr| n.to_str().and_then(plan_file_id).is_some_and(|id| is_plan_id(id) && plan_time(id).is_some_and(|ms| ms < cutoff));
    let _ = plans.prune(&old, Duration::ZERO);
    Ok(plans)
}

/// The record of move `id` as the journal says it now (`read_moves`, by handle: never the window's
/// reader).
#[allow(clippy::result_large_err)] // core's Failure, handed straight on
fn record_of(s: &Services, id: &str) -> Result<Record, Failure> {
    let (records, _) = (s.moves)().map_err(not_read)?;
    records.into_iter().find(|r| r.id == id).ok_or_else(|| Failure::new("not_found", "There is no move with that id in VibeSpace's journal.").with_value(std::ffi::OsStr::new(id)))
}

const HELD_REFUSED: &str = "A folder this command works in could not be held as itself (error.state says why), so nothing was done.";

/// The folders a journal record's move works in (the original's and the copy's), held. Their
/// places come from the journal, judged with no server known, and must be reached as the journal
/// spells them (a junction on the way: `link`).
#[allow(clippy::result_large_err)] // core's Failure, handed straight on
fn hold_record(rec: &Record) -> Result<[Hold; 2], Failure> {
    let one = |p: &Path| -> Result<Hold, Failure> {
        let refused = |w: &'static str| Failure::refused(HELD_REFUSED, w).with_path(p);
        let parent = p.parent().ok_or_else(|| refused("drive"))?;
        let c = guard::check_path(parent, Path::new(""), &guard::NoPlaces).map_err(|r| refused(r.word()))?;
        let h = hold_folder(&c).map_err(refused)?;
        if !crate::relocate::same_path(&h.root, &crate::scan::normalize(parent)) {
            return Err(refused("link"));
        }
        Ok(h)
    };
    Ok([one(&rec.source())?, one(&rec.target())?])
}

/// Where each side of a move is, as words (`run::sides`).
fn sides_j(fs: &dyn crate::relocate::fs::Fs, rec: &Record) -> core::J {
    let place = |l: &str| match l {
        "FOLDER" => "folder",
        "ORIGINAL" => "original",
        "COPY" => "copy",
        "COPIED BACK" => "copied_back",
        _ => "copy_aside",
    };
    core::J::Arr(crate::relocate::run::sides(fs, rec).iter().map(|s| core::J::obj(vec![("place", core::J::from(place(&s.label))), ("path", path_j(&s.path)), ("state", core::J::from(word_of(SIDE_WORDS, &s.state, "other")))])).collect())
}

/// The brakes of a running move: the window's Cancel (`stop`, while files are copied) and Stop
/// (`check`, while the copy is checked against the original), worked by a watcher thread from the
/// time limit and from stop requests; and what the engine said last.
struct Brakes {
    stop: Arc<std::sync::atomic::AtomicBool>,
    check: Arc<std::sync::atomic::AtomicBool>,
    timed: Arc<std::sync::atomic::AtomicBool>,
    asked: Arc<std::sync::atomic::AtomicBool>,
    last: Arc<Mutex<crate::relocate::run::Progress>>,
    done: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// The check before the original goes is under way and not complete: Stop has something to stop
/// (the window's `stoppable`).
fn check_stoppable(p: &crate::relocate::run::Progress) -> bool {
    !p.removing && p.against.is_some_and(|(done, files, ..)| done < files)
}

/// What the run module's watcher needs of a background run.
struct RunWatch {
    cfg: crate::cli_runs::Config,
    id: String,
    file: PathBuf,
    now: Arc<Mutex<RunNow>>,
}

impl Brakes {
    /// The watcher: every STOP_LOOK_MS, the time limit and (in a background run) a stop request
    /// work the brakes as the window's Cancel and Stop buttons are offered (Cancel while files are
    /// copied, when `cancel` allows it; Stop while the check can be stopped); a request that comes
    /// when neither is offered waits for the next point one is. A background run's file is saved
    /// every RUN_SAVE_MS.
    fn new(deadline: Instant, cancel: bool, run: Option<RunWatch>) -> Brakes {
        use std::sync::atomic::{AtomicBool, Ordering};
        let mut b = Brakes {
            stop: Arc::new(AtomicBool::new(false)),
            check: Arc::new(AtomicBool::new(false)),
            timed: Arc::new(AtomicBool::new(false)),
            asked: Arc::new(AtomicBool::new(false)),
            last: Arc::new(Mutex::new(crate::relocate::run::Progress::default())),
            done: Arc::new(AtomicBool::new(false)),
            thread: None,
        };
        let (stop, check, timed, asked, last, done) = (b.stop.clone(), b.check.clone(), b.timed.clone(), b.asked.clone(), b.last.clone(), b.done.clone());
        let thread = std::thread::spawn(move || {
            let mut saved = Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(STOP_LOOK_MS));
                if done.load(Ordering::Relaxed) {
                    return;
                }
                if Instant::now() >= deadline {
                    timed.store(true, Ordering::Relaxed);
                }
                if let Some(r) = &run
                    && !asked.load(Ordering::Relaxed)
                    && crate::cli_runs::pending(&r.cfg, &r.id, "stop")
                {
                    asked.store(true, Ordering::Relaxed);
                }
                if timed.load(Ordering::Relaxed) || asked.load(Ordering::Relaxed) {
                    let p = last.lock().map(|p| p.clone()).unwrap_or_default();
                    if check_stoppable(&p) {
                        check.store(true, Ordering::Relaxed);
                    } else if cancel && !p.finishing {
                        stop.store(true, Ordering::Relaxed);
                    }
                }
                if let Some(r) = &run
                    && saved.elapsed() >= Duration::from_millis(RUN_SAVE_MS)
                {
                    saved = Instant::now();
                    let g = r.now.lock().unwrap_or_else(|e| e.into_inner());
                    if g.ended {
                        return;
                    }
                    run_save(&r.file, &g);
                }
            }
        });
        b.thread = Some(thread);
        b
    }

    /// The engine's progress: kept for the watcher (and the run file through `tell`).
    fn heard(&self, p: &crate::relocate::run::Progress) {
        if let Ok(mut g) = self.last.lock() {
            *g = p.clone();
        }
    }

    /// Why a move that did not happen stopped, when the brakes did it: the time limit or a stop.
    fn why(&self) -> Option<&'static str> {
        use std::sync::atomic::Ordering;
        if self.asked.load(Ordering::Relaxed) {
            Some("stopped")
        } else if self.timed.load(Ordering::Relaxed) {
            Some("time_limit")
        } else {
            None
        }
    }
}

impl Drop for Brakes {
    fn drop(&mut self) {
        self.done.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Words of a move that did not happen: its error code from its state word.
fn failed_failure(word: &'static str, kept: bool, detail: String) -> Failure {
    let f = match word {
        _ if kept => Failure::new("partial", "The move began and did not finish; its journal keeps it, and finish completes it (error.detail says why).").with_state("unfinished"),
        "busy" => Failure::new("busy", "The window or another command is working on this move right now, so nothing was done.").with_state("busy"),
        "stopped" | "time_limit" => Failure::new("stopped", "The move was stopped before anything changed for good (error.state says why).").with_state(word),
        "changed" | "changed_while_moving" => Failure::new("changed", "Something the move depends on changed while it ran, so it was put back as it was (error.detail says what).").with_state(word),
        w => Failure::refused("The move was not done (error.state says why; error.detail in the window's words).", w),
    };
    f.with_detail(detail)
}

/// `plan move <folder> --to <folder>`.
fn plan_move(folder: &std::ffi::OsStr, to: &std::ffi::OsStr, max: Duration, s: &Services) -> Outcome<Res> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let refused = |p: &Path, w: &'static str| Outcome::fail(Failure::refused(HELD_REFUSED, w).with_path(p));
    let (fp, tp) = (Path::new(folder), Path::new(to));
    let src = match guard::check_path(fp, &cwd, s) {
        Ok(c) => c,
        Err(r) => return refused(fp, r.word()),
    };
    let dst = match guard::check_path(tp, &cwd, s) {
        Ok(c) => c,
        Err(r) => return refused(tp, r.word()),
    };
    let (Some(parent), Some(name)) = (src.parent(), src.as_path().file_name().map(std::ffi::OsStr::to_os_string)) else { return refused(fp, "drive") };
    let hp = match hold_folder(&parent) {
        Ok(h) => h,
        Err(w) => return refused(fp, w),
    };
    let hd = match hold_folder(&dst) {
        Ok(h) => h,
        Err(w) => return refused(tp, w),
    };
    let stored = match stored_name(&hp, &name) {
        Ok(n) => n,
        Err(w) => return refused(fp, w),
    };
    let (source, dest) = (hp.root.join(&stored), hd.root.clone());
    let (env, _journal) = match move_env(s, false) {
        Ok(x) => x,
        Err(f) => return Outcome::fail(f),
    };
    let holds = [hp, hd];
    let fs = Confined { inner: &*s.relocate_fs, holds: &holds, link: Some((source.clone(), dest.join(&stored))), broken: Default::default(), seen: &|_| {}, grab: Grab::default() };
    let deadline = Instant::now() + max;
    let plan = crate::relocate::plan(&fs, &env, &crate::relocate::Request { source: source.clone(), dest: dest.clone() }, &|| Instant::now() >= deadline);
    let file = plan.ok().then(|| MovePlanFile {
        format: 1,
        base: String::new(),
        kind: "move".into(),
        folder: source.clone(),
        into: Some(dest.clone()),
        to: plan.to.clone(),
        ident: plan.from_ident.clone(),
        into_ident: crate::relocate::fs::Fs::item(&fs, &dest, true).ok().map(|i| i.ident),
        to_real: plan.to_real.clone(),
        move_id: None,
        record: None,
        files: plan.files,
        folders: plan.folders,
        bytes: plan.bytes,
        to_root: plan.to_root.clone(),
        to_fs: plan.to_fs.clone(),
    });
    plan_answer(s, &plan, file, None, Some(&dest))
}

/// `plan move-back <move id>`.
fn plan_back(id: &str, max: Duration, s: &Services) -> Outcome<Res> {
    let (env, _journal) = match move_env(s, false) {
        Ok(x) => x,
        Err(f) => return Outcome::fail(f),
    };
    let rec = match record_of(s, id) {
        Ok(r) => r,
        Err(f) => return Outcome::fail(f),
    };
    if rec.phase != Phase::Done {
        return Outcome::fail(Failure::refused("That move did not finish, so it cannot be moved back: finish completes it first.", "unfinished"));
    }
    let holds = match hold_record(&rec) {
        Ok(h) => h,
        Err(f) => return Outcome::fail(f),
    };
    let fs = Confined { inner: &*s.relocate_fs, holds: &holds, link: None, broken: Default::default(), seen: &|_| {}, grab: Grab::default() };
    let deadline = Instant::now() + max;
    let plan = crate::relocate::plan_back(&fs, &env, &rec, &|| Instant::now() >= deadline);
    let file = plan.ok().then(|| MovePlanFile {
        format: 1,
        base: String::new(),
        kind: "move_back".into(),
        folder: rec.source(),
        into: None,
        to: rec.source(),
        ident: plan.from_ident.clone(),
        into_ident: None,
        to_real: PathBuf::from(&rec.target_real),
        move_id: Some(rec.id.clone()),
        record: record_hash(&rec),
        files: plan.files,
        folders: plan.folders,
        bytes: plan.bytes,
        to_root: plan.to_root.clone(),
        to_fs: plan.to_fs.clone(),
    });
    plan_answer(s, &plan, file, Some(&rec), None)
}

/// A plan's answer, its file saved (sealed by its id) when it is ready.
fn plan_answer(s: &Services, plan: &crate::relocate::Plan, file: Option<MovePlanFile>, rec: Option<&Record>, into: Option<&Path>) -> Outcome<Res> {
    use crate::format::{bytes, count};
    use core::J;
    let mut plan_id = None;
    if let Some(mut f) = file {
        let plans = match move_plans(s, true) {
            Ok(p) => p,
            Err(f) => return Outcome::fail(f),
        };
        f.base = format!("{:015}-{:05}", now_ms().min(999_999_999_999_999), std::process::id() % 100_000);
        let body = serde_json::to_vec_pretty(&f).unwrap_or_default();
        let Some(id) = plan_id_for(&f.base, &body) else {
            return Outcome::fail(Failure::refused("The plan could not be sealed (no SHA-256 from Windows), so there is nothing to apply.", "unreadable"));
        };
        if let Err(e) = plans.write(&format!("{id}.json"), &body, false) {
            return Outcome::fail(Failure::refused("The plan could not be saved in VibeSpace's own folder, so there is nothing to apply.", e.word()));
        }
        plan_id = Some(id);
    }
    let ready = plan_id.is_some();
    let back = rec.is_some();
    let after = plan.free_after();
    let summary = if ready {
        let fit = match after {
            Some(a) if a >= 0 => format!(" {} stays free there after it.", bytes(a as u64)),
            _ => String::new(),
        };
        if back {
            format!("Ready to move {} ({} files, {} folders) back to its old place; the link there goes.{fit}", bytes(plan.bytes), count(plan.files), count(plan.folders))
        } else {
            format!("Ready to move {} ({} files, {} folders) to the other drive and leave a link at its old path.{fit}", bytes(plan.bytes), count(plan.files), count(plan.folders))
        }
    } else {
        format!("Nothing can be moved: {} (see refusals).", crate::format::plural(plan.refusals.len().max(1) as u64, "reason", "reasons"))
    };
    let rows = |v: &[String], key: &str, word: fn(&str) -> &'static str| J::Arr(v.iter().map(|t| J::obj(vec![(key, J::from(word(t))), ("detail", J::from(t.as_str()))])).collect());
    let link = if back { J::Null } else { J::obj(vec![("at", path_j(&plan.link)), ("leads_to", path_j(&plan.to)), ("kind", J::from("junction"))]) };
    let expires = plan_id.as_deref().and_then(plan_time).map(|ms| (ms / 1000 + MOVE_PLAN_HOURS * 3600) as u32).and_then(rfc3339);
    let drive = |r: &str| if r.is_empty() { J::Null } else { J::from(r) };
    Outcome::ok(Res::J(J::result(
        summary,
        vec![
            ("plan_id", J::from(plan_id)),
            ("expires", J::from(expires)),
            ("ready", J::Bool(ready)),
            ("kind", J::from(if back { "move_back" } else { "move" })),
            ("move_id", J::from(rec.map(|r| r.id.clone()))),
            ("folder", path_j(&plan.link)),
            ("into", opt_path_j(into)),
            ("to", path_j(&plan.to)),
            ("link", link),
            ("files", J::from(plan.files)),
            ("folders", J::from(plan.folders)),
            ("bytes", J::from(plan.bytes)),
            ("on_disk_bytes", J::from(plan.alloc)),
            ("needs_bytes", J::from(plan.need)),
            ("free_bytes", J::from(plan.free)),
            ("free_after_bytes", after.map_or(J::Null, |a| J::Int(a.clamp(i64::MIN as i128, i64::MAX as i128) as i64))),
            ("from_drive", drive(&plan.from_root)),
            ("to_drive", drive(&plan.to_root)),
            ("to_file_system", drive(&plan.to_fs)),
            ("warnings", rows(&plan.warnings, "warning", warning_word)),
            ("refusals", rows(&plan.refusals, "state", refusal_word)),
            ("other_move", J::from(plan.other_move.as_ref().map(|r| r.id.clone()))),
        ],
    )))
}

/// The plan of `id`, read ONCE (capped), its bytes hashed against the id, that same buffer parsed;
/// not applied yet, not too old.
#[allow(clippy::result_large_err)] // core's Failure, handed straight on
fn read_move_plan(plans: &guard::OwnFolder, id: &str) -> Result<MovePlanFile, Failure> {
    let gone = || Failure::new("not_found", "There is no plan with that id: it was never made, or it is more than 30 days old.").with_value(std::ffi::OsStr::new(id));
    let body = match plans.read_capped(&format!("{id}.json"), MOVE_PLAN_CAP) {
        Ok(b) => b,
        Err(ReadRefusal::Missing) => return Err(gone()),
        Err(r) => return Err(Failure::refused("The plan could not be read from VibeSpace's own folder, so nothing was moved.", r.word())),
    };
    if plan_id_for(&id[..21], &body).as_deref() != Some(id) {
        return Err(Failure::refused("That plan file is not the one this id names (it was changed after it was made), so nothing was moved.", "not_a_plan"));
    }
    let plan = match serde_json::from_slice::<MovePlanFile>(&body) {
        Ok(p) if p.format == 1 && p.base == id[..21] && (p.kind == "move" || p.kind == "move_back") => p,
        _ => return Err(Failure::refused("That plan file is not one VibeSpace wrote, so nothing was moved.", "not_a_plan")),
    };
    if plan_time(id).is_none_or(|ms| now_ms().saturating_sub(ms) > MOVE_PLAN_HOURS * 3_600_000) {
        return Err(Failure::refused("That plan is more than 24 hours old: make a new one, so nothing was moved.", "expired"));
    }
    if plans.list(100_000).is_ok_and(|l| l.entries.iter().any(|e| e.name == std::ffi::OsString::from(format!("{id}.applied")))) {
        return Err(Failure::refused("That plan was applied already; a plan is applied once.", "applied"));
    }
    Ok(plan)
}

/// A difference between a plan and the world now, said in `detail` (`changed`, nothing done).
fn changed(what: &str) -> Failure {
    Failure::new("changed", "The folder, the destination or the move's journal is not what the plan saw, so nothing was done (error.detail says which).").with_state("changed").with_detail(what)
}

/// `apply <plan id>`: the plan read once and bound; the plan made again by the window's engine
/// from the plan's paths (judged with no server known, walked, held) and compared with what the
/// plan saw; marked applied; then the window's move or move back on that very plan.
fn apply_move(id: &str, s: &Services, b: &Brakes, tell: &(dyn Fn(&crate::relocate::run::Progress) + Sync), learned: &(dyn Fn(&str) + Sync)) -> Outcome<Res> {
    let plans = match move_plans(s, false) {
        Ok(p) => p,
        Err(f) => return Outcome::fail(f.with_value(std::ffi::OsStr::new(id))),
    };
    let plan = match read_move_plan(&plans, id) {
        Ok(p) => p,
        Err(f) => return Outcome::fail(f),
    };
    let (env, _journal) = match move_env(s, true) {
        Ok(x) => x,
        Err(f) => return Outcome::fail(f),
    };
    let mark = || plans.write(&format!("{id}.applied"), format!("{{\"at\": {}}}", now_ms()).as_bytes(), false);
    let marked = |r: Result<(), AtError>| -> Option<Outcome<Res>> {
        match r {
            Ok(()) => None,
            Err(AtError::Exists) => Some(Outcome::fail(Failure::refused("That plan was applied already; a plan is applied once.", "applied"))),
            Err(e) => Some(Outcome::fail(Failure::refused("The plan could not be marked applied in VibeSpace's own folder, so nothing was moved.", e.word()))),
        }
    };
    let progress = |p: crate::relocate::run::Progress| {
        b.heard(&p);
        tell(&p);
    };
    // The counts are what the engine found at apply (the window moves what is there at the click).
    let answer = |kind: &'static str, move_id: Option<String>, outcome: &'static str, (files, bytes): (u64, u64), notes: Vec<String>, error: Option<Failure>| {
        use crate::format::count;
        use core::J;
        let summary = match outcome {
            "moved" => format!("Moved {} ({} files) to the other drive: its old path is now a link to it.", crate::format::bytes(bytes), count(files)),
            "moved_back" => format!("Moved {} ({} files) back to its old place: the link is gone and the copy removed.", crate::format::bytes(bytes), count(files)),
            "unfinished" => "The move began and did not finish: its journal keeps it, and finish completes it.".to_string(),
            "not_moved_back" => "Nothing was moved back; it is still moved (error says why).".to_string(),
            _ => "Nothing was moved (error says why).".to_string(),
        };
        let summary = if notes.is_empty() { summary } else { format!("{summary} {} (see notes).", crate::format::plural(notes.len() as u64, "note", "notes")) };
        let res = Res::J(J::result(
            summary,
            vec![
                ("plan_id", J::from(id)),
                ("kind", J::from(kind)),
                ("move_id", J::from(move_id)),
                ("outcome", J::from(outcome)),
                ("folder", path_j(&plan.folder)),
                ("to", path_j(&plan.to)),
                ("files", J::from(files)),
                ("bytes", J::from(bytes)),
                ("notes", J::Arr(notes.into_iter().map(J::Str).collect())),
            ],
        ));
        Outcome { result: Some(res), error }
    };
    if plan.kind == "move_back" {
        let Some(move_id) = plan.move_id.clone().filter(|m| is_move_id(m)) else { return Outcome::fail(Failure::refused("That plan file is not one VibeSpace wrote, so nothing was moved.", "not_a_plan")) };
        let rec = match record_of(s, &move_id) {
            Ok(r) => r,
            Err(_) => return Outcome::fail(changed("the move's record is no longer in the journal")),
        };
        if record_hash(&rec) != plan.record || rec.phase != Phase::Done {
            return Outcome::fail(changed("the move's record in the journal changed since the plan"));
        }
        let holds = match hold_record(&rec) {
            Ok(h) => h,
            Err(f) => return Outcome::fail(f),
        };
        let fs = Confined { inner: &*s.relocate_fs, holds: &holds, link: None, broken: Default::default(), seen: &|_| {}, grab: Grab::default() };
        let stop = || b.stop.load(std::sync::atomic::Ordering::Relaxed);
        let now = crate::relocate::plan_back(&fs, &env, &rec, &stop);
        if let Some(r) = now.refusals.first() {
            return Outcome::fail(failed_failure(b.why().filter(|_| refusal_word(r) == "time_limit").unwrap_or_else(|| refusal_word(r)), false, r.clone()));
        }
        if !now.from_ident.same(&plan.ident) {
            return Outcome::fail(changed("the copy is not the one the plan saw (its identity)"));
        }
        let Some(name) = rec.target().file_name().map(std::ffi::OsStr::to_os_string) else { return Outcome::fail(changed("the copy has no name")) };
        *fs.grab.want.lock().unwrap_or_else(|e| e.into_inner()) = Some((1, name, plan.ident.clone()));
        let (files, bytes) = (now.files, now.bytes);
        if let Some(o) = marked(mark()) {
            return o;
        }
        return match crate::relocate::run::move_back_bound(&fs, &env, &rec, &b.stop, &b.check, &progress) {
            Ok(notes) => answer("move_back", Some(move_id), "moved_back", (files, bytes), notes, None),
            Err(f) => {
                let word = b.why().filter(|_| failed_word(&f.why) == "stopped").unwrap_or_else(|| failed_word(&f.why));
                answer("move_back", Some(move_id), if f.kept { "unfinished" } else { "not_moved_back" }, (files, bytes), Vec::new(), Some(failed_failure(word, f.kept, f.why)))
            }
        };
    }
    // A move: the plan's paths judged with no server known, held, and named as before.
    let refused = |p: &Path, w: &'static str| Outcome::fail(Failure::refused(HELD_REFUSED, w).with_path(p));
    let Some(into) = plan.into.clone() else { return Outcome::fail(Failure::refused("That plan file is not one VibeSpace wrote, so nothing was moved.", "not_a_plan")) };
    let src = match guard::check_path(&plan.folder, Path::new(""), &guard::NoPlaces) {
        Ok(c) => c,
        Err(r) => return refused(&plan.folder, r.word()),
    };
    let dst = match guard::check_path(&into, Path::new(""), &guard::NoPlaces) {
        Ok(c) => c,
        Err(r) => return refused(&into, r.word()),
    };
    let (Some(parent), Some(name)) = (src.parent(), src.as_path().file_name().map(std::ffi::OsStr::to_os_string)) else { return refused(&plan.folder, "drive") };
    let hp = match hold_folder(&parent) {
        Ok(h) => h,
        Err(w) => return refused(&plan.folder, w),
    };
    let hd = match hold_folder(&dst) {
        Ok(h) => h,
        Err(w) => return refused(&into, w),
    };
    let stored = match stored_name(&hp, &name) {
        Ok(n) => n,
        Err(w) => return refused(&plan.folder, w),
    };
    let (source, dest) = (hp.root.join(&stored), hd.root.clone());
    if !crate::relocate::same_path(&source, &plan.folder) || !crate::relocate::same_path(&dest, &into) {
        return Outcome::fail(changed("the folder or the destination is not reached where the plan reached it"));
    }
    let holds = [hp, hd];
    // The move's id, once its journal is made (a background run's file names it at once).
    let move_id: Mutex<Option<String>> = Mutex::new(None);
    let local = s.local_data.clone();
    let parts = s.moves_parts.clone();
    let folder = plan.folder.clone();
    let seen = |at: &str| {
        // Read through the held journal folder by handle (`read_moves`), as every record is.
        if at == "journaled"
            && let Ok((records, _)) = read_moves(&local, &parts)
            && let Some(r) = records.iter().find(|r| r.phase == Phase::Copying && crate::relocate::same_path(&r.source(), &folder))
        {
            learned(&r.id);
            if let Ok(mut m) = move_id.lock() {
                *m = Some(r.id.clone());
            }
        }
    };
    let fs = Confined { inner: &*s.relocate_fs, holds: &holds, link: Some((source.clone(), plan.to.clone())), broken: Default::default(), seen: &seen, grab: Grab::default() };
    let stop = || b.stop.load(std::sync::atomic::Ordering::Relaxed);
    let now = crate::relocate::plan(&fs, &env, &crate::relocate::Request { source, dest: dest.clone() }, &stop);
    if let Some(r) = now.refusals.first() {
        return Outcome::fail(failed_failure(b.why().filter(|_| refusal_word(r) == "time_limit").unwrap_or_else(|| refusal_word(r)), false, r.clone()));
    }
    let into_now = crate::relocate::fs::Fs::item(&fs, &dest, true).ok().map(|i| i.ident);
    let same_into = matches!((&into_now, &plan.into_ident), (Some(a), Some(b)) if a.same(b));
    let differs = if !now.from_ident.same(&plan.ident) {
        Some("the folder is not the one the plan saw (its identity)")
    } else if !same_into {
        Some("the destination is not the folder the plan saw (its identity)")
    } else if !crate::relocate::same_path(&now.to, &plan.to) || !crate::relocate::same_path(&now.to_real, &plan.to_real) {
        Some("the copy would not go where the plan said")
    } else if now.to_fs != plan.to_fs || now.to_root != plan.to_root {
        Some("the destination's drive is not the one the plan saw")
    } else {
        None
    };
    if let Some(d) = differs {
        return Outcome::fail(changed(d));
    }
    *fs.grab.want.lock().unwrap_or_else(|e| e.into_inner()) = Some((0, stored.clone(), plan.ident.clone()));
    let (files, bytes) = (now.files, now.bytes);
    if let Some(o) = marked(mark()) {
        return o;
    }
    let r = crate::relocate::run::move_planned(&fs, &env, now, &b.stop, &b.check, &progress);
    let learned_id = move_id.lock().ok().and_then(|m| m.clone());
    match r {
        Ok(m) if m.record.phase == Phase::Done => answer("move", Some(m.record.id), "moved", (files, bytes), m.notes, None),
        Ok(m) => {
            let detail = m.notes.join("; ");
            answer("move", Some(m.record.id), "unfinished", (files, bytes), m.notes, Some(failed_failure("unfinished", true, detail)))
        }
        Err(f) => {
            let word = b.why().filter(|_| failed_word(&f.why) == "stopped").unwrap_or_else(|| failed_word(&f.why));
            let id = if f.kept { learned_id } else { None };
            answer("move", id, if f.kept { "unfinished" } else { "not_moved" }, (files, bytes), Vec::new(), Some(failed_failure(word, f.kept, f.why)))
        }
    }
}

/// `finish <move id>`: the window's Finish or Put it back (`run::recover_with`) on the journal as it
/// is now, the folders of the original and the copy held.
fn finish_move(id: &str, s: &Services, b: &Brakes, tell: &(dyn Fn(&crate::relocate::run::Progress) + Sync)) -> Outcome<Res> {
    use core::J;
    let (env, _journal) = match move_env(s, false) {
        Ok(x) => x,
        Err(f) => return Outcome::fail(f),
    };
    let rec = match record_of(s, id) {
        Ok(r) => r,
        Err(f) => return Outcome::fail(f),
    };
    let Some(fix) = crate::relocate::run::fix_of(&rec) else {
        return Outcome::fail(Failure::refused("That move finished: there is nothing to finish (plan move-back moves it back).", "moved"));
    };
    let action = if fix == crate::relocate::run::Fix::Finish { "finish" } else { "put_back" };
    let back = matches!(rec.phase, Phase::BackCopying | Phase::BackAside | Phase::BackSwapped);
    let holds = match hold_record(&rec) {
        Ok(h) => h,
        Err(f) => return Outcome::fail(f),
    };
    let fs = Confined { inner: &*s.relocate_fs, holds: &holds, link: Some((rec.source(), rec.target())), broken: Default::default(), seen: &|_| {}, grab: Grab::default() };
    let progress = |p: crate::relocate::run::Progress| {
        b.heard(&p);
        tell(&p);
    };
    let r = crate::relocate::run::recover_parts(&fs, &env, &rec, &b.check, &progress);
    let mut sides = J::Arr(Vec::new());
    use crate::relocate::run::Recovered;
    let (outcome, error) = match &r {
        Ok((Recovered::Nothing, _)) => ("nothing_to_do", None),
        Ok((Recovered::PutBack | Recovered::BackPutBack, _)) => ("put_back", None),
        Ok(_) => ("finished", None),
        Err(e) if e == crate::relocate::run::BUSY => ("stuck", Some(failed_failure("busy", false, e.clone()))),
        Err(e) if e.starts_with(crate::relocate::run::STOPPED) => ("stuck", Some(Failure::new("stopped", "The check of the copy against the original was stopped: both are kept, and so is the journal.").with_state(b.why().unwrap_or("stopped")).with_detail(e.clone()))),
        Err(e) if e.starts_with("Nothing was done, and its journal is kept") => ("stuck", Some(Failure::refused("The move's journal names a place VibeSpace never moves, so nothing was done.", "journal_place").with_detail(e.clone()))),
        Err(e) => {
            if let Ok(now) = record_of(s, id) {
                sides = sides_j(&fs, &now);
            }
            let message = if back {
                "The move back cannot go on now (error.detail says why; sides says where everything is). The folder is still moved; finish can be asked again once what error.detail names is put right. Its record is what Move back works from: it is never one to forget."
            } else {
                "The move cannot go on now (error.detail says why; sides says where everything is). finish can be asked again once what error.detail names is put right; forget drops VibeSpace's record of it, as the window's Forget this record."
            };
            ("stuck", Some(Failure::refused(message, "stuck").with_detail(e.clone())))
        }
    };
    // Where the original is when it could not go on: back in its place (a put back that kept the
    // copy) is said as it is.
    let original_back = outcome == "stuck" && !back && crate::relocate::fs::Fs::item(&fs, &rec.source(), false).is_ok_and(|i| i.tag.is_none() && i.ident.same(&rec.source_ident));
    let summary = match (outcome, &r) {
        ("finished", _) => "Finished: the folder's old path leads to the copy on the other drive.".to_string(),
        ("put_back", Ok((Recovered::BackPutBack, _))) => "Put back: the move back did not happen; the folder is still moved (its old path leads to the copy).".to_string(),
        ("put_back", _) => "Put back: the move did not happen; everything is where it was.".to_string(),
        ("nothing_to_do", _) => "Nothing to do: the move was finished meanwhile.".to_string(),
        _ if original_back && rec.phase == Phase::Copying => "The original never left its place; its copy on the other drive was kept, so the move stays open (error says why).".to_string(),
        _ if original_back => "The original is back in its place; its copy on the other drive was kept, so the move stays open (error says why).".to_string(),
        _ if back => "The move back could not go on now; the folder is still moved (error says why).".to_string(),
        _ => "The move could not be finished or put back now (error says why).".to_string(),
    };
    let notes: Vec<J> = match &r {
        Ok((_, n)) => n.iter().map(|x| J::from(x.as_str())).collect(),
        Err(_) => Vec::new(),
    };
    let res = Res::J(J::result(
        summary,
        vec![
            ("move_id", J::from(id)),
            ("action", J::from(action)),
            ("outcome", J::from(outcome)),
            ("folder", path_j(&rec.source())),
            ("to", path_j(&rec.target())),
            ("sides", sides),
            ("notes", J::Arr(notes)),
        ],
    ));
    Outcome { result: Some(res), error }
}

/// `forget <move id>`: the window's Forget this record (`run::forget`): only the journal file goes.
fn forget_move(id: &str, s: &Services, deadline: Instant) -> Outcome<Res> {
    use core::J;
    let (env, _journal) = match move_env(s, false) {
        Ok(x) => x,
        Err(f) => return Outcome::fail(f),
    };
    let rec = match record_of(s, id) {
        Ok(r) => r,
        Err(f) => return Outcome::fail(f),
    };
    if rec.phase == Phase::Done {
        return Outcome::fail(Failure::refused("That move finished: its record is what Move back works from, and it is never forgotten.", "moved"));
    }
    // Where each side is, looked at only where its folder is on this PC (nothing is contacted).
    let on_pc = [rec.source(), rec.target()].iter().all(|p| p.parent().is_some_and(guard::on_this_pc));
    let sides = if on_pc { sides_j(&*s.relocate_fs, &rec) } else { J::Arr(Vec::new()) };
    // Whether the copy holds anything the original lacks: then, once the record goes, nothing in
    // VibeSpace points to the only place of it (said, not refused: the window's Forget lets it).
    // The read stops at the command's `--max`: past it the answer is not known (null) and the
    // record is forgotten anyway, as asked.
    use crate::relocate::run::CopyMore;
    let more = if on_pc { crate::relocate::run::copy_holds_more(&*s.relocate_fs, &rec, &|| Instant::now() >= deadline) } else { CopyMore::NoCopy };
    let only = match more {
        CopyMore::Holds(b) => Some(b),
        CopyMore::NoCopy | CopyMore::Stopped => None,
    };
    let (outcome, error) = match crate::relocate::run::forget(&env, &rec) {
        Ok(t) if t.starts_with("Nothing to forget") => ("nothing_to_do", None),
        Ok(_) => ("forgotten", None),
        Err(e) if e == crate::relocate::run::BUSY => ("stuck", Some(failed_failure("busy", false, e))),
        Err(e) => ("stuck", Some(Failure::refused("VibeSpace's record of the move could not be forgotten (error.detail says why).", "changed").with_detail(e))),
    };
    let mut summary = match outcome {
        "forgotten" => "Forgot VibeSpace's record of the move: nothing on the disk was changed.",
        "nothing_to_do" => "Nothing to forget: the move was finished meanwhile.",
        _ => "The record was not forgotten (error says why).",
    }
    .to_string();
    if only == Some(true) && outcome == "forgotten" {
        summary.push_str(" The copy holds files the original does not (or that could not be told): it stays where it is, and is the only place of them.");
    }
    if more == CopyMore::Stopped {
        summary.push_str(" The copy was not read to its end within --max, so whether it holds files the original does not is not known (copy_holds_more null); it stays where it is.");
    }
    let res = Res::J(J::result(summary, vec![("move_id", J::from(id)), ("outcome", J::from(outcome)), ("folder", path_j(&rec.source())), ("to", path_j(&rec.target())), ("copy_holds_more", J::from(only)), ("sides", sides)]));
    Outcome { result: Some(res), error }
}

// ---------- background runs: start apply|finish, status, stop, runs ----------

/// The app's local data folder, set once by `run` (the hooks get no services).
static LOCAL_DATA: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
static PANIC_DOC: Mutex<Option<Vec<u8>>> = Mutex::new(None);

/// The run module's view of VibeSpace: its word, its runs folder, four live runs at most (a move's
/// own lock keeps two off one move), a read cap above its biggest run file, one state of its own
/// (`interrupted`: a run whose copy died), and whether the token is elevated (or cannot tell).
fn runs_config(local_data: &Path) -> crate::cli_runs::Config {
    let mut c = crate::cli_runs::Config::new(APP.name, local_data.join("runs"), CHILD);
    c.cap = 4;
    c.read_cap = RUN_FILE_CAP;
    c.states = &["interrupted"];
    c.elevated = guard::elevation() != Some(false);
    c
}

/// Error codes a rebuilt run file may carry.
const RUN_ERRORS: [&str; 8] = ["partial", "refused", "changed", "stopped", "busy", "not_found", "io", "internal"];

/// What a background run's file says: written by the copy (`run_doc`), rebuilt from typed,
/// re-validated fields by `status` and `runs` (`rebuild_run`), never reprinted.
#[derive(Clone, Debug, PartialEq)]
struct RunNow {
    id: String,
    pid: Option<u32>,
    pid_started: Option<i64>,
    /// apply or finish.
    command: &'static str,
    plan: Option<String>,
    move_id: Option<String>,
    state: &'static str,
    /// waiting, copying, checking, finishing, or ended.
    stage: &'static str,
    copied: u64,
    checked: u64,
    total: u64,
    /// The check of the copy against the original: files done, files, bytes done, bytes.
    check: Option<(u64, u64, u64, u64)>,
    outcome: Option<&'static str>,
    error: Option<(&'static str, Option<&'static str>)>,
    ended: bool,
}

const STAGES: [&str; 5] = ["waiting", "copying", "checking", "finishing", "ended"];

impl RunNow {
    fn new(id: &str, command: &'static str, plan: Option<String>, move_id: Option<String>, state: &'static str) -> RunNow {
        RunNow { id: id.into(), pid: None, pid_started: None, command, plan, move_id, state, stage: "waiting", copied: 0, checked: 0, total: 0, check: None, outcome: None, error: None, ended: false }
    }

    /// The engine's progress into the run's fields: numbers only (no file name in a run file).
    fn hear(&mut self, p: &crate::relocate::run::Progress) {
        self.stage = if p.against.is_some() {
            "checking"
        } else if p.finishing || p.removing {
            "finishing"
        } else {
            "copying"
        };
        (self.copied, self.checked, self.total, self.check) = (p.copied, p.checked, p.total, p.against);
    }
}

fn run_error_message(code: &str) -> &'static str {
    match code {
        "partial" => "The move began and did not finish; its journal keeps it, and finish completes it.",
        "refused" => "The run was refused (error.state says why).",
        "changed" => "Something the move depends on is not what the plan saw, so nothing was done or it was put back.",
        "stopped" => "The run was stopped.",
        "busy" => "The window or another command was working on that move.",
        "not_found" => "The plan or the move was not found.",
        "internal" => INTERNAL,
        _ => "The run did not finish.",
    }
}

/// A run's summary, from its numbers only: a run that stopped, was settled or failed says so first.
fn run_summary(r: &RunNow) -> String {
    use crate::format::{bytes, count};
    let what = if r.command == "finish" { "finish" } else { "move" };
    match r.state {
        "waiting" => format!("The background {what} is starting."),
        "running" => match (r.stage, r.check) {
            ("checking", Some((done, files, at, all))) => format!("The background {what} is checking the copy against the original: {} of {} files, {} of {}.", count(done), count(files), bytes(at), bytes(all)),
            ("finishing", _) => format!("The background {what} is finishing (this part cannot be stopped)."),
            ("copying", _) => format!("The background {what} is copying: {} copied and {} checked of {}.", bytes(r.copied), bytes(r.checked), bytes(r.total)),
            _ => format!("The background {what} is going on."),
        },
        "done" => match r.outcome {
            Some("moved") => "The background move is done: the folder is on the other drive and its old path leads there.".into(),
            Some("moved_back") => "The background move back is done: the folder is in its old place again.".into(),
            Some("finished") => "The background finish is done: the folder's old path leads to the copy.".into(),
            Some("put_back") => "The background finish put the move back: everything is where it was.".into(),
            _ => format!("The background {what} is done."),
        },
        "stopped" => match r.outcome {
            Some("not_moved" | "not_moved_back") => format!("The background {what} was stopped before anything changed for good."),
            _ => format!("The background {what} was stopped; the journal keeps the move (finish carries on)."),
        },
        "interrupted" => format!("The background {what} ended from outside; moves shows whether its move finished, and finish completes one that did not."),
        _ => match r.outcome {
            Some("unfinished") => format!("The background {what} failed with its move unfinished; the journal keeps it, and finish completes it."),
            _ => format!("The background {what} failed; error says why."),
        },
    }
}

fn run_doc(r: &RunNow) -> Vec<u8> {
    use core::J;
    let check = r.check.map_or(J::Null, |(d, f, a, b)| J::obj(vec![("files_done", J::from(d)), ("files", J::from(f)), ("bytes_done", J::from(a)), ("bytes", J::from(b))]));
    let result = J::result(
        run_summary(r),
        vec![
            ("state", J::from(r.state)),
            ("run", J::obj(vec![("id", J::from(r.id.as_str())), ("pid", J::from(r.pid)), ("pid_started", r.pid_started.map_or(J::Null, J::Int)), ("command", J::from(r.command)), ("plan", J::from(r.plan.clone())), ("move_id", J::from(r.move_id.clone()))])),
            ("progress", J::obj(vec![("stage", J::from(r.stage)), ("copied_bytes", J::from(r.copied)), ("checked_bytes", J::from(r.checked)), ("total_bytes", J::from(r.total)), ("check", check)])),
            ("outcome", J::from(r.outcome)),
        ],
    );
    let error = r.error.map(|(code, state)| Failure { state, ..Failure::new(code, run_error_message(code)) });
    core::render(&APP, guard::elevation(), Some("start"), Some(&result), error.as_ref()).into_bytes()
}

fn rebuild_run(v: &Value, cfg: &crate::cli_runs::Config) -> Option<RunNow> {
    let r = v.get("result")?;
    let state = cfg.state(r.get("state")?.as_str()?)?.word();
    let run = r.get("run")?;
    let id = run.get("id")?.as_str().filter(|s| crate::cli_runs::is_id(s))?.to_string();
    let pid = run.get("pid").and_then(Value::as_u64).and_then(|p| u32::try_from(p).ok());
    let pid_started = run.get("pid_started").and_then(Value::as_i64);
    let command = ["apply", "finish"].into_iter().find(|c| run.get("command").and_then(Value::as_str) == Some(*c))?;
    let plan = match run.get("plan") {
        None | Some(Value::Null) => None,
        Some(p) => Some(p.as_str().filter(|s| is_plan_id(s))?.to_string()),
    };
    let move_id = match run.get("move_id") {
        None | Some(Value::Null) => None,
        Some(m) => Some(m.as_str().filter(|s| is_move_id(s))?.to_string()),
    };
    let p = r.get("progress")?;
    let n = |k: &str| p.get(k).and_then(Value::as_u64);
    let stage = STAGES.into_iter().find(|w| p.get("stage").and_then(Value::as_str) == Some(*w))?;
    let check = match p.get("check") {
        None | Some(Value::Null) => None,
        Some(c) => {
            let g = |k: &str| c.get(k).and_then(Value::as_u64);
            Some((g("files_done")?, g("files")?, g("bytes_done")?, g("bytes")?))
        }
    };
    if p.get("current").is_some() {
        return None;
    }
    let outcome = match r.get("outcome") {
        None | Some(Value::Null) => None,
        Some(o) => Some(MOVE_OUTCOMES.iter().copied().find(|w| o.as_str() == Some(*w))?),
    };
    let error = match v.get("error") {
        None => None,
        Some(e) => {
            let code = RUN_ERRORS.into_iter().find(|c| e.get("code").and_then(Value::as_str) == Some(*c))?;
            let state = e.get("state").and_then(Value::as_str).filter(|s| crate::cli_runs::word_ok(s)).and_then(|s| core::declared_state(&APP, s));
            Some((code, state))
        }
    };
    Some(RunNow { id, pid, pid_started, command, plan, move_id, state, stage, copied: n("copied_bytes")?, checked: n("checked_bytes")?, total: n("total_bytes")?, check, outcome, error, ended: false })
}

/// VibeSpace's sentence for a refusal of the run module, by its state word (the module's own
/// sentence stands for a word not listed here).
fn run_refusal_message(state: &str) -> Option<&'static str> {
    Some(match state {
        "cap" => "As many background runs as VibeSpace allows are going on already (error.items names them).",
        "running" => "That background run is still going on.",
        "gone" => "That background run's process has ended without finishing its run file.",
        "not_run_file" => "That is not a VibeSpace run file.",
        "link" => "VibeSpace's runs folder leads elsewhere through a link, which background runs never follow.",
        "not_prepared" => "The background run takes over only a run file that start prepared.",
        "slot_broken" => "A slot file in VibeSpace's runs folder is not one it made, so nothing was started.",
        "lock_broken" => "The background run's lock file is not one VibeSpace made, so nothing was done.",
        "not_begun" => "The background run did not begin in time.",
        "ended_at_start" => "The background run ended before it began.",
        "place_refused" => "The background run's file may not go there, so nothing was started.",
        "live_run" => "That run file belongs to a background run that is still going on.",
        _ => return None,
    })
}

/// What the run module needs from VibeSpace: its error (core's `Failure`), core's input reader for
/// a run file, the output rule for the file a copy writes, waits, the copy itself.
struct RunHost<'a, 'c> {
    s: &'a Services,
    call: &'a Call<'c>,
}

impl crate::cli_runs::Host for RunHost<'_, '_> {
    type Err = Failure;
    fn refuse(&self, r: crate::cli_runs::Refusal) -> Failure {
        let message = r.state.as_deref().and_then(run_refusal_message).unwrap_or(r.message);
        let mut f = Failure::new(r.code, message);
        f.state = r.state.as_deref().and_then(|s| core::declared_state(&APP, s));
        if let Some(p) = r.path {
            f = f.with_path(&p);
        }
        f.items = r.items.into_iter().map(core::J::from).collect();
        f.detail = r.detail;
        f
    }
    fn read(&self, path: &Path, cap: u64, _what: &'static str) -> Result<Vec<u8>, Failure> {
        self.call.read_input("run", path.as_os_str(), cap)
    }
    fn check_output(&self, path: &Path) -> Result<(), Failure> {
        let cfg = runs_config(&self.s.local_data);
        let in_runs = path.parent() == Some(cfg.dir.as_path()) && path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".json")).is_some_and(crate::cli_runs::is_id);
        if in_runs {
            return Ok(());
        }
        let refuse = |r: Refusal| Failure::refused("The background run's file may not go there.", r.word()).with_path(path);
        let c = guard::check_path(path, &self.call.world.cwd, self.s).map_err(refuse)?;
        guard::check_output(&c, &[".json"], true, &self.call.world.protected, &*self.s.probe).map_err(refuse)
    }
    fn pause(&self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }
    fn spawn(&self, args: &[OsString], dir: &Path) -> Result<crate::cli_runs::Process, String> {
        (self.s.spawn)(args, dir)
    }
    fn alive(&self, pid: u32, started: Option<i64>) -> bool {
        (self.s.alive)(pid, started)
    }
}

/// The panic hook's last step (`App.on_panic`): a background run's file says failed, never running
/// for ever.
fn panic_marks_run(_at: Option<&str>) {
    if crate::cli_runs::live().is_some()
        && let Some(doc) = PANIC_DOC.lock().ok().and_then(|g| g.clone())
    {
        crate::cli_runs::panic_mark(&doc);
    }
}

/// Core refused the background copy's line before its body ran (`App.on_refused`): the `start`
/// waiting for it hears so.
fn copy_refused(args: &[OsString], f: &Failure, _doc: &str) {
    let Some(local) = LOCAL_DATA.get() else { return };
    let Some(c) = args.get(1..).and_then(crate::cli_runs::child) else { return };
    let mut r = crate::cli_runs::Refusal::new(f.code, "The background run did not begin.");
    if let Some(s) = f.state {
        r = r.state(s);
    }
    crate::cli_runs::refuse_start(&runs_config(local), &c.id, &r);
}

fn run_save(file: &Path, r: &RunNow) {
    let _ = crate::cli_runs::save(file, &run_doc(r));
    let failed = RunNow { state: "failed", stage: "ended", error: Some(("internal", None)), ..r.clone() };
    if let Ok(mut g) = PANIC_DOC.lock() {
        *g = Some(run_doc(&failed));
    }
}

/// The local time now as `YYYYMMDD-HHMMSS` (a run id's start).
fn stamp_now() -> String {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: plain data, filled by the call.
    let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    // SAFETY: an out-pointer to a SYSTEMTIME.
    unsafe { GetLocalTime(&mut t) };
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

fn lock_run(m: &Mutex<RunNow>) -> std::sync::MutexGuard<'_, RunNow> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a background copy will do, checked as apply or finish checks it before anything changes
/// (the copy asks again): its command, plan and move.
#[allow(clippy::result_large_err)] // core's Failure, handed straight on
fn background_of(m: &MoveLine, s: &Services) -> Result<(&'static str, Option<String>, Option<String>), Failure> {
    match m {
        MoveLine::Apply { plan, .. } => {
            let plans = move_plans(s, false).map_err(|f| f.with_value(std::ffi::OsStr::new(plan)))?;
            let p = read_move_plan(&plans, plan)?;
            Ok(("apply", Some(plan.clone()), p.move_id))
        }
        MoveLine::Finish { id, .. } => {
            let rec = record_of(s, id)?;
            if crate::relocate::run::fix_of(&rec).is_none() {
                return Err(Failure::refused("That move finished: there is nothing to finish (plan move-back moves it back).", "moved"));
            }
            Ok(("finish", None, Some(id.clone())))
        }
        _ => Err(Failure::new("internal", INTERNAL)),
    }
}

/// `start apply <plan id>` / `start finish <move id>`: checked as the command checks it, then a
/// detached copy started (`cli_runs::start`) with the command's own line. Answers at once.
fn start_move(m: &MoveLine, call: &Call, s: &Services) -> Outcome<Res> {
    use core::J;
    let (command, plan, move_id) = match background_of(m, s) {
        Ok(x) => x,
        Err(f) => return Outcome::fail(f),
    };
    if let Err(f) = make_data_root(s) {
        return Outcome::fail(f);
    }
    let cfg = runs_config(&s.local_data);
    let host = RunHost { s, call };
    let place = call.file("--out").map(|f| f.path.as_path().to_path_buf());
    let first = |id: &str, _: &Path| run_doc(&RunNow::new(id, command, plan.clone(), move_id.clone(), "waiting"));
    let line = core::command_line(call.parsed(), &call.world.cwd);
    let args = |_: &str, _: &Path| line.clone();
    match crate::cli_runs::start(&cfg, &host, crate::cli_runs::Detach { place: place.as_deref().map(|f| (f, call.overwrite)), stamp: stamp_now(), first: &first, args: &args }) {
        Ok(st) => {
            let run = J::obj(vec![
                ("id", J::from(st.id.as_str())),
                ("file", path_j(&st.file)),
                ("pid", J::from(st.pid)),
                ("pid_started", st.pid_started.map_or(J::Null, J::Int)),
                ("command", J::from(command)),
                ("plan", J::from(plan.clone())),
                ("move_id", J::from(move_id.clone())),
            ]);
            Outcome::ok(Res::J(J::result(format!("A background {command} has started as run {}.", st.id), vec![("run", run)])))
        }
        Err(f) => Outcome::fail(f),
    }
}

/// The background copy: `_detached <id> <file> apply <plan id> ...` or `... finish <move id> ...`.
/// It takes over only the file `start` prepared, holds a slot and the run's lock, then runs the
/// command with progress in its run file and the brakes worked by stop requests: a stop cancels the
/// move while files are copied, stops the check while it can be stopped, and otherwise waits for
/// the next point one is (past the last one the move finishes). Its stdout is nobody's: the run
/// file is its answer.
fn detached(m: &MoveLine, call: &Call, s: &Services) -> Outcome<Res> {
    let p = call.parsed();
    let bad = || Outcome::fail(core::usage(&APP, None, "The background run was started with arguments it cannot read.", None).into());
    let Some(id) = p.via_args.first().and_then(|a| a.to_str()).filter(|a| crate::cli_runs::is_id(a)).map(String::from) else { return bad() };
    let Some(file) = p.via_args.get(1).map(PathBuf::from) else { return bad() };
    let cfg = runs_config(&s.local_data);
    let c = crate::cli_runs::Child { id: id.clone(), file: file.clone(), command: p.name().to_string(), rest: p.args.clone() };
    let (command, plan, move_id) = match background_of(m, s) {
        Ok(x) => x,
        Err(f) => {
            let mut r = crate::cli_runs::Refusal::new(f.code, "The background run did not begin.");
            if let Some(st) = f.state {
                r = r.state(st);
            }
            crate::cli_runs::refuse_start(&cfg, &id, &r);
            return Outcome::fail(f);
        }
    };
    let host = RunHost { s, call };
    let taken = match crate::cli_runs::take_over(&cfg, &host, &c, false) {
        Ok(t) => t,
        Err(f) => return Outcome::fail(f),
    };
    let mut first = RunNow::new(&id, command, plan, move_id, "running");
    // SAFETY: a plain query of this process's id.
    first.pid = Some(unsafe { windows_sys::Win32::System::Threading::GetCurrentProcessId() });
    first.pid_started = crate::cli_runs::own_start();
    let now = Arc::new(Mutex::new(first));
    run_save(&file, &lock_run(&now));
    let max = match m {
        MoveLine::Apply { max, .. } | MoveLine::Finish { max, .. } => *max,
        _ => MOVE_BACKGROUND_MAX,
    };
    let brakes = Brakes::new(Instant::now() + max, command == "apply", Some(RunWatch { cfg: cfg.clone(), id: id.clone(), file: file.clone(), now: now.clone() }));
    let tell = |pr: &crate::relocate::run::Progress| lock_run(&now).hear(pr);
    let learned = |mid: &str| lock_run(&now).move_id = Some(mid.to_string());
    let out = match m {
        MoveLine::Apply { plan, .. } => apply_move(plan, s, &brakes, &tell, &learned),
        MoveLine::Finish { id: mid, .. } => finish_move(mid, s, &brakes, &tell),
        _ => Outcome::fail(Failure::new("internal", INTERNAL)),
    };
    let asked = brakes.why() == Some("stopped");
    drop(brakes);
    let result = out.result.as_ref().map(|r| serde_json::to_value(r).unwrap_or_default());
    let outcome = result.as_ref().and_then(|r| r.get("outcome")).and_then(Value::as_str).and_then(|o| MOVE_OUTCOMES.iter().copied().find(|w| *w == o));
    let mid = result.as_ref().and_then(|r| r.get("move_id")).and_then(Value::as_str).filter(|m| is_move_id(m)).map(String::from);
    let error = out.error.as_ref().map(|e| (RUN_ERRORS.into_iter().find(|c| *c == e.code).unwrap_or("io"), e.state));
    let state = match &out.error {
        None => crate::cli_runs::RunState::Done,
        Some(e) if e.code == "stopped" || asked => crate::cli_runs::RunState::Stopped,
        Some(_) => crate::cli_runs::RunState::Failed,
    };
    {
        let mut g = lock_run(&now);
        g.outcome = outcome;
        if mid.is_some() {
            g.move_id = mid;
        }
        g.error = error;
        g.state = state.word();
        g.stage = "ended";
        g.ended = true;
        run_save(&file, &g);
    }
    crate::cli_runs::finish(&cfg, &id, state);
    drop(taken);
    out
}

/// A dead copy's run settled (`cli_runs::settle`): the file rewritten `interrupted`; its move is
/// where the window's journal says (moves lists it, finish completes it).
fn settle_dead(cfg: &crate::cli_runs::Config, host: &RunHost, id: &str) -> Option<crate::cli_runs::Settle> {
    let rewrite = |rf: &crate::cli_runs::RunFile| -> crate::cli_runs::Settled {
        let mut r = rebuild_run(&rf.doc, cfg).filter(|r| r.id == id)?;
        r.state = "interrupted";
        r.stage = "ended";
        r.error = Some(("partial", Some("interrupted")));
        Some((crate::cli_runs::RunState::Other("interrupted"), run_doc(&r)))
    };
    crate::cli_runs::settle(cfg, host, id, &rewrite).ok()
}

fn run_j(r: &RunNow, file: &Path) -> core::J {
    use core::J;
    J::obj(vec![("id", J::from(r.id.as_str())), ("file", path_j(file)), ("pid", J::from(r.pid)), ("pid_started", r.pid_started.map_or(J::Null, J::Int)), ("command", J::from(r.command)), ("plan", J::from(r.plan.clone())), ("move_id", J::from(r.move_id.clone()))])
}

fn progress_j(r: &RunNow) -> core::J {
    use core::J;
    let check = r.check.map_or(J::Null, |(d, f, a, b)| J::obj(vec![("files_done", J::from(d)), ("files", J::from(f)), ("bytes_done", J::from(a)), ("bytes", J::from(b))]));
    J::obj(vec![("stage", J::from(r.stage)), ("copied_bytes", J::from(r.copied)), ("checked_bytes", J::from(r.checked)), ("total_bytes", J::from(r.total)), ("check", check)])
}

/// `status <run id or file>`: the run file rebuilt from typed fields, its summary made again from
/// its numbers. A going run whose copy is gone is settled first.
fn status_move(arg: &std::ffi::OsStr, call: &Call, s: &Services) -> Outcome<Res> {
    use core::J;
    let cfg = runs_config(&s.local_data);
    let host = RunHost { s, call };
    #[allow(clippy::result_large_err)] // core's Failure, handed straight on
    let r = (|| -> Result<J, Failure> {
        let mut st = crate::cli_runs::status(&cfg, &host, arg)?;
        let mut settled = false;
        if st.stale()
            && st.run.pid.is_some()
            && let crate::cli_runs::Source::Id(id) = &st.source
            && matches!(settle_dead(&cfg, &host, id), Some(crate::cli_runs::Settle::Rewritten(_)))
        {
            settled = true;
            st = crate::cli_runs::status(&cfg, &host, arg)?;
        }
        let r = rebuild_run(&st.run.doc, &cfg).ok_or_else(|| Failure::refused("That is not a VibeSpace run file.", "not_run_file").with_path(&st.file))?;
        let mut v = vec![("state", J::from(r.state)), ("stale", J::Bool(st.stale())), ("quiet_ms", J::from(st.run.quiet_ms())), ("settled", J::Bool(settled)), ("run", run_j(&r, &st.file)), ("progress", progress_j(&r)), ("outcome", J::from(r.outcome))];
        if let Some((code, state)) = r.error {
            v.push(("error", J::obj(vec![("code", J::from(code)), ("message", J::from(run_error_message(code))), ("state", J::from(state))])));
        }
        if st.source == crate::cli_runs::Source::File {
            v.push(("source", J::from("file")));
        }
        Ok(J::result(run_summary(&r), v))
    })();
    match r {
        Ok(j) => Outcome::ok(Res::J(j)),
        Err(f) => Outcome::fail(f),
    }
}

/// `stop <run id>`: the run asked to stop (worked from the id alone); one that has ended answers its
/// state. One that does not answer within 10 seconds is left running (busy, not_finished).
fn stop_move(id: &str, call: &Call, s: &Services) -> Outcome<Res> {
    use core::J;
    let cfg = runs_config(&s.local_data);
    let host = RunHost { s, call };
    let state = match crate::cli_runs::stop(&cfg, &host, id) {
        Ok(crate::cli_runs::Asked::Answer(st)) => st,
        Ok(crate::cli_runs::Asked::Ended(st)) => st.word().to_string(),
        Ok(crate::cli_runs::Asked::NoAnswer { .. }) => return Outcome::fail(Failure::new("busy", "The run was asked to stop and has not answered within 10 seconds: it stops at the next point it can, or finishes.").with_state("not_finished")),
        Err(f) if f.state == Some("gone") => match settle_dead(&cfg, &host, id) {
            Some(crate::cli_runs::Settle::Rewritten(st) | crate::cli_runs::Settle::Ended(st)) => st.word().to_string(),
            _ => return Outcome::fail(f),
        },
        Err(f) => return Outcome::fail(f),
    };
    let move_id = crate::cli_runs::status(&cfg, &host, std::ffi::OsStr::new(id)).ok().and_then(|st| rebuild_run(&st.run.doc, &cfg)).and_then(|r| r.move_id);
    let state = cfg.state(&state).map_or("failed", |st| st.word());
    Outcome::ok(Res::J(J::result(format!("The background run ended {state}."), vec![("id", J::from(id)), ("state", J::from(state)), ("move_id", J::from(move_id))])))
}

/// `runs`: the run files in the runs folder, newest first, each rebuilt; a going run whose copy is
/// gone is settled as it is listed. A runs folder that cannot be held as itself is refused.
fn runs_move(limit: usize, call: &Call, s: &Services) -> Outcome<Res> {
    use core::J;
    let cfg = runs_config(&s.local_data);
    let host = RunHost { s, call };
    let listing = crate::cli_runs::list_checked(&cfg, &host, limit, |id, file, run, held| {
        let rewritten = run.stale(held) && run.pid.is_some() && matches!(settle_dead(&cfg, &host, id), Some(crate::cli_runs::Settle::Rewritten(_)));
        let run = if rewritten { crate::cli_runs::read_run(&cfg, &host, file).ok()? } else { run };
        let stale = run.stale(crate::cli_runs::held(&cfg, id));
        let r = rebuild_run(&run.doc, &cfg).filter(|r| r.id == id)?;
        Some(J::obj(vec![
            ("id", J::from(id)),
            ("file", path_j(file)),
            ("state", J::from(r.state)),
            ("stale", J::Bool(stale)),
            ("quiet_ms", J::from(run.quiet_ms())),
            ("command", J::from(r.command)),
            ("plan", J::from(r.plan.clone())),
            ("move_id", J::from(r.move_id.clone())),
            ("progress", progress_j(&r)),
            ("outcome", J::from(r.outcome)),
            ("summary", J::from(run_summary(&r))),
        ]))
    });
    match listing {
        Ok(l) => {
            let going = l.rows.iter().filter(|r| matches!(r.get("state").and_then(J::as_str), Some("waiting" | "running")) && r.get("stale") == Some(&J::Bool(false))).count();
            Outcome::ok(Res::J(runs_result(l, going)))
        }
        Err(f) => Outcome::fail(f),
    }
}

/// `runs`' result: the family's (`core::runs_result`) with `cut` beside `runs_total`. A listing
/// that was cut (the runs folder held more entries than one listing reads) saw only some of the
/// runs: its total is at least that many and the runs it did not read may be newer, so its summary
/// claims neither "no runs", an exact count nor "the newest".
fn runs_result(l: crate::cli_runs::Listing<core::J>, going: usize) -> core::J {
    use core::J;
    let (total, skipped, more, cut, listed) = (l.total, l.skipped, l.more, l.cut, l.rows.len());
    let runs = total.saturating_sub(skipped);
    let summary = if cut {
        let t = APP.title;
        let skipped_text = match skipped {
            0 => String::new(),
            1 => format!(", 1 file skipped (not a {t} run file)"),
            k => format!(", {k} files skipped (not {t} run files)"),
        };
        let s = if runs == 1 { "" } else { "s" };
        match (runs, listed) {
            (0, _) => format!("None of the entries read is a run{skipped_text}; the runs folder holds more entries than one listing reads, so there may be runs it did not read."),
            (n, 0) => format!("At least {n} run{s}, none listed{skipped_text}; the runs folder holds more entries than one listing reads."),
            (n, l) => format!("At least {n} run{s}; the runs folder holds more entries than one listing reads, so the {l} listed may not be the newest, {going} of them going on{skipped_text}."),
        }
    } else {
        core::runs_summary(&APP, total, skipped, listed, going)
    };
    J::result(summary, vec![("runs", J::Arr(l.rows)), ("runs_total", J::from(runs)), ("cut", J::from(cut)), ("more", J::from(more)), ("skipped", J::from(skipped))])
}

/// A move command: refused in a dev-hooks build without its dev home (it would work in the real
/// profile's folders); the run commands then answer; the others refused from an elevated shell (the
/// window moves with the person's own rights and has no administrator route for a move; a plan or a
/// journal in VibeSpace's own folder can be written by any program of the account) and with
/// VibeSpace's own folder off this PC; then the command, in the foreground, as start, or as the
/// background copy.
fn moving(m: MoveLine, call: &Call, s: &Services, journal_off_pc: bool) -> Outcome<Res> {
    if s.dev_home_missing {
        return Outcome::fail(Failure::refused("This is a test build started without its dev home, so it does not move anything or keep runs.", "dev_home"));
    }
    if journal_off_pc {
        return Outcome::fail(own_off_pc(s, "nothing was read or written there"));
    }
    match &m {
        MoveLine::Status(arg) => return status_move(arg, call, s),
        MoveLine::Stop(id) => return stop_move(id, call, s),
        MoveLine::Runs(limit) => return runs_move(*limit, call, s),
        _ => {}
    }
    if s.elevated != Some(false) {
        return Outcome::fail(Failure::refused("Moves run from an ordinary shell only: the window moves folders with the person's own rights, and this shell is elevated (or its rights cannot be read).", "elevated"));
    }
    match call.parsed().started_by() {
        Some("start") => return start_move(&m, call, s),
        Some(CHILD) => return detached(&m, call, s),
        _ => {}
    }
    match m {
        MoveLine::PlanMove { folder, to, max } => plan_move(&folder, &to, max, s),
        MoveLine::PlanBack { id, max } => plan_back(&id, max, s),
        MoveLine::Apply { plan, max } => {
            let b = Brakes::new(Instant::now() + max, true, None);
            apply_move(&plan, s, &b, &|_| {}, &|_| {})
        }
        MoveLine::Finish { id, max } => {
            let b = Brakes::new(Instant::now() + max, false, None);
            finish_move(&id, s, &b, &|_| {})
        }
        MoveLine::Forget { id, max } => forget_move(&id, s, Instant::now() + max),
        MoveLine::Status(_) | MoveLine::Stop(_) | MoveLine::Runs(_) => Outcome::fail(Failure::new("internal", INTERNAL)),
    }
}

/// The engine's disk for the move commands: the real disk; in a dev-hooks build with
/// VIBESPACE_DEV_DRIVES=<folder>|<folder>, both inside the dev home, the engine's own fake drives
/// (`relocate::fs::Faulty`, the seam the engine's tests move through): those two folders act as two
/// fixed NTFS drives, so a live check can move between scratch folders on one disk. Never in a
/// shipped build.
fn relocate_disk(home: Option<&Path>) -> Arc<dyn crate::relocate::fs::Fs> {
    #[cfg(feature = "dev-hooks")]
    if let (Some(home), Some(v)) = (home, std::env::var_os("VIBESPACE_DEV_DRIVES"))
        && let Some((a, b)) = v.to_str().and_then(|v| v.split_once('|'))
    {
        let (a, b) = (crate::scan::normalize(Path::new(a)), crate::scan::normalize(Path::new(b)));
        let home = crate::scan::normalize(home);
        if crate::relocate::within(&a, &home) && crate::relocate::within(&b, &home) && !crate::relocate::within(&a, &b) && !crate::relocate::within(&b, &a) {
            let vol = |root: &str| crate::relocate::win::Volume { root: root.into(), kind: 3, fs: "NTFS".into(), flags: 0x80 | 0x0004_0000, free: 1 << 40, cluster: 4096, usb: Some(false) };
            let f = crate::relocate::fs::Faulty::new();
            f.drive(&a, vol("A:\\"), 0xA1);
            f.drive(&b, vol("B:\\"), 0xB2);
            return f;
        }
    }
    let _ = home;
    Arc::new(crate::relocate::fs::Real)
}
