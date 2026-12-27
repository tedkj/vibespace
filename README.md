# VibeSpace

What is eating your disk, in seconds.

Pick a drive or a folder: every folder is sized, the big ones are drawn to scale in a map, and
cleanup goes to the Recycle Bin, never straight to oblivion. A big folder can move to another
drive, with every file checked, and a link left at its old place so programs still find it. No
admin rights, no nags, no ads.

## What it does

- **Fast scans without admin rights:** folders are read in bulk, in parallel. Hard links count
  once, cloud placeholders (OneDrive "online only") are never opened or downloaded, and junctions
  and symlinks are listed but never followed.
- **Size and size on disk,** side by side, so compressed and sparse files show the difference
  honestly.
- **The tree, the map, the types and the largest files:** an expandable folder tree sorted by
  size, a treemap of the selected folder, totals by file type, and the 1000 largest files.
- **Cleanup:** Move to Recycle Bin, with the total in the confirmation. What you clean up is not
  deleted for good without Windows asking you first (it asks when something is too big for the
  Recycle Bin). When the bin is full, Windows makes room by deleting its oldest items for good,
  without asking, as it always does.
- **Move to another drive and leave a link:** the folder is copied, every file is checked, and a
  directory junction takes its old place. Until the move is done, either the original or a
  complete, checked copy is whole, with a journal that says how to get back. Move back undoes it.
  The link finds the folder by its drive letter: if that drive ever gets another letter, the link
  is broken until the drive has its old letter again.

## What it touches on your PC

Only what you act on: files you send to the Recycle Bin, and folders you move. Its settings live in
`%APPDATA%\com.tedkj.vibespace`, and a move's journal in `%LOCALAPPDATA%\com.tedkj.vibespace`.
Export copies a listing as text or saves the top folders and files as CSV. The app never needs or
asks for administrator rights.

Run from a USB stick (or with a file named `portable` next to the exe), it keeps its settings, the
move journal and the command line's plans and runs in `VibeSpace-data` beside the exe instead, and
a folder scanned on the stick follows the stick to another drive letter. VibeSpace itself then
writes nothing to the PC's profile or registry, but Windows still records that a program ran
(Prefetch, recent-programs lists) and the folders and files its dialogs opened or saved, and
Restart Manager, which tells a move who holds a file, leaves a short-lived entry under
`HKCU\Software\Microsoft\RestartManager`. Each PC the stick visits keeps a journal of its own, so
Move back works on the PC where the move was made, and another PC never sees those moves. On a
stick that cannot be written, nothing can be moved, because the move journal needs to be written
there.
A copy on the drive that holds Windows or your AppData folder is never taken for a stick: only a
file named `portable` makes it portable.

Uninstalling removes `VibeSpace.exe`, `VibeSpace-cli.exe`, the uninstaller, the licence files, the
Start menu shortcut, the install folder (by default `%LOCALAPPDATA%\Programs\VibeSpace`) when
nothing else is left in it, and the Installed apps entry
(`HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\VibeSpace`). It leaves your settings in
`%APPDATA%\com.tedkj.vibespace`, and the move journals and the command line's plans and runs in
`%LOCALAPPDATA%\com.tedkj.vibespace`. Delete those yourself to remove everything. A folder you
moved stays where it went, with its link at the old place. A `VibeSpace-data` folder beside the
exe stays too, and the uninstaller says where it is.

## What it connects to

Nothing, unless you press About's "Check this install". That fetches the signed release list from
getvibeware.com to compare your copy with the published release. To check the installer's code
signature, Windows itself may fetch certificates from Windows Update and Certum (who issued the
certificate).

The check of the files' signatures stays offline, so it does not ask whether the signing
certificate was revoked. It compares each file with the signed release list instead. An old copy
of that list can hide that a newer version exists. It cannot make a changed file pass.

## From a script or an AI agent

`VibeSpace-cli.exe`, installed beside `VibeSpace.exe` (by default in
`%LOCALAPPDATA%\Programs\VibeSpace`), is VibeSpace for scripts and AI agents: a console program
that answers with one JSON document on stdout (exit code 0 done, 1 not done, 2 wrong command
line), so `$x = & VibeSpace-cli.exe drives` in PowerShell waits for it and captures the answer.
`VibeSpace-cli.exe help` describes every command, option, field and error code, so an agent that
has never seen VibeSpace can use it from that alone. Every answer says whether the command line
ran `elevated` (it never elevates itself). `--out <file.json>` also writes the document to a file,
on every outcome but a wrong command line; it is refused before any work when its name does not
end in `.json`, when its folder does not exist, when it would land in VibeSpace's own data folders
(or, elevated, in Windows, Program Files or a Startup folder), or when a file is already there
(unless `--overwrite`). A refusal carries a word in `error.state` (`exists`, `own_folder`,
`unknown_server`, ...), never advice.

| Command | What it does |
|---|---|
| `help` | Every command, option, default, example and result field |
| `version` | The app, its version, the contract version (2) and `elevated` |
| `drives` | Every drive: label, file system, size, free space, kind |
| `scan <folder> [--depth N] [--top N] [--files N] [--types N] [--metric disk\|size] [--ext mp4]... [--csv file.csv] [--max 110s]` | Scans a folder or drive with the window's scanner: a summary in numbers, the drive's free space, totals, the biggest folders as a tree (2 000 folders at most), the largest files (of the `--ext` types if given), the file types, and optionally the window's CSV of the 1 000 largest |
| `moves [--limit N]` | The folders VibeSpace moved to another drive, and any move or move back that did not finish (its journal, read only) |
| `recycle plan <path>...` / `recycle apply <plan id>` / `recycle history [plan id]` | The window's **Move to Recycle Bin**, in two steps: `plan` looks at each file and folder (a folder's size and contents with the window's scanner) and saves a plan; `apply` checks each again and moves the ones still exactly as planned to the Recycle Bin. Use `recycle history <plan id> --limit 1000` for all saved item results. |
| `plan move <folder> --to <folder>` / `plan move-back <move id>` | The window's **Move to another drive** and **Move back** plan dialog: what goes where, its size, the room left after it, the link that is left, and what is in the way (in words); saves a plan when it can be moved |
| `apply <plan id> [--max 110s]` | Carries the plan out once with the window's own engine and journal: every file copied, read back and checked, then the original replaced by a link (a move back: the link by the folder) |
| `finish <move id>` / `forget <move id>` | A move that did not finish (a kill, a power cut): the window's **Finish** or **Put it back**, whichever its journal calls for; or **Forget this record** (only the journal goes) |
| `start apply\|finish ...` / `status <run>` / `stop <run>` / `runs` | A move in the background, as long as it takes (up to 24 h); `stop` cancels while files are copied and stops the check before the original goes, as the window's Cancel and Stop |

The moves are the window's own: the same engine, the same journal (`%LOCALAPPDATA%\com.tedkj.vibespace\moves`)
and the same per-move lock, so a move started here can be finished, put back or moved back in the
window and the other way round, and what a stop or a kill leaves is what the window's own
unfinished-move handling expects (`moves` lists it; `finish` or the window's Finish completes it).
`plan` refuses what the window refuses (Windows' and other accounts' folders, OneDrive, a link or
links inside, the same drive, a network or removable destination, too little room, files in use:
`refusals` names each with a word and the window's sentence); to learn which programs have files
open it asks Windows' Restart Manager, as the window does (it reads the list and never closes
anything; Windows keeps a short-lived session entry under `HKCU\Software\Microsoft\RestartManager`
while it asks). `apply` takes only a plan id; the plan's id carries a check of the saved plan, and
everything the plan saw (the folder's and the destination's identities, where the copy goes, its
drive and file system) is looked at again and must match (`changed` otherwise); what is in the
folder at that moment is moved, as at the window's click. While a move runs, the
folder the moved folder sits in and the folder its copy goes into (and every folder above each)
cannot be renamed or removed: the command holds them open, so neither can be swapped for another
place under it; the moved folder itself is held the same way while its files are copied; the
engine may change nothing outside them, every removal goes by handle, folder by folder (a link is
removed as the link, never followed), and the link it leaves is made by the command itself, new,
inside the held folder, leading where the plan said. Inside the moved folder the copy reads by
path, as the window does; a folder swapped for a link there is found by the compare before the
original goes, which puts everything back. `finish` trusts a journal only as far as it can check
it (a journal is a file any program of your account could write): Put it back removes the copy
only when every file of it, and every named stream of each, is a copy of its namesake in the
original cut short at most (equal; shorter and reading the same as its start; or of its length,
reading the same up to a point and zeros from there on, the shape a copy cut inside a file leaves),
and no folder of it carries a named stream (VibeSpace never copies a folder's streams), so removing
it loses no byte; else it keeps the copy and its record and answers `stuck` (the original is in its
place: if nothing in the copy is needed, remove the copy and run `finish` again; if a file could
not be read because a program holds it, close the program and run `finish` again). Finish removes
the original only after every file of it is read and found in the copy. `forget` reads the copy
the same way to say whether it holds anything the original does not, up to its `--max`; past it
the answer says so and the record goes anyway. Like `recycle`, the moves run from an ordinary shell
only (`elevated` otherwise): the window moves with your own rights and has no administrator route
for a move.

`recycle` works on fixed drives of this PC only (judged from the path before anything is opened; a
removable, network or mapped drive has no Recycle Bin). Windows itself would delete an item for
good, without asking, when the bin cannot take it, so `recycle` refuses such an item before Windows
is asked: the bin switched off (on that drive, or by a policy) or its settings unreadable, or the
item (with the others going to the same bin) bigger than the room left in that bin (empty the bin first; Windows
would instead delete the bin's oldest items for good to make room; a file with several names in a
folder, hard links, counts there once for each name). At apply every folder is
scanned again and its size now is what counts; one that changed since the plan is left where it
is. A file put into a folder in the instant between that scan and Windows' move goes to the bin
with it, unreported; if that makes the folder bigger than the room left in the bin, Windows
deletes older items in the bin for good to make room (also unreported), and only a folder bigger
than the whole bin is itself deleted for good (`deleted_for_good`). Each item's outcome is what Windows reports for it: `moved` only when it made the
item's copy in the Recycle Bin, and `deleted_for_good` (said first, `ok` false) should it ever
remove one without. The plan's id carries a check of the saved plan, so a plan file changed by
anyone after it was made is refused. Online-only OneDrive files, and folders holding one, are left
out, as in the window. The Recycle Bin is the undo, as in the window. It runs from an ordinary shell
only (in an administrator's shell it says `elevated`).

A scan has a time limit (`--max`, about two minutes by default): one that runs out answers with
what it counted, `ok` false and `error.code` `partial`, `cancelled` true. Paths are judged by their
text before anything opens them: drive paths are taken, and `\\server\share` only for a server
this PC already uses (one with a drive letter mapped to it, or one in "Scanned lately");
`\\?\UNC\`, `\\.\`, `\\?\GLOBALROOT`, any spelling of those with `/`, and `@SSL`
forms are refused, and so is a path that, once opened, leads through a link to another drive or
server than the one it names.

A real run, trimmed where it says `...`:

```text
> VibeSpace-cli.exe scan C:\Projects\VibeSpace\src --depth 1 --top 2 --files 1 --types 1
{
  "app": "vibespace",
  "version": "0.3.0",
  "contract": 2,
  "elevated": false,
  "command": "scan",
  "ok": true,
  "result": {
    "summary": "968 KB on disk in 30 files and 3 folders. The biggest folder holds 23 % of it; the biggest file is 164 KB.",
    "root": "C:\\Projects\\VibeSpace\\src",
    "metric": "disk",
    "volume": {
      "root": "C:\\",
      "kind": "fixed",
      "file_system": "NTFS",
      "free_bytes": 113046560768,
      "total_bytes": 999089500160
    },
    "totals": {
      "bytes": 933592,
      "on_disk_bytes": 991232,
      "files": 30,
      "folders": 3
    },
    ...
    "tree": [
      {
        "name": "relocate",
        "path": "C:\\Projects\\VibeSpace\\src\\relocate",
        "bytes": 216312,
        "on_disk_bytes": 229376,
        "files": 5,
        "folders": 0,
        "share_pct": 23.14,
        "note": null,
        "children": null
      },
      ...
    ],
    "truncated": false,
    "largest_files": [
      {
        "name": "cli.rs",
        "path": "C:\\Projects\\VibeSpace\\src\\cli.rs",
        "bytes": 167817,
        "on_disk_bytes": 167936,
        "modified": "2026-11-24T03:38:39+01:00",
        "note": null
      }
    ],
    ...
  }
}
```

It writes nothing but the `--out` and `--csv` files, what `recycle` sends to the Recycle Bin, what
`apply` and `finish` move, and its own plans, runs and the move journal it shares with the window;
what it removes is never the only copy (the Recycle Bin keeps what `recycle` sends, and a move
removes the original only once every file of it is read and found in the copy, and `finish` removes
an unfinished copy only once every file of it is read and found to be a copy of the original cut
short at most; the folder a move or a move back was making when it failed, or was put back, goes by
the identity it recorded when it made it). It reads VibeSpace's "Scanned lately" list (to know which
servers you scan), never changing it. It never opens a window, never asks for administrator
rights, never starts a program but its own background copy (`start`), never checks for updates
and never changes the window's settings. It uses the network only as a command needs it: `drives` asks every drive,
mapped network drives included, for its label and size, and `scan` reads the path you give, a
network path too (on a server this PC already uses). Names and paths in its answers are data from
the disk, exactly as found (a name that ends in a dot or a space included); `summary` never quotes
one. `VibeSpace.exe` itself still takes no options.

A background run (`start`) leaves the terminal's job when the job allows it, so it keeps running
after the terminal closes. `stop <run>` ends it. With `--out <file> --overwrite`, the old file is
gone once the run starts.

The command line's shared plumbing (`cli_guard`, `cli_core` and `cli_runs`) is the
[`vibeware-cli`](https://github.com/tedkj/vibeware-cli) library, the same for every VibeWare app. Not every app uses every part of it.

## Download

Get the installer from [Releases](https://github.com/tedkj/vibespace/releases) or
[getvibeware.com](https://getvibeware.com). It installs for your user only, without admin rights.
The installer, VibeSpace.exe, VibeSpace-cli.exe and the uninstaller are code signed by "Open
Source Developer Ted Kenneth Johansen" (right-click › Properties › Digital Signatures). Compare the installer's SHA-256
with the one in `SHA256SUMS.txt` on the release page:

```powershell
Get-FileHash .\VibeSpace_0.3.0_x64-setup.exe
```

Builds are not reproducible yet. The hash and the signature show that your download is the
published file. They do not show that it was built from this source.

There is a portable copy too, `VibeSpace_<version>_x64-portable.zip`, on the same release page:
the same two signed exes with a file named `portable` beside them, and no installer. Unzip it
anywhere and start `VibeSpace.exe`; it keeps what it saves in `VibeSpace-data` next to the exe.
It adds no Start menu entry. Its SHA-256 is in `SHA256SUMS.txt` as well.

## Building from source

You need Rust on Windows (the MSVC target). `rust-toolchain.toml` pins Rust 1.99.1, and rustup
picks it up by itself.

```sh
cargo build --release --locked
```

The app is then at `target\release\vibespace.exe`, its command line at
`target\release\vibespace-cli.exe`.

The test suites are kept out of this repository. Comments in the code that name a file under
`tests/` refer to them. Mentions of SPEC or DECISIONS in comments
point to the author's own notes, which are not published.

`cargo audit` reports 0 vulnerabilities, and a handful of "unmaintained" notices for crates that
the UI toolkit (Slint) pulls in. Those have no fixed version upstream yet.
One advisory is set aside in `.cargo/audit.toml`: RUSTSEC-2026-0724 in `zbus`, a crate for
Linux desktops that is not part of the Windows app.

### Building the installer

`installer\build.ps1` builds the app and its installer,
`target\release\bundle\VibeSpace_<version>_x64-setup.exe`. It needs the official NSIS 3.13:
download `nsis-3.13.zip` from SourceForge (SHA-256
`ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8`) and unpack it to
`_tools\nsis-3.13` in the folder that holds this repository (`..\_tools\nsis-3.13`). The script
checks that whole folder against a pinned hash before it runs anything from it.
`installer\notices.ps1` writes `THIRD-PARTY-NOTICES.txt` for each build (every crate the app
links, with its licence text), and the installer puts it and `LICENSE` next to the app.

## License

[AGPL-3.0](LICENSE) (AGPL-3.0-only). Use it, change it, share it. If you hand out a changed
version, or run one as a service for other people, you share your changes under the same license.
Slint is used under its GPLv3 option, as published (`vendor/README.md` says why the patched copy
it once carried is gone).

Made in Norway by Ted K. Johansen.
