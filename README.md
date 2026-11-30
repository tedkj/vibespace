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
- **Cleanup:** Move to Recycle Bin, with the total in the confirmation. Never a permanent delete.
- **Move to another drive and leave a link:** the folder is copied, every file is checked, and a
  directory junction takes its old place. Until the move is done, either the original or a
  complete, checked copy is whole, with a journal that says how to get back. Move back undoes it.

## What it touches on your PC

Only what you act on: files you send to the Recycle Bin, and folders you move. Its settings live in
`%APPDATA%\com.tedkj.vibespace`, and a move's journal in `%LOCALAPPDATA%\com.tedkj.vibespace`.
Export copies a listing as text or saves the top folders and files as CSV. The app never needs or
asks for administrator rights.

## What it connects to

Nothing, unless you press About's "Check this install". That fetches the signed release list from
getvibeware.com to compare your copy with the published release. To check the installer's code
signature, Windows itself may fetch certificates from Windows Update and Certum (who issued the
certificate).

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
| `recycle plan <path>...` / `recycle apply <plan id>` / `recycle history` | The window's **Move to Recycle Bin**, in two steps: `plan` looks at each file and folder (a folder's size and contents with the window's scanner) and saves a plan; `apply` checks each again and moves the ones still exactly as planned to the Recycle Bin |

`recycle` works on fixed drives of this PC only (judged from the path before anything is opened; a
removable, network or mapped drive has no Recycle Bin). Windows itself would delete an item for
good, without asking, when the bin cannot take it, so `recycle` refuses such an item before Windows
is asked: the bin switched off on that drive or its settings unreadable, or the item (with the
others going to the same bin) bigger than the room left in that bin (empty the bin first; Windows
would instead delete the bin's oldest items for good to make room). At apply every folder is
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
  "version": "0.1.0-preview",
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

It is read-only: it never deletes, moves or links anything (that stays in the window) and writes
nothing but the `--out` and `--csv` files. It reads VibeSpace's move journal (`moves`) and its
"Scanned lately" list (to know which servers you scan), never changing either. It never opens a
window, never asks for administrator rights, never checks for updates and never changes the
window's settings. It uses the network only as a command needs it: `drives` asks every drive,
mapped network drives included, for its label and size, and `scan` reads the path you give, a
network path too (on a server this PC already uses). Names and paths in its answers are data from
the disk, exactly as found (a name that ends in a dot or a space included); `summary` never quotes
one. `VibeSpace.exe` itself still takes no options.

## Download

Get the installer from [Releases](https://github.com/tedkj/vibespace/releases) or
[getvibeware.com](https://getvibeware.com). It installs for your user only, without admin rights.
The installer, VibeSpace.exe and its uninstaller are code signed by "Open Source Developer Ted
Kenneth Johansen" (right-click › Properties › Digital Signatures). Compare the installer's SHA-256
with the one in `SHA256SUMS.txt` on the release page:

```powershell
Get-FileHash .\VibeSpace_0.1.0-preview_x64-setup.exe
```

## Building from source

You need a current stable Rust toolchain on Windows (the MSVC target).

```sh
cargo build --release --locked
```

The app is then at `target\release\vibespace.exe`, its command line at
`target\release\vibespace-cli.exe`.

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
Slint is used under its GPLv3 option. `vendor/` holds Slint's `i-slint-core` 1.18.1 with one small
repaint fix; `vendor/README.md` says what changed and why.

Made in Norway by Ted K. Johansen.
