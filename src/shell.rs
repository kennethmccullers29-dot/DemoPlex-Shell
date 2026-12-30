//! What Windows does with files: copying, renaming and deleting with its own questions and undo, the menu of a
//! right click, and small versions of files. COM must be running on the thread that calls these.

use std::cell::RefCell;
use std::collections::HashSet;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, mpsc::Sender};

use windows::Win32::Foundation::{HGLOBAL, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::{InitPropVariantFromStringAsVector, PROPVARIANT, PropVariantToFileTime, PropVariantToUInt64};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Variant::PSTF_UTC;
use windows::Win32::System::WindowsProgramming::{DRIVE_CDROM, DRIVE_NO_ROOT_DIR, DRIVE_REMOTE, DRIVE_REMOVABLE};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{GUID, HRESULT, HSTRING, Interface, PCSTR, PCWSTR, PSTR, PWSTR, Ref, Result, implement, w};

use crate::picture::{self, Picture};
use crate::songs::Info;
use crate::{files, notes, photos, shelf};

unsafe fn text(p: PWSTR) -> String {
    // SAFETY: Windows allocated the text, which ends with a zero. It is copied and freed.
    unsafe {
        let s = String::from_utf16_lossy(p.as_wide());
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

pub fn known(folder: &GUID) -> Option<PathBuf> {
    // SAFETY: a plain call.
    unsafe { SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None).ok().map(|p| text(p).into()) }
}

/// The folder that a path or a name such as "shell:Personal" stands for.
pub fn folder(name: &str) -> Option<PathBuf> {
    // SAFETY: the name lives until the call returns.
    let path: PathBuf = unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(name), None).ok()?;
        text(item.GetDisplayName(SIGDN_FILESYSPATH).ok()?).into()
    };
    path.is_dir().then_some(path)
}

/// The folder that a shortcut leads to.
pub fn target(link: &Path) -> Option<PathBuf> {
    linked(link).filter(|p| p.is_dir())
}

/// Where a link says that it leads. Windows would look for a file that is gone, which can take minutes.
pub fn linked(link: &Path) -> Option<PathBuf> {
    let mut path = vec![0u16; 4096];
    // SAFETY: the text and the buffer live until the calls return.
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(link), STGM_READ).ok()?;
        l.GetPath(&mut path, std::ptr::null_mut(), 0).ok()?;
    }
    let end = path.iter().position(|c| *c == 0)?;
    (end > 0).then(|| OsString::from_wide(&path[..end]).into())
}

/// Opens a file with its program, as a double click would.
pub fn launch(h: isize, path: &Path) {
    let folder = path.parent().map(HSTRING::from).unwrap_or_default();
    // SAFETY: the texts live until the call returns.
    unsafe { ShellExecuteW(Some(HWND(h as _)), PCWSTR::null(), &HSTRING::from(path), PCWSTR::null(), &folder, SW_SHOWNORMAL) };
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sort {
    Disk,
    Removable,
    Disc,
    Network,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Drive {
    pub path: PathBuf,
    pub name: String,
    pub sort: Sort,
    /// Free bytes, unless there is no disc in it.
    pub free: Option<u64>,
}

fn drive_type(path: &Path) -> u32 {
    // SAFETY: the text lives until the call returns.
    path.ancestors().last().map_or(DRIVE_NO_ROOT_DIR, |root| unsafe { GetDriveTypeW(&HSTRING::from(root)) })
}

pub fn drives() -> Vec<Drive> {
    // SAFETY: a plain call.
    let there = unsafe { GetLogicalDrives() };
    let drive = |i: u8| {
        let letter = (b'A' + i) as char;
        let path = PathBuf::from(format!("{letter}:\\"));
        let sort = match drive_type(&path) {
            DRIVE_NO_ROOT_DIR => return None,
            DRIVE_REMOVABLE => Sort::Removable,
            DRIVE_CDROM => Sort::Disc,
            DRIVE_REMOTE => Sort::Network,
            _ => Sort::Disk,
        };
        let (root, mut free, mut name) = (HSTRING::from(path.as_path()), 0, [0u16; 128]);
        // SAFETY: Windows writes no more than fits into the buffers.
        let (free, named) = unsafe {
            (GetDiskFreeSpaceExW(&root, Some(&mut free), None, None).ok().map(|_| free), GetVolumeInformationW(&root, Some(&mut name), None, None, None, None).is_ok())
        };
        let end = name.iter().position(|c| *c == 0).unwrap_or(0);
        let name = match String::from_utf16_lossy(&name[..end]) {
            n if named && !n.is_empty() => n,
            _ => match sort {
                Sort::Disk => "Disk".into(),
                Sort::Removable => "Removable disk".into(),
                Sort::Disc => "Disc drive".into(),
                Sort::Network => "Network drive".into(),
            },
        };
        Some(Drive { path, name: format!("{name} ({letter}:)"), sort, free })
    };
    (0..26).filter(|i| there & 1 << i != 0).filter_map(drive).collect()
}

/// Calls `changed` whenever something in the folder changes, or also in those in it if `deep`, until it returns `false`. Then, or if there is nothing to
/// watch, this returns. It also asks once a second whether to go on, with `false`.
pub fn watch(folder: &Path, deep: bool, mut changed: impl FnMut(bool) -> bool) {
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::System::Threading::WaitForSingleObject;
    // Watching would keep the user from taking it out.
    if drive_type(folder) == DRIVE_REMOVABLE {
        return;
    }
    let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE;
    // SAFETY: the handle is closed at the end.
    unsafe {
        let Ok(h) = FindFirstChangeNotificationW(&HSTRING::from(folder), deep, what) else { return };
        // Something may have changed before.
        let mut go = changed(true);
        while go {
            let news = WaitForSingleObject(h, 1000) == WAIT_OBJECT_0;
            if news {
                // Changes come in crowds.
                std::thread::sleep(std::time::Duration::from_millis(300));
                if FindNextChangeNotification(h).is_err() {
                    break;
                }
            }
            go = changed(news);
        }
        let _ = FindCloseChangeNotification(h);
    }
}

/// The menu that Windows has for these files.
unsafe fn menu_of(files: &[PathBuf]) -> Result<IContextMenu> {
    // SAFETY: the ids are freed after their last use.
    unsafe {
        let mut ids: Vec<*const ITEMIDLIST> = Vec::new();
        let result = (|| {
            for f in files {
                let mut id = std::ptr::null_mut();
                SHParseDisplayName(&HSTRING::from(f.as_path()), None, &mut id, 0, None)?;
                ids.push(id);
            }
            SHCreateShellItemArrayFromIDLists(&ids)?.BindToHandler(None, &BHID_SFUIObject)
        })();
        ids.iter().for_each(|id| CoTaskMemFree(Some(id.cast())));
        result
    }
}

/// The menu that Windows has for the empty place in a folder.
unsafe fn menu_in(h: HWND, folder: &Path) -> Result<IContextMenu> {
    // SAFETY: the text lives until the call returns.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(folder), None)?;
        item.BindToHandler::<_, IShellFolder>(None, &BHID_SFObject)?.CreateViewObject(h)
    }
}

const FIRST: u32 = 1;
const PASTE: u32 = 0x8001;
const UNDO: u32 = 0x8002;

unsafe fn invoke(menu: &IContextMenu, h: HWND, verb: PCSTR) -> Result<()> {
    let info = CMINVOKECOMMANDINFO { cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32, hwnd: h, lpVerb: verb, nShow: SW_SHOWNORMAL.0, ..Default::default() };
    // SAFETY: `info` and the verb live until the call returns.
    unsafe { menu.InvokeCommand(&info) }
}

/// Does what the menu calls `verb`, such as "copy" or "properties", with these files.
pub fn verb(h: isize, files: &[PathBuf], verb: &str) -> Result<()> {
    let (h, name) = (HWND(h as _), format!("{verb}\0"));
    // SAFETY: the menu is destroyed after its last use.
    unsafe {
        let menu = menu_of(files)?;
        let list = CreatePopupMenu()?;
        let _ = menu.QueryContextMenu(list, 0, FIRST, 0x7fff, CMF_NORMAL);
        let result = invoke(&menu, h, PCSTR(name.as_ptr()));
        let _ = DestroyMenu(list);
        result
    }
}

thread_local! {
    /// The open menu, which draws some of its entries itself.
    static OPEN: RefCell<Option<IContextMenu3>> = const { RefCell::new(None) };
}

unsafe extern "system" fn menu_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    let open = OPEN.with_borrow(|o| o.clone());
    if let (WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR, Some(open)) = (m, open) {
        let mut result = LRESULT(0);
        // SAFETY: these are the arguments that belong to the message.
        if unsafe { open.HandleMenuMsg2(m, w, l, Some(&mut result)) }.is_ok() {
            return if m == WM_MENUCHAR { result } else { LRESULT((m != WM_INITMENUPOPUP) as isize) };
        }
    }
    // SAFETY: as above.
    unsafe { DefSubclassProc(h, m, w, l) }
}

/// Shows a menu of Windows at the pointer, and returns which of the items was picked. One without a name is a line.
pub fn choose(h: isize, items: &[(&str, bool)]) -> Option<usize> {
    let h = HWND(h as _);
    // SAFETY: the menu is destroyed after its last use, and the names live until they are copied.
    unsafe {
        let list = CreatePopupMenu().ok()?;
        for (n, (name, on)) in items.iter().enumerate() {
            let flags = if name.is_empty() { MF_SEPARATOR } else if *on { MF_CHECKED } else { MF_STRING };
            let _ = AppendMenuW(list, flags, n + 1, &HSTRING::from(*name));
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // Otherwise a click elsewhere would not close it.
        let _ = SetForegroundWindow(h);
        let id = TrackPopupMenuEx(list, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, p.x, p.y, h, None).0;
        let _ = DestroyMenu(list);
        (id > 0).then(|| id as usize - 1)
    }
}

/// Shows the menu of Windows for `files`, or without any for the folder, at a point in pixels of the window. Returns
/// the verbs that are up to us: "rename", "delete", "properties", "paste", "undo", and "open" for folders.
pub fn popup(h: isize, folder: &Path, files: &[PathBuf], at: (i32, i32), can_undo: bool) -> Result<Option<&'static str>> {
    let h = HWND(h as _);
    // SAFETY: the menu is destroyed and `menu_proc` removed after their last use. The buffer has the size that is told.
    unsafe {
        let menu = if files.is_empty() { menu_in(h, folder)? } else { menu_of(files)? };
        let list = CreatePopupMenu()?;
        menu.QueryContextMenu(list, 0, FIRST, 0x7fff, CMF_NORMAL | if files.len() == 1 { CMF_CANRENAME } else { 0 }).ok()?;
        // The menu of a folder has no words for these.
        if files.is_empty() {
            let gray = |on| if on { MF_BYPOSITION } else { MF_BYPOSITION | MF_GRAYED };
            InsertMenuW(list, 0, gray(can_paste()), PASTE as usize, w!("&Paste"))?;
            InsertMenuW(list, 1, gray(can_undo), UNDO as usize, w!("&Undo"))?;
            InsertMenuW(list, 2, MF_BYPOSITION | MF_SEPARATOR, 0, None)?;
        }
        OPEN.set(menu.cast().ok());
        let _ = SetWindowSubclass(h, Some(menu_proc), 2, 0);
        let mut p = POINT { x: at.0, y: at.1 };
        let _ = ClientToScreen(h, &mut p);
        let id = TrackPopupMenuEx(list, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, p.x, p.y, h, None).0 as u32;
        let _ = RemoveWindowSubclass(h, Some(menu_proc), 2);
        OPEN.set(None);
        let mut result = Ok(None);
        if id == PASTE {
            result = Ok(Some("paste"));
        } else if id == UNDO {
            result = Ok(Some("undo"));
        } else if id >= FIRST {
            let mut name = [0u16; 64];
            let _ = menu.GetCommandString((id - FIRST) as usize, GCS_VERBW, None, PSTR(name.as_mut_ptr().cast()), name.len() as u32);
            let end = name.iter().position(|c| *c == 0).unwrap_or(0);
            result = match String::from_utf16_lossy(&name[..end]).as_str() {
                "rename" => Ok(Some("rename")),
                "delete" => Ok(Some("delete")),
                "properties" => Ok(Some("properties")),
                "paste" if files.len() == 1 && files[0].is_dir() => Ok(Some("paste")),
                "open" if files.len() == 1 && files[0].is_dir() => Ok(Some("open")),
                _ => invoke(&menu, h, PCSTR((id - FIRST) as usize as *const u8)).map(|_| None),
            };
        }
        let _ = DestroyMenu(list);
        result
    }
}

#[derive(Clone, Debug)]
pub enum Job {
    Rename(PathBuf, String),
    /// Makes a folder of this name in that folder.
    Make(PathBuf, String),
    /// Makes an empty file.
    MakeFile(PathBuf, String),
    Copy(Vec<PathBuf>, PathBuf),
    Move(Vec<PathBuf>, PathBuf),
    /// To the Recycle Bin, if the disk has one.
    Delete(Vec<PathBuf>),
}

/// How to undo what happened to a file: it goes back to where it was, or to the Recycle Bin if it is new.
#[derive(Clone, Debug)]
pub struct Back {
    pub now: PathBuf,
    pub was: Option<PathBuf>,
}

/// What a window did, the last at the end. Windows has such a list too, but it holds what other programs did as well.
pub type Past = Arc<Mutex<Vec<Vec<Back>>>>;

/// Told by Windows what became of each file.
#[implement(IFileOperationProgressSink)]
struct Watch {
    /// The files of the job. What is in a folder goes with it.
    files: Vec<PathBuf>,
    /// What was there before, in small letters. Undoing a copy must not delete a folder that it was merged into.
    before: HashSet<String>,
    /// `None` once something can't be undone.
    done: Rc<RefCell<Option<Vec<Back>>>>,
}

fn small_letters(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

fn path_of(item: &IShellItem) -> Option<PathBuf> {
    // SAFETY: a plain call.
    unsafe { item.GetDisplayName(SIGDN_FILESYSPATH).ok().map(|p| text(p).into()) }
}

impl Watch_Impl {
    fn note(&self, from: Option<&IShellItem>, hr: HRESULT, new: Ref<IShellItem>, keeps: bool) -> Result<()> {
        let from = from.and_then(path_of);
        if hr.is_err() || from.as_ref().is_some_and(|f| !self.files.contains(f)) {
            return Ok(());
        }
        let mut done = self.done.borrow_mut();
        match new.as_ref().and_then(path_of) {
            Some(now) if !self.before.contains(&small_letters(&now)) => {
                let was = from.filter(|_| !keeps);
                done.iter_mut().for_each(|d| d.push(Back { now: now.clone(), was: was.clone() }));
            }
            _ => *done = None,
        }
        Ok(())
    }
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Watch_Impl {
    fn PostRenameItem(&self, _: u32, item: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.note(item.as_ref(), hr, new, false)
    }
    fn PostMoveItem(&self, _: u32, item: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.note(item.as_ref(), hr, new, false)
    }
    fn PostCopyItem(&self, _: u32, item: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.note(item.as_ref(), hr, new, true)
    }
    fn PostDeleteItem(&self, _: u32, item: Ref<IShellItem>, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.note(item.as_ref(), hr, new, false)
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.note(None, hr, new, true)
    }
    fn StartOperations(&self) -> Result<()> { Ok(()) }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> { Ok(()) }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> Result<()> { Ok(()) }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> { Ok(()) }
    fn ResetTimer(&self) -> Result<()> { Ok(()) }
    fn PauseTimer(&self) -> Result<()> { Ok(()) }
    fn ResumeTimer(&self) -> Result<()> { Ok(()) }
}

fn item(p: &Path) -> Result<IShellItem> {
    // SAFETY: the text lives until the call returns.
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(p), None) }
}

fn operation(h: isize, more: FILEOPERATION_FLAGS) -> Result<IFileOperation> {
    // SAFETY: plain calls.
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | FOF_WANTNUKEWARNING | FOFX_ADDUNDORECORD | FOFX_RECYCLEONDELETE | more)?;
        op.SetOwnerWindow(HWND(h as _))?;
        Ok(op)
    }
}

/// Lets Windows do it, which asks before it replaces something, shows how far it is, and says what goes wrong.
pub fn work(h: isize, job: &Job, past: &Past) -> Result<()> {
    let (files, to) = match job {
        Job::Copy(f, to) | Job::Move(f, to) => (&f[..], Some(to)),
        Job::Delete(f) => (&f[..], None),
        Job::Rename(p, _) => (std::slice::from_ref(p), None),
        Job::Make(..) | Job::MakeFile(..) => (&[][..], None),
    };
    // A copy beside the file itself gets another name.
    let beside = matches!(job, Job::Copy(..)) && files.iter().all(|f| f.parent() == to.map(|t| &**t));
    let op = operation(h, if beside { FOF_RENAMEONCOLLISION } else { FILEOPERATION_FLAGS(0) })?;
    let items = files.iter().map(|f| item(f)).collect::<Result<Vec<_>>>()?;
    let before = to.and_then(|t| t.read_dir().ok()).into_iter().flatten().flatten().map(|e| small_letters(&e.path())).collect();
    let done = Rc::new(RefCell::new(Some(vec![])));
    let watch: IFileOperationProgressSink = Watch { files: items.iter().filter_map(path_of).collect(), before, done: done.clone() }.into();
    // SAFETY: everything that is passed lives until the calls return.
    let result = unsafe {
        op.Advise(&watch)?;
        match job {
            Job::Rename(_, name) => op.RenameItem(&items[0], &HSTRING::from(name), None)?,
            Job::Make(p, name) => op.NewItem(&item(p)?, FILE_ATTRIBUTE_DIRECTORY.0, &HSTRING::from(name), PCWSTR::null(), None)?,
            Job::MakeFile(p, name) => op.NewItem(&item(p)?, FILE_ATTRIBUTE_NORMAL.0, &HSTRING::from(name), PCWSTR::null(), None)?,
            Job::Copy(_, to) => items.iter().try_for_each(|f| op.CopyItem(f, &item(to)?, PCWSTR::null(), None))?,
            Job::Move(_, to) => items.iter().try_for_each(|f| op.MoveItem(f, &item(to)?, PCWSTR::null(), None))?,
            Job::Delete(_) => items.iter().try_for_each(|f| op.DeleteItem(f, None))?,
        }
        op.PerformOperations()
    };
    let mut past = past.lock().unwrap();
    let done = done.take();
    // What is in the Recycle Bin may come back to where it was.
    let went = |b: &Back| b.was.clone().filter(|_| !small_letters(&b.now).contains("$recycle.bin")).map(|w| (w, b.now.clone()));
    notes::follow(&done.iter().flatten().filter_map(went).collect::<Vec<_>>());
    match done {
        Some(d) if d.is_empty() => {}
        Some(d) => past.push(d),
        // Otherwise Undo would take back something older than what was done last.
        None => past.clear(),
    }
    result
}

/// Takes back what this window did last.
pub fn undo(h: isize, past: &Past) -> Result<()> {
    let Some(last) = past.lock().unwrap().pop() else { return Ok(()) };
    let op = operation(h, FILEOPERATION_FLAGS(0))?;
    let mut any = false;
    // What is gone in the meantime is left out.
    for b in last.iter().rev().filter(|b| b.now.exists()) {
        let now = item(&b.now)?;
        // SAFETY: everything that is passed lives until the calls return.
        unsafe {
            match b.was.as_ref().map(|w| (w.parent(), w.file_name())) {
                Some((Some(folder), Some(name))) => op.MoveItem(&now, &item(folder)?, &HSTRING::from(name), None)?,
                _ => op.DeleteItem(&now, None)?,
            }
        }
        any = true;
    }
    // SAFETY: a plain call. Without anything to do it is an error.
    let result = if any { unsafe { op.PerformOperations() } } else { Ok(()) };
    let back = |b: &Back| b.was.clone().filter(|w| w.exists() && !b.now.exists()).map(|w| (b.now.clone(), w));
    notes::follow(&last.iter().filter_map(back).collect::<Vec<_>>());
    // The Recycle Bin keeps where $Rname was in $Iname.
    for b in &last {
        let note = b.now.file_name().and_then(|n| n.to_str()?.strip_prefix("$R").map(|n| b.now.with_file_name(format!("$I{n}"))));
        if let Some(n) = note.filter(|_| b.was.is_some() && small_letters(&b.now).contains("$recycle.bin") && !b.now.exists()) {
            let _ = std::fs::remove_file(n);
        }
    }
    result
}

/// CF_HDROP
const FILES: u32 = 15;

pub fn can_paste() -> bool {
    // SAFETY: a plain call.
    unsafe { IsClipboardFormatAvailable(FILES) }.is_ok()
}

/// The files on the clipboard, and whether they were cut.
pub fn copied(h: isize) -> Option<(Vec<PathBuf>, bool)> {
    // SAFETY: the clipboard is closed again, and what it gives is only read while it is open.
    unsafe {
        OpenClipboard(Some(HWND(h as _))).ok()?;
        let files = GetClipboardData(FILES).ok().map(|d| {
            let d = HDROP(d.0);
            let path = |n| {
                let mut b = vec![0u16; DragQueryFileW(d, n, None) as usize + 1];
                let len = DragQueryFileW(d, n, Some(&mut b)) as usize;
                PathBuf::from(OsString::from_wide(&b[..len]))
            };
            (0..DragQueryFileW(d, u32::MAX, None)).map(path).collect()
        });
        let cut = GetClipboardData(RegisterClipboardFormatW(w!("Preferred DropEffect"))).ok().is_some_and(|d| {
            let d = HGLOBAL(d.0);
            let effect = GlobalLock(d).cast::<u32>();
            let cut = !effect.is_null() && GlobalSize(d) >= 4 && effect.read_unaligned() & 2 != 0;
            let _ = GlobalUnlock(d);
            cut
        });
        let _ = CloseClipboard();
        Some((files?, cut))
    }
}

/// Files that were cut can be pasted once.
pub fn forget_cut(h: isize) {
    // SAFETY: plain calls.
    unsafe {
        if OpenClipboard(Some(HWND(h as _))).is_ok() {
            let _ = EmptyClipboard();
            let _ = CloseClipboard();
        }
    }
}

/// Held while a file is being written, so that a window that closes doesn't leave a part of one.
pub static WRITES: Mutex<()> = Mutex::new(());

/// Runs `f` on a thread of its own where windows of Windows can open.
pub fn aside(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(|| {
        // SAFETY: once on this thread, and undone at its end.
        unsafe {
            let _ = OleInitialize(None);
            f();
            OleUninitialize();
        }
    });
}

/// What Windows reads out of a photo or a video.
fn facts_of(path: &Path) -> Option<IPropertyStore> {
    if photos::away(&path.metadata().ok()?) {
        return None;
    }
    // SAFETY: the path lives until the call returns.
    unsafe { SHGetPropertyStoreFromParsingName(&HSTRING::from(path), None::<&IBindCtx>, GPS_DEFAULT).ok() }
}

fn taken_in(store: &IPropertyStore) -> Option<u64> {
    let read = |key: &PROPERTYKEY| {
        // SAFETY: the value lives until it has been read.
        let t = unsafe { PropVariantToFileTime(&store.GetValue(key).ok()?, PSTF_UTC).ok()? };
        Some(shelf::local((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64))
    };
    // Cameras that don't know the time say zero, which is 1904 in videos.
    [&PKEY_Photo_DateTaken, &PKEY_Media_DateEncoded].into_iter().find_map(read).filter(|t| *t > shelf::day(1905, 1, 1) * shelf::DAY)
}

/// When a photo or video was taken, in local time, if it says so.
pub fn taken(path: &Path) -> Option<u64> {
    taken_in(&facts_of(path)?)
}

/// A property in words, as Windows shows it.
fn words(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: the value lives until it has been read.
    let words = unsafe { text(PSFormatForDisplayAlloc(key, &store.GetValue(key).ok()?, PDFF_DEFAULT).ok()?) };
    // Windows adds marks for the direction of the text.
    let words = words.replace(|c| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'), "").trim().to_string();
    (!words.is_empty()).then_some(words)
}

/// What a song says about itself. One that says nothing is called as its file.
pub fn song(path: &Path) -> Info {
    let store = facts_of(path);
    let read = |key: &PROPERTYKEY| words(store.as_ref()?, key);
    // SAFETY: the value lives until it has been read.
    let number = |key: &PROPERTYKEY| unsafe { PropVariantToUInt64(&store.as_ref()?.GetValue(key).ok()?).ok() };
    let added = path.metadata().ok().map_or(0, |m| shelf::local(std::os::windows::fs::MetadataExt::creation_time(&m)));
    Info {
        title: read(&PKEY_Title).unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned()),
        artist: read(&PKEY_Music_Artist).unwrap_or_default(),
        album: read(&PKEY_Music_AlbumTitle).unwrap_or_default(),
        whole: read(&PKEY_Music_AlbumArtist).unwrap_or_default(),
        genre: read(&PKEY_Music_Genre).unwrap_or_default(),
        track: number(&PKEY_Music_TrackNumber).unwrap_or(0) as u32,
        length: (number(&PKEY_Media_Duration).unwrap_or(0) / 10_000_000) as u32,
        added,
    }
}

/// Whether the file says when it was taken, and what else it knows about itself.
pub fn facts(path: &Path) -> (bool, Vec<(&'static str, String)>) {
    let Some(store) = facts_of(path) else { return (false, Vec::new()) };
    let read = |key: &PROPERTYKEY| words(&store, key);
    let mut all = Vec::new();
    let film = || Some(format!("{} x {}", read(&PKEY_Video_FrameWidth)?, read(&PKEY_Video_FrameHeight)?));
    all.extend(read(&PKEY_Image_Dimensions).or_else(film).map(|v| ("Dimensions:", v)));
    all.extend(read(&PKEY_Media_Duration).map(|v| ("Length:", v)));
    let (maker, model) = (read(&PKEY_Photo_CameraManufacturer), read(&PKEY_Photo_CameraModel));
    let camera = match (maker, model) {
        // Many models already begin with the name of the maker.
        (Some(a), Some(b)) if !b.to_lowercase().starts_with(&a.to_lowercase()) => Some(format!("{a} {b}")),
        (a, b) => b.or(a),
    };
    all.extend(camera.map(|v| ("Camera:", v)));
    if files::documents::KINDS.contains(&shelf::Kind::of(&path.to_string_lossy())) {
        for (label, key) in [("Author:", &PKEY_Author), ("Pages:", &PKEY_Document_PageCount), ("Comments:", &PKEY_Comment), ("Keywords:", &PKEY_Keywords)] {
            all.extend(read(key).map(|v| (label, v)));
        }
    }
    (taken_in(&store).is_some(), all)
}

/// What a file says about each of these, as Windows shows it. Empty if it says nothing.
pub fn words_in(path: &Path, keys: &[PROPERTYKEY]) -> Vec<String> {
    let store = facts_of(path);
    keys.iter().map(|k| store.as_ref().and_then(|s| words(s, k)).unwrap_or_default()).collect()
}

fn writable(path: &Path) -> Result<IPropertyStore> {
    // SAFETY: the path lives until the call returns.
    unsafe { SHGetPropertyStoreFromParsingName(&HSTRING::from(path), None::<&IBindCtx>, GPS_READWRITE) }
}

/// Whether Windows knows how to read what files with this ending say about themselves.
pub fn looks_into(ending: &str) -> bool {
    // SAFETY: the text lives until the call returns.
    unsafe { PSLookupPropertyHandlerCLSID(&HSTRING::from(ending)) }.is_ok()
}

/// Whether Windows can write a comment into this file. Nothing is written.
pub fn keeps_words(path: &Path) -> bool {
    let can = |s: IPropertyStore| {
        let can: IPropertyStoreCapabilities = s.cast()?;
        // SAFETY: a plain call.
        Ok(unsafe { can.IsPropertyWritable(&PKEY_Comment) } == windows::Win32::Foundation::S_OK)
    };
    writable(path).and_then(can).unwrap_or(false)
}

/// Writes these into the file, all or none. The flag says whether it can be several, with ";" between them.
pub fn put_words(path: &Path, all: &[(PROPERTYKEY, bool, &str)]) -> Result<()> {
    let store = writable(path)?;
    // SAFETY: the values live until they are copied.
    unsafe {
        for (key, several, text) in all {
            let mut value = match (text.is_empty(), several) {
                (true, _) => PROPVARIANT::default(),
                (_, true) => InitPropVariantFromStringAsVector(&HSTRING::from(*text))?,
                _ => PROPVARIANT::from(*text),
            };
            if !text.is_empty() {
                PSCoerceToCanonicalValue(key, &mut value)?;
            }
            store.SetValue(key, &value)?;
        }
        store.Commit()
    }
}

/// Asks for a folder.
pub fn pick_folder(owner: isize) -> Option<PathBuf> {
    // SAFETY: plain calls. An error is a cancelled dialog.
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        d.Show((owner != 0).then_some(HWND(owner as _))).ok()?;
        Some(text(d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?).into())
    }
}

/// Asks for songs.
pub fn pick_songs(owner: isize) -> Vec<PathBuf> {
    pick(owner, w!("Add music"), Some((w!("Music"), w!("*.mp3;*.flac;*.wav;*.m4a;*.aac;*.ogg;*.opus;*.wma;*.aiff"))))
}

fn pick(owner: isize, title: PCWSTR, only: Option<(PCWSTR, PCWSTR)>) -> Vec<PathBuf> {
    // SAFETY: plain calls, and the texts live until the dialog is gone. An error is a cancelled dialog.
    let picked = || unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        d.SetOptions(FOS_ALLOWMULTISELECT | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST)?;
        d.SetTitle(title)?;
        if let Some((name, spec)) = only {
            d.SetFileTypes(&[Common::COMDLG_FILTERSPEC { pszName: name, pszSpec: spec }])?;
        }
        d.Show((owner != 0).then_some(HWND(owner as _)))?;
        let all = d.GetResults()?;
        (0..all.GetCount()?).map(|i| Ok(text(all.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?).into())).collect::<Result<Vec<_>>>()
    };
    picked().unwrap_or_else(|e| {
        if e.code() != windows::Win32::Foundation::ERROR_CANCELLED.to_hresult() {
            eprintln!("can't ask for files: {e}");
        }
        Vec::new()
    })
}

/// Asks for files of any kind.
pub fn pick_files(owner: isize) -> Vec<PathBuf> {
    pick(owner, w!("Attach files"), None)
}

pub fn pick_picture(owner: isize) -> Option<PathBuf> {
    pick(owner, w!("Choose a picture"), Some((w!("Pictures"), w!("*.jpg;*.jpeg;*.png;*.gif;*.bmp;*.webp;*.heic")))).pop()
}

/// What programs call this kind of file: "image/png".
pub fn mime(path: &Path) -> String {
    let (mut kind, mut n) = ([0u16; 256], 256);
    let ending = HSTRING::from(format!(".{}", path.extension().unwrap_or_default().to_string_lossy()));
    // SAFETY: `n` is the size of the buffer, and becomes the length of the text with its zero.
    let found = unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_CONTENTTYPE, &ending, PCWSTR::null(), Some(PWSTR(kind.as_mut_ptr())), &mut n) };
    let kind = String::from_utf16_lossy(&kind[..(n as usize).saturating_sub(1).min(255)]);
    let good = found.is_ok() && kind.split('/').count() == 2 && kind.bytes().all(|b| b.is_ascii_alphanumeric() || b"/.+-".contains(&b));
    if good { kind } else { "application/octet-stream".into() }
}

/// The program that opens files with this ending.
pub fn program(ending: &str) -> Option<String> {
    let (mut name, mut n) = ([0u16; 256], 256);
    // SAFETY: `n` is the size of the buffer, and becomes the length of the text with its zero.
    let found = unsafe { AssocQueryStringW(ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_FRIENDLYAPPNAME, &HSTRING::from(format!(".{ending}")), PCWSTR::null(), Some(PWSTR(name.as_mut_ptr())), &mut n) };
    found.is_ok().then(|| String::from_utf16_lossy(&name[..(n as usize).saturating_sub(1).min(255)]))
}

/// What Windows calls files with this name: "Text Document".
pub fn type_name(name: &str, folder: bool) -> String {
    let mut info = SHFILEINFOW::default();
    let what = if folder { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    // SAFETY: `info` has the size that is told. Windows only looks at the name.
    unsafe { SHGetFileInfoW(&HSTRING::from(name), what, Some(&mut info), size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES) };
    let end = info.szTypeName.iter().position(|c| *c == 0).unwrap_or(0);
    String::from_utf16_lossy(&info.szTypeName[..end])
}

/// Files whose small version is wanted, with its size in pixels. The last one is wanted most.
pub type Wanted = Arc<(Mutex<Vec<(PathBuf, i32)>>, Condvar)>;

pub struct Small {
    pub path: PathBuf,
    pub size: i32,
    /// The picture, and whether it shows what is in the file, which gets a frame.
    pub picture: Option<(Picture, bool)>,
}

/// Makes small versions on threads of their own, for as long as the process runs.
pub fn previews(wanted: Wanted, to: Sender<Small>, wake: impl Fn() + Clone + Send + 'static) {
    for _ in 0..3 {
        let (wanted, to, wake) = (wanted.clone(), to.clone(), wake.clone());
        std::thread::spawn(move || {
            // SAFETY: once on this thread.
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            loop {
                let (list, more) = &*wanted;
                let mut list = more.wait_while(list.lock().unwrap(), |l| l.is_empty()).unwrap();
                let Some((path, size)) = list.pop() else { continue };
                drop(list);
                let read = |flags| picture::from_path(&path, size, flags);
                // Right after the start, Windows may not have its icons ready.
                let icon = || {
                    (0..5).find_map(|n| {
                        std::thread::sleep(std::time::Duration::from_millis(n * 60));
                        read(SIIGBF_ICONONLY)
                    })
                };
                // A program has no picture of what is in it.
                let program = path.starts_with("shell:AppsFolder") || path.starts_with(crate::files::panel::ALL);
                let picture = (!program).then(|| read(SIIGBF_THUMBNAILONLY)).flatten().map(|p| (p, !path.is_dir())).or_else(|| Some((icon()?, false)));
                if to.send(Small { path, size, picture }).is_err() {
                    return;
                }
                wake();
            }
        });
    }
}

/// Whether the user has turned off animations in the settings of Windows.
pub fn still() -> bool {
    let mut moves = 1i32;
    // SAFETY: this setting is a BOOL. If it can't be read, it stays on.
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut moves).cast()), Default::default()) };
    moves == 0
}
