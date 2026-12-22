//! The shell: the Recycle Bin (IFileOperation), the folder and save pickers (IFileDialog), and
//! opening things. windows-sys has no COM interfaces, so the few methods used are called through
//! hand-written vtables (the layouts are the SDK's, in declaration order; only the slots called
//! are typed, the others are placeholders that keep the offsets).
//!
//! Never a permanent delete: only fixed drives are asked (removable and network drives have no
//! Recycle Bin, the shell would delete for good), and FOF_WANTNUKEWARNING makes the shell ask
//! the user first should it still find an item it cannot recycle (too big for the bin).

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows_sys::core::{GUID, HRESULT, PCWSTR, PWSTR};

type Fn0 = usize; // a slot not called from here

#[repr(C)]
struct UnknownVtbl {
    query_interface: Fn0,
    add_ref: Fn0,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct ShellItemVtbl {
    base: UnknownVtbl,
    bind_to_handler: Fn0,
    get_parent: Fn0,
    get_display_name: unsafe extern "system" fn(*mut c_void, u32, *mut PWSTR) -> HRESULT,
    get_attributes: Fn0,
    compare: Fn0,
}

#[repr(C)]
struct FileOperationVtbl {
    base: UnknownVtbl,
    advise: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u32) -> HRESULT,
    unadvise: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    set_operation_flags: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    set_progress_message: Fn0,
    set_progress_dialog: Fn0,
    set_properties: Fn0,
    set_owner_window: unsafe extern "system" fn(*mut c_void, isize) -> HRESULT,
    apply_properties_to_item: Fn0,
    apply_properties_to_items: Fn0,
    rename_item: Fn0,
    rename_items: Fn0,
    move_item: Fn0,
    move_items: Fn0,
    copy_item: Fn0,
    copy_items: Fn0,
    delete_item: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
    delete_items: Fn0,
    new_item: Fn0,
    perform_operations: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    get_any_operations_aborted: unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT,
}

#[repr(C)]
struct FilterSpec {
    name: PCWSTR,
    spec: PCWSTR,
}

#[repr(C)]
struct FileDialogVtbl {
    base: UnknownVtbl,
    show: unsafe extern "system" fn(*mut c_void, isize) -> HRESULT,
    set_file_types: unsafe extern "system" fn(*mut c_void, u32, *const FilterSpec) -> HRESULT,
    set_file_type_index: Fn0,
    get_file_type_index: Fn0,
    advise: Fn0,
    unadvise: Fn0,
    set_options: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    get_options: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    set_default_folder: Fn0,
    set_folder: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    get_folder: Fn0,
    get_current_selection: Fn0,
    set_file_name: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    get_file_name: Fn0,
    set_title: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    set_ok_button_label: Fn0,
    set_file_name_label: Fn0,
    get_result: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    add_place: Fn0,
    set_default_extension: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
}

const IID_ISHELLITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);
const IID_IFILEOPERATION: GUID = GUID::from_u128(0x947aab5f_0a5c_4c13_b4d6_4bf7836fc9f8);
const IID_IFILEDIALOG: GUID = GUID::from_u128(0x42f85136_db7e_439c_85f1_e4075d135fc8);
const SIGDN_FILESYSPATH: u32 = 0x8005_8000;

/// An owned COM pointer: released when dropped.
struct Com(*mut c_void);

impl Com {
    unsafe fn vtbl<T>(&self) -> &T {
        unsafe { &**(self.0 as *const *const T) }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { (self.vtbl::<UnknownVtbl>().release)(self.0) };
        }
    }
}

/// An HRESULT in words: Windows' own for the Win32 ones, the number otherwise.
fn hr_text(h: HRESULT) -> String {
    let u = h as u32;
    if (u >> 16) & 0x1FFF == 7 { crate::scan::error_text(u & 0xFFFF).to_lowercase() } else { format!("0x{u:08X}") }
}

fn hr(h: HRESULT, what: &str) -> Result<(), String> {
    if h >= 0 { Ok(()) } else { Err(format!("{what} failed ({})", hr_text(h))) }
}

/// COM on this thread for as long as it lives (single-threaded apartment, as the shell wants).
struct Apartment(bool);

impl Apartment {
    fn enter() -> Apartment {
        use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
        let h = unsafe { CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32) };
        Apartment(h >= 0)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { windows_sys::Win32::System::Com::CoUninitialize() };
        }
    }
}

fn shell_item(path: &Path) -> Result<Com, String> {
    use windows_sys::Win32::UI::Shell::SHCreateItemFromParsingName;
    let p = crate::host::wide_path(path);
    let mut out: *mut c_void = std::ptr::null_mut();
    hr(unsafe { SHCreateItemFromParsingName(p.as_ptr(), std::ptr::null_mut(), &IID_ISHELLITEM, &mut out) }, "Finding the item")?;
    Ok(Com(out))
}

fn create(clsid: &GUID, iid: &GUID) -> Result<Com, String> {
    use windows_sys::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    let mut out: *mut c_void = std::ptr::null_mut();
    hr(unsafe { CoCreateInstance(clsid, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, iid, &mut out) }, "Starting the shell")?;
    Ok(Com(out))
}

/// Whether the drive under `path` has a Recycle Bin the shell would use: fixed drives only.
pub fn can_recycle(path: &Path) -> Result<(), String> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumePathNameW};
    let p = crate::host::wide_path(path);
    let mut root = vec![0u16; 1024];
    if unsafe { GetVolumePathNameW(p.as_ptr(), root.as_mut_ptr(), root.len() as u32) } == 0 {
        return Err("Cannot tell which drive this is on, so it is left where it is".into());
    }
    match unsafe { GetDriveTypeW(root.as_ptr()) } {
        3 => Ok(()), // DRIVE_FIXED
        2 => Err("This is a removable drive: it has no Recycle Bin, and VibeSpace never deletes for good".into()),
        4 => Err("This is a network drive: it has no Recycle Bin, and VibeSpace never deletes for good".into()),
        _ => Err("This drive has no Recycle Bin, and VibeSpace never deletes for good".into()),
    }
}

/// What the Recycle Bin of a volume does with an item, as this user's settings say (what the shell
/// reads: `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{volume
/// GUID}`, `NukeOnDelete` and `MaxCapacity` in MB). Numbers only; nothing there is a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bin {
    /// The bin is on, holds up to `max_bytes`, and `used_bytes` of that are taken now
    /// (`SHQueryRecycleBinW` for the drive). An item is kept only while it fits the free room
    /// (the margin, never only the maximum).
    Takes { max_bytes: u64, used_bytes: u64 },
    /// "Don't move files to the Recycle Bin", for this drive or by a policy (`off_by_policy`):
    /// every delete there is for good.
    Off,
    /// The volume's settings could not be read: whether an item would be kept is not known.
    Unknown,
}

/// A number in the registry (read only), None when it is not there.
fn reg_dword(root: windows_sys::Win32::System::Registry::HKEY, key: &str, value: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{RRF_RT_REG_DWORD, RegGetValueW};
    let (k, v) = (crate::host::wide(key), crate::host::wide(value));
    let mut data = 0u32;
    let mut size = 4u32;
    // SAFETY: a NUL-ended key and value name, a DWORD and its size.
    (unsafe { RegGetValueW(root, k.as_ptr(), v.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&mut data as *mut u32).cast(), &mut size) } == 0).then_some(data)
}

/// Whether the policy "Do not move deleted files to the Recycle Bin" is set, for this user or for
/// the PC: it switches every drive's bin off, whatever the drive's own settings say. `read`:
/// `reg_dword`.
fn off_by_policy(read: &dyn Fn(windows_sys::Win32::System::Registry::HKEY, &str, &str) -> Option<u32>) -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().any(|root| read(root, "Software\\Microsoft\\Windows\\CurrentVersion\\Policies\\Explorer", "NoRecycleFiles").is_some_and(|v| v != 0))
}

/// The root of the volume `path` is on, NUL-ended.
fn volume_root(path: &Path) -> Option<Vec<u16>> {
    let p = crate::host::wide_path(path);
    let mut root = vec![0u16; 1024];
    // SAFETY: a NUL-ended path, a buffer and its length.
    (unsafe { windows_sys::Win32::Storage::FileSystem::GetVolumePathNameW(p.as_ptr(), root.as_mut_ptr(), root.len() as u32) } != 0).then_some(root)
}

/// The Recycle Bin settings of the volume `path` is on (`Bin`), and what is in that bin now.
pub fn bin_of(path: &Path) -> Bin {
    use windows_sys::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
    match (bin_settings(path), volume_root(path)) {
        (Bin::Takes { max_bytes, .. }, Some(root)) => {
            let mut q = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, i64Size: 0, i64NumItems: 0 };
            // SAFETY: the volume's root, NUL-ended, and a sized struct.
            if unsafe { SHQueryRecycleBinW(root.as_ptr(), &mut q) } < 0 || q.i64Size < 0 {
                return Bin::Unknown;
            }
            Bin::Takes { max_bytes, used_bytes: q.i64Size as u64 }
        }
        (b, _) => b,
    }
}

/// `bin_of` by the settings alone (`used_bytes` 0): what is in the bin is not asked, which takes
/// long for a full one.
pub fn bin_settings(path: &Path) -> Bin {
    use windows_sys::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW;
    use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;
    if off_by_policy(&reg_dword) {
        return Bin::Off;
    }
    let Some(root) = volume_root(path) else { return Bin::Unknown };
    let mut name = [0u16; 64];
    if unsafe { GetVolumeNameForVolumeMountPointW(root.as_ptr(), name.as_mut_ptr(), name.len() as u32) } == 0 {
        return Bin::Unknown;
    }
    // `\\?\Volume{GUID}\`: the braces and what is between them.
    let n = String::from_utf16_lossy(&name[..name.iter().position(|&c| c == 0).unwrap_or(0)]);
    let Some(guid) = n.find('{').and_then(|a| n[a..].find('}').map(|b| &n[a..=a + b])) else { return Bin::Unknown };
    if guid.len() != 38 || !guid[1..37].bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
        return Bin::Unknown;
    }
    let key = format!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\BitBucket\\Volume\\{guid}");
    let dword = |value: &str| reg_dword(HKEY_CURRENT_USER, &key, value);
    match (dword("NukeOnDelete"), dword("MaxCapacity")) {
        (Some(1), _) => Bin::Off,
        (Some(0), Some(mb)) => Bin::Takes { max_bytes: u64::from(mb) << 20, used_bytes: 0 },
        _ => Bin::Unknown,
    }
}

/// Room kept free in a bin beyond an item's size: its index entries and cluster rounding.
pub const BIN_MARGIN: u64 = 16 << 20;

impl Bin {
    /// The bytes an item (or several on this drive, together) may take and still be kept: the
    /// bin's free room less `BIN_MARGIN`; None when the bin is off or its settings unknown.
    pub fn room(self) -> Option<u64> {
        match self {
            Bin::Takes { max_bytes, used_bytes } => Some(max_bytes.saturating_sub(used_bytes).saturating_sub(BIN_MARGIN)),
            _ => None,
        }
    }
}

/// What `recycle` checks before it asks the shell anything (the tests' bin checks the same).
pub fn precheck(paths: &[PathBuf]) -> Result<(), String> {
    for p in paths {
        // The shell parses paths the Win32 way, which drops a trailing dot or space from every
        // name: such an item (made through `\\?\`) cannot be found, plain or `\\?\`, and one
        // under such a folder is another item to the shell than the one checked through its
        // exact path. Asked first: it needs no disk.
        crate::host::plain_ok(p)?;
        can_recycle(p)?;
    }
    Ok(())
}

/// Why the Recycle Bin did not finish.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    pub why: String,
    /// Refused before the shell was asked to move anything (a check, starting COM, queuing an
    /// item): nothing went, so nothing needs reading again.
    pub nothing_went: bool,
}

impl Refusal {
    /// Refused before anything was moved.
    pub fn before(why: String) -> Refusal {
        Refusal { why, nothing_went: true }
    }

    /// Stopped or failed while moving: some items may have gone.
    pub fn during(why: String) -> Refusal {
        Refusal { why, nothing_went: false }
    }
}

/// Move `paths` to the Recycle Bin in one operation. Ok means the shell finished; which items
/// actually went is for the caller to check (an item still there was not moved).
pub fn recycle(paths: &[PathBuf], owner: isize) -> Result<(), Refusal> {
    use windows_sys::Win32::UI::Shell::{FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOCONFIRMMKDIR, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FOFX_RECYCLEONDELETE, FileOperation};
    precheck(paths).map_err(Refusal::before)?;
    let _com = Apartment::enter();
    let op = create(&FileOperation, &IID_IFILEOPERATION).map_err(Refusal::before)?;
    unsafe {
        let v = op.vtbl::<FileOperationVtbl>();
        hr(
            (v.set_operation_flags)(op.0, FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING | FOF_NOCONFIRMATION | FOF_NOCONFIRMMKDIR | FOF_NOERRORUI | FOF_SILENT),
            "Setting up the Recycle Bin",
        )
        .map_err(Refusal::before)?;
        if owner != 0 {
            (v.set_owner_window)(op.0, owner);
        }
        for p in paths {
            let item = shell_item(p).map_err(Refusal::before)?;
            hr((v.delete_item)(op.0, item.0, std::ptr::null_mut()), "Queuing the item").map_err(Refusal::before)?;
        }
        let done = (v.perform_operations)(op.0);
        let mut aborted = 0i32;
        (v.get_any_operations_aborted)(op.0, &mut aborted);
        // Per item the caller looks: a stop or an error can still mean some went.
        if aborted != 0 || done == 0x8027_0000u32 as i32 {
            return Err(Refusal::during("Stopped before everything was moved".into()));
        }
        if done < 0 {
            return Err(Refusal::during(format!("The Recycle Bin refused ({})", hr_text(done))));
        }
    }
    Ok(())
}

// ---------- the Recycle Bin with a guard against a permanent delete (the command line's) ----------

/// `TSF_DELETE_RECYCLE_IF_POSSIBLE`: the flag the shell's copy engine passes to
/// `IFileOperationProgressSink::PreDeleteItem` for an item it will put in the Recycle Bin.
pub const TSF_DELETE_RECYCLE_IF_POSSIBLE: u32 = 0x80;
/// What `PreDeleteItem` answers to keep an item from being deleted: cancelled (the operation and
/// every item after it stop; nothing of this item is deleted).
const REFUSE: HRESULT = 0x8007_04C7u32 as HRESULT; // HRESULT_FROM_WIN32(ERROR_CANCELLED)
const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const IID_IFILEOPERATIONPROGRESSSINK: GUID = GUID::from_u128(0x04b0f1a7_9490_44bc_96e1_4296a31252e2);

/// What the progress sink saw of one item the shell was about to delete.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// The item's path as the shell names it (`SIGDN_FILESYSPATH`), when it could say.
    pub path: Option<PathBuf>,
    /// `PreDeleteItem`'s flags (`TSF_*`).
    pub flags: u32,
    /// Refused in `PreDeleteItem`, and why (`judge`): `not_for_the_bin` (no
    /// `TSF_DELETE_RECYCLE_IF_POSSIBLE`), `not_sent` (a path that is not one of the items sent),
    /// `changed` (its volume serial and file id, read at that moment through the shell's path with
    /// no link followed, are not the plan's). None: let through.
    pub refused: Option<&'static str>,
    /// `PostDeleteItem`: its result, whether the shell made an item for it (the copy in the
    /// Recycle Bin), and its flags. None: no `PostDeleteItem` for it (refused, or the operation
    /// stopped). NOTE (measured 2026-11-26): `PreDeleteItem` says 0x80 for an
    /// item too big for the bin too, so only this tells a recycle from a delete for good.
    pub post: Option<(HRESULT, bool, u32)>,
}

/// An item the command line hands the shell, as its plan bound it: the path the shell is given,
/// and the volume serial and file id it must still have when the shell is about to act.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    pub plain: PathBuf,
    pub serial: u64,
    pub id: u64,
}

/// `PreDeleteItem`'s verdict on one item (None: let it go): the recycle flag, the path one of the
/// sent ones (ASCII case-blind, as the shell names it), and its identity through that path now
/// (`ident`: volume serial and file id, None when it cannot be read) the plan's.
pub fn judge(path: Option<&Path>, flags: u32, sent: &[Sent], ident: &dyn Fn(&Path) -> Option<(u64, u64)>) -> Option<&'static str> {
    if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE == 0 {
        return Some("not_for_the_bin");
    }
    let Some(p) = path else { return Some("not_sent") };
    let Some(s) = sent.iter().find(|s| s.plain.as_os_str().eq_ignore_ascii_case(p.as_os_str())) else { return Some("not_sent") };
    match ident(p) {
        Some((serial, id)) if serial == s.serial && id == s.id => None,
        _ => Some("changed"),
    }
}

/// The volume serial and file id of what is at `p` now, the item itself (a link is not followed).
fn ident_now(p: &Path) -> Option<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    let units: Vec<u16> = p.as_os_str().encode_wide().collect();
    crate::scan::ident(&crate::scan::long(&units)).ok().map(|i| (i.serial, i.id))
}

type Sink = std::sync::Mutex<Vec<Seen>>;

#[repr(C)]
struct SinkVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    start_operations: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    finish_operations: unsafe extern "system" fn(*mut c_void, HRESULT) -> HRESULT,
    pre_rename_item: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, PCWSTR) -> HRESULT,
    post_rename_item: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, PCWSTR, HRESULT, *mut c_void) -> HRESULT,
    pre_move_item: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *mut c_void, PCWSTR) -> HRESULT,
    post_move_item: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *mut c_void, PCWSTR, HRESULT, *mut c_void) -> HRESULT,
    pre_copy_item: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *mut c_void, PCWSTR) -> HRESULT,
    post_copy_item: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *mut c_void, PCWSTR, HRESULT, *mut c_void) -> HRESULT,
    pre_delete_item: unsafe extern "system" fn(*mut c_void, u32, *mut c_void) -> HRESULT,
    post_delete_item: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, HRESULT, *mut c_void) -> HRESULT,
    pre_new_item: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, PCWSTR) -> HRESULT,
    post_new_item: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, PCWSTR, PCWSTR, u32, HRESULT, *mut c_void) -> HRESULT,
    update_progress: unsafe extern "system" fn(*mut c_void, u32, u32) -> HRESULT,
    reset_timer: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    pause_timer: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    resume_timer: unsafe extern "system" fn(*mut c_void) -> HRESULT,
}

/// The sink object: its vtable first (what COM sees), then what it saw. It lives on the stack of
/// `recycle_guarded` for longer than the operation that holds it (unadvised and released first),
/// so its reference count is only for the shell's bookkeeping, never a free.
#[repr(C)]
struct SinkObj {
    vtbl: *const SinkVtbl,
    refs: std::sync::atomic::AtomicU32,
    seen: Sink,
    /// The items sent, as the plan bound them (`judge`).
    sent: Vec<Sent>,
}

unsafe extern "system" fn s_qi(this: *mut c_void, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    unsafe {
        if ppv.is_null() || riid.is_null() {
            return 0x8000_4003u32 as HRESULT; // E_POINTER
        }
        let r = &*riid;
        let same = |g: &GUID| r.data1 == g.data1 && r.data2 == g.data2 && r.data3 == g.data3 && r.data4 == g.data4;
        if same(&IID_IUNKNOWN) || same(&IID_IFILEOPERATIONPROGRESSSINK) {
            *ppv = this;
            s_add_ref(this);
            0
        } else {
            *ppv = std::ptr::null_mut();
            0x8000_4002u32 as HRESULT // E_NOINTERFACE
        }
    }
}
unsafe extern "system" fn s_add_ref(this: *mut c_void) -> u32 {
    unsafe { (*(this as *const SinkObj)).refs.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 }
}
unsafe extern "system" fn s_release(this: *mut c_void) -> u32 {
    unsafe { (*(this as *const SinkObj)).refs.fetch_sub(1, std::sync::atomic::Ordering::SeqCst).saturating_sub(1) }
}
unsafe extern "system" fn s_ok0(_: *mut c_void) -> HRESULT {
    0
}
unsafe extern "system" fn s_finish(_: *mut c_void, _: HRESULT) -> HRESULT {
    0
}
unsafe extern "system" fn s_pre_rename(_: *mut c_void, _: u32, _: *mut c_void, _: PCWSTR) -> HRESULT {
    0
}
unsafe extern "system" fn s_post_rename(_: *mut c_void, _: u32, _: *mut c_void, _: PCWSTR, _: HRESULT, _: *mut c_void) -> HRESULT {
    0
}
unsafe extern "system" fn s_pre_move(_: *mut c_void, _: u32, _: *mut c_void, _: *mut c_void, _: PCWSTR) -> HRESULT {
    0
}
unsafe extern "system" fn s_post_move(_: *mut c_void, _: u32, _: *mut c_void, _: *mut c_void, _: PCWSTR, _: HRESULT, _: *mut c_void) -> HRESULT {
    0
}
unsafe extern "system" fn s_pre_new(_: *mut c_void, _: u32, _: *mut c_void, _: PCWSTR) -> HRESULT {
    0
}
unsafe extern "system" fn s_post_new(_: *mut c_void, _: u32, _: *mut c_void, _: PCWSTR, _: PCWSTR, _: u32, _: HRESULT, _: *mut c_void) -> HRESULT {
    0
}
unsafe extern "system" fn s_progress(_: *mut c_void, _: u32, _: u32) -> HRESULT {
    0
}
/// The guard, right before the shell touches an item (`judge`): one that is not one of the items
/// sent, or that is no longer the file the plan saw (a junction swapped in above it), is refused.
unsafe extern "system" fn s_pre_delete(this: *mut c_void, flags: u32, item: *mut c_void) -> HRESULT {
    unsafe {
        let me = &*(this as *const SinkObj);
        let path = (!item.is_null()).then(|| shell_path(item)).flatten();
        let refused = judge(path.as_deref(), flags, &me.sent, &ident_now);
        if let Ok(mut v) = me.seen.lock() {
            v.push(Seen { path, flags, refused, post: None });
        }
        if refused.is_some() { REFUSE } else { 0 }
    }
}
unsafe extern "system" fn s_post_delete(this: *mut c_void, flags: u32, item: *mut c_void, hr: HRESULT, made: *mut c_void) -> HRESULT {
    unsafe {
        let path = (!item.is_null()).then(|| shell_path(item)).flatten();
        if let Ok(mut v) = (*(this as *const SinkObj)).seen.lock()
            && let Some(s) = v.iter_mut().rev().find(|s| s.post.is_none() && s.refused.is_none() && s.path == path)
        {
            s.post = Some((hr, !made.is_null(), flags));
        }
        0
    }
}

static SINK_VTBL: SinkVtbl = SinkVtbl {
    query_interface: s_qi,
    add_ref: s_add_ref,
    release: s_release,
    start_operations: s_ok0,
    finish_operations: s_finish,
    pre_rename_item: s_pre_rename,
    post_rename_item: s_post_rename,
    pre_move_item: s_pre_move,
    post_move_item: s_post_move,
    pre_copy_item: s_pre_move,
    post_copy_item: s_post_move,
    pre_delete_item: s_pre_delete,
    post_delete_item: s_post_delete,
    pre_new_item: s_pre_new,
    post_new_item: s_post_new,
    update_progress: s_progress,
    reset_timer: s_ok0,
    pause_timer: s_ok0,
    resume_timer: s_ok0,
};

/// A shell item's file-system path, borrowed (the shell owns `item`).
unsafe fn shell_path(item: *mut c_void) -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    unsafe {
        let v = &**(item as *const *const ShellItemVtbl);
        let mut p: PWSTR = std::ptr::null_mut();
        if (v.get_display_name)(item, SIGDN_FILESYSPATH, &mut p) < 0 || p.is_null() {
            return None;
        }
        let len = (0..).take_while(|&i| *p.add(i) != 0).count();
        use std::os::windows::ffi::OsStringExt;
        let out = PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(p, len)));
        CoTaskMemFree(p as *const _);
        Some(out)
    }
}

/// The flags of the command line's Recycle Bin: the window's (`recycle`) without
/// `FOF_WANTNUKEWARNING`, so the shell never shows its "delete for good?" box to a person who did
/// not ask (a script waits on no dialog). The sink does NOT stop an item too big for the bin (the
/// shell says 0x80 for it too): the command line refuses such an item before
/// the shell is asked (its current size against the bin's free room), and tells each item's fate
/// from `PostDeleteItem` (a copy made in the bin, or not: `deleted_for_good`).
pub fn guarded_flags() -> u32 {
    use windows_sys::Win32::UI::Shell::{FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOCONFIRMMKDIR, FOF_NOERRORUI, FOF_SILENT, FOFX_RECYCLEONDELETE};
    FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOF_NOCONFIRMATION | FOF_NOCONFIRMMKDIR | FOF_NOERRORUI | FOF_SILENT
}

/// The `sent` items to the shell in one operation with `flags`, a progress sink advised that
/// refuses in `PreDeleteItem` (`judge`) an item the shell does not mark for the bin, one that is
/// not one of the sent ones, and one whose identity at that moment is not the plan's (the
/// operation stops there and nothing of that item is deleted), and records each `PostDeleteItem`
/// (its result and whether a copy was made in the bin). Ok: what the sink saw (and whether the
/// operation finished); Err: refused before the shell moved anything.
pub fn recycle_guarded(sent: &[Sent], flags: u32) -> Result<(Vec<Seen>, Result<(), String>), Refusal> {
    let paths: Vec<PathBuf> = sent.iter().map(|s| s.plain.clone()).collect();
    precheck(&paths).map_err(Refusal::before)?;
    let _com = Apartment::enter();
    let sink = SinkObj { vtbl: &SINK_VTBL, refs: std::sync::atomic::AtomicU32::new(1), seen: std::sync::Mutex::new(Vec::new()), sent: sent.to_vec() };
    let finished = {
        let op = create(&windows_sys::Win32::UI::Shell::FileOperation, &IID_IFILEOPERATION).map_err(Refusal::before)?;
        unsafe {
            let v = op.vtbl::<FileOperationVtbl>();
            hr((v.set_operation_flags)(op.0, flags), "Setting up the Recycle Bin").map_err(Refusal::before)?;
            let mut cookie = 0u32;
            hr((v.advise)(op.0, &sink as *const SinkObj as *mut c_void, &mut cookie), "Watching the Recycle Bin").map_err(Refusal::before)?;
            for p in &paths {
                let item = match shell_item(p) {
                    Ok(i) => i,
                    Err(e) => {
                        (v.unadvise)(op.0, cookie);
                        return Err(Refusal::before(e));
                    }
                };
                if let Err(e) = hr((v.delete_item)(op.0, item.0, std::ptr::null_mut()), "Queuing the item") {
                    (v.unadvise)(op.0, cookie);
                    return Err(Refusal::before(e));
                }
            }
            let done = (v.perform_operations)(op.0);
            let mut aborted = 0i32;
            (v.get_any_operations_aborted)(op.0, &mut aborted);
            (v.unadvise)(op.0, cookie);
            if aborted != 0 || done == 0x8027_0000u32 as i32 || done == REFUSE {
                Err("Stopped before everything was moved".to_string())
            } else if done < 0 {
                Err(format!("The Recycle Bin refused ({})", hr_text(done)))
            } else {
                Ok(())
            }
        }
    };
    let seen = sink.seen.into_inner().unwrap_or_else(|e| e.into_inner());
    Ok((seen, finished))
}

fn item_path(item: &Com) -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    unsafe {
        let mut p: PWSTR = std::ptr::null_mut();
        if (item.vtbl::<ShellItemVtbl>().get_display_name)(item.0, SIGDN_FILESYSPATH, &mut p) < 0 || p.is_null() {
            return None;
        }
        let len = (0..).take_while(|&i| *p.add(i) != 0).count();
        use std::os::windows::ffi::OsStringExt;
        let out = PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(p, len)));
        CoTaskMemFree(p as *const _);
        Some(out)
    }
}

/// The folder picker (modal on `owner`), titled `title`. None: cancelled.
pub fn pick_folder(owner: isize, start: Option<&Path>, title: &str) -> Option<PathBuf> {
    use windows_sys::Win32::UI::Shell::FileOpenDialog;
    let _com = Apartment::enter();
    let d = create(&FileOpenDialog, &IID_IFILEDIALOG).ok()?;
    unsafe {
        let v = d.vtbl::<FileDialogVtbl>();
        let mut opts = 0u32;
        (v.get_options)(d.0, &mut opts);
        (v.set_options)(d.0, opts | 0x20 | 0x40 | 0x800 | 0x8); // PICKFOLDERS FORCEFILESYSTEM PATHMUSTEXIST NOCHANGEDIR
        let title = crate::host::wide(title);
        (v.set_title)(d.0, title.as_ptr());
        if let Some(s) = start
            && let Ok(f) = shell_item(s)
        {
            (v.set_folder)(d.0, f.0);
        }
        if (v.show)(d.0, owner) < 0 {
            return None;
        }
        let mut item: *mut c_void = std::ptr::null_mut();
        if (v.get_result)(d.0, &mut item) < 0 {
            return None;
        }
        item_path(&Com(item))
    }
}

/// The save picker for a CSV (modal on `owner`). None: cancelled.
pub fn save_csv(owner: isize, name: &str, start: Option<&Path>) -> Option<PathBuf> {
    use windows_sys::Win32::UI::Shell::FileSaveDialog;
    let _com = Apartment::enter();
    let d = create(&FileSaveDialog, &IID_IFILEDIALOG).ok()?;
    unsafe {
        let v = d.vtbl::<FileDialogVtbl>();
        let mut opts = 0u32;
        (v.get_options)(d.0, &mut opts);
        (v.set_options)(d.0, opts | 0x2 | 0x40 | 0x8); // OVERWRITEPROMPT FORCEFILESYSTEM NOCHANGEDIR
        let (fname, fspec) = (crate::host::wide("CSV (comma separated)"), crate::host::wide("*.csv"));
        let spec = [FilterSpec { name: fname.as_ptr(), spec: fspec.as_ptr() }];
        (v.set_file_types)(d.0, 1, spec.as_ptr());
        let ext = crate::host::wide("csv");
        (v.set_default_extension)(d.0, ext.as_ptr());
        let n = crate::host::wide(name);
        (v.set_file_name)(d.0, n.as_ptr());
        let title = crate::host::wide("Save the scan as CSV");
        (v.set_title)(d.0, title.as_ptr());
        if let Some(s) = start
            && let Ok(f) = shell_item(s)
        {
            (v.set_folder)(d.0, f.0);
        }
        if (v.show)(d.0, owner) < 0 {
            return None;
        }
        let mut item: *mut c_void = std::ptr::null_mut();
        if (v.get_result)(d.0, &mut item) < 0 {
            return None;
        }
        item_path(&Com(item))
    }
}

/// Open a file with its program, or a folder in Explorer.
pub fn open(path: &Path) -> Result<(), String> {
    crate::host::open_path(path)
}

/// Explorer with the item selected in its folder (a drive or the scan's root: opened).
pub fn reveal(path: &Path) -> Result<(), String> {
    let s = path.as_os_str().to_string_lossy();
    let root = s.len() <= 3 && s.ends_with('\\');
    crate::host::reveal(path, !root)
}
