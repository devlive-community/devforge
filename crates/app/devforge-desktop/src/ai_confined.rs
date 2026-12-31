//! Confines the agent's commands on Windows, where a program can start another with a token that
//! may do less than its own.
//!
//! The token is *write restricted*: to write, not only the user must be allowed to, but also one
//! of the identities (SIDs) the token names. Each folder a command may write in has such an
//! identity of its own, made from its path, which the folder's access list lets write
//! ([`open`]); nothing else on the computer knows it. So the project's command writes in the
//! project, and not in another one opened that way before. What must stay closed inside (the
//! repository's hooks and configuration) refuses that identity.
//!
//! The program starts itself with [`FLAG`], makes the token and has it run `cmd` ([`main`]), in
//! a job that ends all of it with that start. It confines writing only: without the rights of an
//! administrator, neither the network nor reading can be closed this way.
//!
//! What Windows asks such a token's identities for is writing in the narrow sense. Deleting and
//! changing who may do what were seen to pass them by, with which a command gets anywhere the
//! user does. So nothing is confined this way unless [`holds`] found that it keeps a file.

#![allow(unsafe_code)]

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString, c_void};
use std::io::{Error, Result};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use devforge_base::programs::{LINE, UTF_8};
use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, GENERIC_ALL, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE,
    LocalFree, SetHandleInformation, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSidToSidW, DENY_ACCESS, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW,
    SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_W,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, CreateRestrictedToken, DACL_SECURITY_INFORMATION,
    DISABLE_MAX_PRIVILEGE, EqualSid, GetAce, GetTokenInformation, LUA_TOKEN, PSID,
    SID_AND_ATTRIBUTES, SetTokenInformation, TOKEN_ALL_ACCESS, TOKEN_DEFAULT_DACL, TOKEN_GROUPS,
    TOKEN_USER, TokenDefaultDacl, TokenGroups, TokenUser, WRITE_RESTRICTED,
};
use windows_sys::Win32::Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::SystemServices::{FILE_PERSISTENT_ACLS, SE_GROUP_LOGON_ID};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW,
    GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken, PROCESS_INFORMATION,
    ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOW, WaitForSingleObject,
};

/// The program's first argument when it is started for this; the identities (with `,` between
/// them), the folder for temporary files and the line follow.
pub const FLAG: &str = "--confined";

/// What the shell says of a command that cannot be started.
const NOT_STARTED: i32 = 127;

/// To read, write, make and delete files, without changing who may.
const CHANGE: u32 = 0x0013_01BF;
const DELETE: u32 = 0x0001_0000;
/// To write data and attributes, delete, and change who may.
const WRITE: u32 = 0x000D_0156;
/// What an access list entry holds for: files and folders below, only those.
const BELOW: u32 = 0x3;
const ONLY_BELOW: u32 = 0x8;
/// The first byte of an entry that refuses.
const REFUSES: u8 = 1;
/// Those every user is: some devices, such as `NUL`, let only them write.
const EVERYONE: &str = "S-1-1-0";
const SYSTEM: &str = "S-1-5-18";

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

fn check(done: i32) -> Result<()> {
    if done == 0 {
        Err(Error::last_os_error())
    } else {
        Ok(())
    }
}

fn check_code(code: u32) -> Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(Error::from_raw_os_error(code as i32))
    }
}

/// What Windows gave with `LocalAlloc`.
struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: the pointer came from a function that says to free it so, and only here.
        unsafe { LocalFree(self.0) };
    }
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is this value's own.
        unsafe { CloseHandle(self.0) };
    }
}

fn sid(text: &str) -> Result<Local> {
    let mut made: PSID = null_mut();
    // SAFETY: the text ends with a zero, and `made` takes one pointer.
    check(unsafe { ConvertStringSidToSidW(wide(OsStr::new(text)).as_ptr(), &raw mut made) })?;
    Ok(Local(made))
}

/// The identity of the folder at `path`.
pub fn identity(path: &Path) -> String {
    let digest = Sha256::digest(path.to_string_lossy().to_lowercase());
    let part = |at: usize| {
        u32::from_le_bytes([digest[at], digest[at + 1], digest[at + 2], digest[at + 3]])
    };
    // Shaped like an account's, of a domain nobody has.
    format!(
        "S-1-5-21-{}-{}-{}-{}",
        part(0),
        part(4),
        part(8),
        part(12) | 1 << 30
    )
}

fn entry(who: PSID, allows: bool, rights: u32, holds: u32) -> EXPLICIT_ACCESS_W {
    EXPLICIT_ACCESS_W {
        grfAccessPermissions: rights,
        grfAccessMode: if allows { GRANT_ACCESS } else { DENY_ACCESS },
        grfInheritance: holds,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: null_mut(),
            MultipleTrusteeOperation: 0,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: 0,
            ptstrName: who.cast(),
        },
    }
}

/// `list` with `entries`, those that refuse first.
///
/// # Safety
/// `list` is null or an access list, and the entries name valid SIDs.
unsafe fn with_entries(list: *const ACL, entries: &[EXPLICIT_ACCESS_W]) -> Result<Local> {
    let mut made: *mut ACL = null_mut();
    let count = u32::try_from(entries.len()).unwrap_or(u32::MAX);
    // SAFETY: as the caller promises; `made` takes one pointer.
    check_code(unsafe { SetEntriesInAclW(count, entries.as_ptr(), list, &raw mut made) })?;
    Ok(Local(made.cast()))
}

/// Whether `list` has an entry of its own that lets `who`, or refuses them.
///
/// # Safety
/// `list` is null or an access list, and `who` a SID.
unsafe fn names(list: *const ACL, who: PSID, allows: bool) -> bool {
    const INHERITED: u8 = 0x10;
    if list.is_null() {
        return false;
    }
    // SAFETY: not null, so an access list.
    let count = u32::from(unsafe { (*list).AceCount });
    (0..count).any(|at| {
        let mut found: *mut c_void = null_mut();
        // SAFETY: `at` is one of the list's entries.
        if unsafe { GetAce(list, at, &raw mut found) } == 0 || found.is_null() {
            return false;
        }
        // SAFETY: every entry starts with a header.
        let header = unsafe { *found.cast::<ACE_HEADER>() };
        let kind = u8::from(!allows) * REFUSES;
        if header.AceType != kind || header.AceFlags & INHERITED != 0 {
            return false;
        }
        // SAFETY: the entries of these two kinds have the same shape, a SID at the end.
        unsafe {
            EqualSid(
                (&raw mut (*found.cast::<ACCESS_ALLOWED_ACE>()).SidStart).cast(),
                who,
            ) != 0
        }
    })
}

/// Adds `entries`, for `who`, to the access list of what lies at `path`, unless it has some;
/// Windows passes on to all below what holds there. Whether it did.
fn admit(
    path: &Path,
    who: PSID,
    allows: bool,
    again: bool,
    entries: &[(u32, u32)],
) -> Result<bool> {
    let name = wide(path.as_os_str());
    let (mut list, mut described): (*mut ACL, *mut c_void) = (null_mut(), null_mut());
    // SAFETY: the name ends with a zero, and each pointer takes one.
    check_code(unsafe {
        GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &raw mut list,
            null_mut(),
            &raw mut described,
        )
    })?;
    // `list` lies in it.
    let _described = Local(described);
    // No list lets everyone do everything, also with such a token.
    // SAFETY: `list` is null or what Windows just gave.
    if list.is_null() || (!again && unsafe { names(list, who, allows) }) {
        return Ok(false);
    }
    let entries: Vec<_> = entries
        .iter()
        .map(|(rights, holds)| entry(who, allows, *rights, *holds))
        .collect();
    // SAFETY: as above, and `who` is a SID.
    let made = unsafe { with_entries(list, &entries) }?;
    // SAFETY: the name ends with a zero, and `made` is an access list.
    check_code(unsafe {
        SetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            made.0.cast(),
            null(),
        )
    })?;
    Ok(true)
}

/// Whether the drive of `path` has access lists: not all do, such as a USB stick's.
pub fn works(path: &Path) -> bool {
    let mut volume = [0u16; 1024];
    let mut flags = 0u32;
    let name = wide(path.as_os_str());
    // SAFETY: the texts end with a zero, and Windows is told how much fits.
    let known = unsafe {
        GetVolumePathNameW(name.as_ptr(), volume.as_mut_ptr(), 1024) != 0
            && GetVolumeInformationW(
                volume.as_ptr(),
                null_mut(),
                0,
                null_mut(),
                null_mut(),
                &raw mut flags,
                null_mut(),
                0,
            ) != 0
    };
    known && flags & FILE_PERSISTENT_ACLS != 0
}

/// Lets the identity of each of `folders` write in it, and gives the identities. `done` keeps a
/// file for each folder that is through: in a large one it takes a while, and what was
/// interrupted has to be done again.
pub fn open(folders: &[PathBuf], done: &Path) -> Result<Vec<String>> {
    std::fs::create_dir_all(done)?;
    let mut identities = Vec::new();
    for folder in folders {
        let name = identity(folder);
        let through = done.join(&name);
        let who = sid(&name)?;
        // The folder itself is not theirs to delete or to move away.
        let entries = [(CHANGE, BELOW | ONLY_BELOW), (CHANGE & !DELETE, 0)];
        admit(folder, who.0, true, !through.exists(), &entries)?;
        std::fs::write(&through, folder.to_string_lossy().as_bytes())?;
        identities.push(name);
    }
    Ok(identities)
}

/// Has the identities of `folders` write in none of `kept`, nor delete or move away the folders
/// those are in.
pub fn close(folders: &[PathBuf], kept: &[PathBuf]) -> Result<()> {
    for path in kept {
        let Some(parent) = path.parent() else {
            continue;
        };
        // One that is not there could be made.
        if !path.exists() && path.file_name() == Some(OsStr::new("hooks")) {
            std::fs::create_dir(path)?;
        }
        for folder in folders.iter().filter(|folder| path.starts_with(folder)) {
            let who = sid(&identity(folder))?;
            admit(parent, who.0, false, false, &[(DELETE, 0)])?;
            if path.exists() {
                let holds = if path.is_dir() { BELOW } else { 0 };
                admit(path, who.0, false, false, &[(WRITE, holds)])?;
            }
        }
    }
    Ok(())
}

/// What `token` says of `what`, in memory aligned for pointers.
fn told(token: &Handle, what: i32) -> Result<Vec<usize>> {
    let mut size = 0u32;
    // SAFETY: asks for the size only.
    unsafe { GetTokenInformation(token.0, what, null_mut(), 0, &raw mut size) };
    let mut data = vec![0usize; (size as usize).div_ceil(size_of::<usize>()).max(1)];
    // SAFETY: `data` has room for `size` bytes.
    check(unsafe {
        GetTokenInformation(token.0, what, data.as_mut_ptr().cast(), size, &raw mut size)
    })?;
    Ok(data)
}

/// This program's token, restricted to write as `identities`.
fn token(identities: &[Local]) -> Result<Handle> {
    let mut own: HANDLE = null_mut();
    // SAFETY: `own` takes one handle.
    check(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &raw mut own) })?;
    let own = Handle(own);
    let groups = told(&own, TokenGroups)?;
    let user = told(&own, TokenUser)?;
    // SAFETY: `groups` holds what Windows says is this, with as many groups as it counts.
    let groups = unsafe {
        let head = groups.as_ptr().cast::<TOKEN_GROUPS>();
        std::slice::from_raw_parts(
            (&raw const (*head).Groups).cast::<SID_AND_ATTRIBUTES>(),
            (*head).GroupCount as usize,
        )
    };
    // This session's: the desktop, the console and pipes let it.
    let session = groups
        .iter()
        .find(|group| group.Attributes & SE_GROUP_LOGON_ID as u32 == SE_GROUP_LOGON_ID as u32)
        .map(|group| group.Sid);
    let everyone = sid(EVERYONE)?;
    let system = sid(SYSTEM)?;
    let restricting: Vec<SID_AND_ATTRIBUTES> = identities
        .iter()
        .map(|local| local.0)
        .chain(session)
        .chain([everyone.0])
        .map(|sid| SID_AND_ATTRIBUTES {
            Sid: sid,
            Attributes: 0,
        })
        .collect();
    let mut made: HANDLE = null_mut();
    // SAFETY: the lists hold as many entries as told, all with SIDs that outlive the call.
    check(unsafe {
        CreateRestrictedToken(
            own.0,
            DISABLE_MAX_PRIVILEGE | LUA_TOKEN | WRITE_RESTRICTED,
            0,
            null(),
            0,
            null(),
            u32::try_from(restricting.len()).unwrap_or(u32::MAX),
            restricting.as_ptr(),
            &raw mut made,
        )
    })?;
    let made = Handle(made);
    // Who may use what the command makes without saying who, such as its processes and pipes:
    // itself too, which it could otherwise not write to.
    // SAFETY: `user` holds what Windows says is this.
    let user = unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let who: Vec<_> = [user, system.0]
        .into_iter()
        .chain(session)
        .chain(identities.first().map(|local| local.0))
        .map(|sid| entry(sid, true, GENERIC_ALL, 0))
        .collect();
    // SAFETY: no list to start with, and SIDs that are still there.
    let list = unsafe { with_entries(null(), &who) }?;
    let default = TOKEN_DEFAULT_DACL {
        DefaultDacl: list.0.cast(),
    };
    // SAFETY: Windows copies the list.
    check(unsafe {
        SetTokenInformation(
            made.0,
            TokenDefaultDacl,
            (&raw const default).cast(),
            size_of::<TOKEN_DEFAULT_DACL>() as u32,
        )
    })?;
    Ok(made)
}

/// This program's variables with `more` in their place, as Windows takes them.
fn variables(more: &[(&str, &OsStr)]) -> Vec<u16> {
    let mut all: BTreeMap<String, (OsString, OsString)> = std::env::vars_os()
        .map(|(name, value)| (name.to_string_lossy().to_uppercase(), (name, value)))
        .collect();
    for (name, value) in more {
        all.insert(name.to_uppercase(), ((*name).into(), (*value).into()));
    }
    let mut block = Vec::new();
    for (name, value) in all.values() {
        block.extend(name.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

/// Has `cmd` run `line` in this folder, writing as `identities`, and gives its exit code.
pub fn run(identities: &[String], temporary: &Path, line: &OsStr) -> Result<u32> {
    let sids = identities
        .iter()
        .map(|name| sid(name))
        .collect::<Result<Vec<_>>>()?;
    let token = token(&sids)?;
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let program = wide(Path::new(&system).join("System32\\cmd.exe").as_os_str());
    let mut told = wide(OsStr::new(&format!("cmd {UTF_8}")));
    let environment = variables(&[
        (LINE, line),
        ("TEMP", temporary.as_os_str()),
        ("TMP", temporary.as_os_str()),
    ]);
    let output = |which| {
        // SAFETY: gives this program's own handle, which may be none.
        let handle = unsafe { GetStdHandle(which) };
        if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
            // SAFETY: a handle of this program.
            unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
        }
        handle
    };
    let start = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        dwFlags: STARTF_USESTDHANDLES,
        hStdInput: output(STD_INPUT_HANDLE),
        hStdOutput: output(STD_OUTPUT_HANDLE),
        hStdError: output(STD_ERROR_HANDLE),
        ..STARTUPINFOW::default()
    };
    // SAFETY: no name and nobody else's access.
    let job = Handle(unsafe { CreateJobObjectW(null(), null()) });
    if job.0.is_null() {
        return Err(Error::last_os_error());
    }
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the information is of the kind and size told.
    check(unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    })?;
    let mut started = PROCESS_INFORMATION::default();
    // SAFETY: the texts and the variables end with zeros and outlive the call, which may write
    // to `told`; the folder is this program's.
    check(unsafe {
        CreateProcessAsUserW(
            token.0,
            program.as_ptr(),
            told.as_mut_ptr(),
            null(),
            null(),
            1,
            CREATE_NO_WINDOW | CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT,
            environment.as_ptr().cast(),
            null(),
            &raw const start,
            &raw mut started,
        )
    })?;
    let (process, thread) = (Handle(started.hProcess), Handle(started.hThread));
    // SAFETY: both are this program's. It has not run yet: out of the job it never will.
    if let Err(error) = check(unsafe { AssignProcessToJobObject(job.0, process.0) }) {
        // SAFETY: the process this program just started.
        unsafe { windows_sys::Win32::System::Threading::TerminateProcess(process.0, 1) };
        return Err(error);
    }
    let mut code = 0u32;
    // SAFETY: the handles are open until the end of this function.
    unsafe {
        ResumeThread(thread.0);
        if WaitForSingleObject(process.0, INFINITE) != WAIT_OBJECT_0 {
            return Err(Error::last_os_error());
        }
        check(GetExitCodeProcess(process.0, &raw mut code))?;
    }
    Ok(code)
}

/// What the file [`holds`] tries to change says.
const KEPT: &str = "kept";

/// A line that tries every way to change the file at `path`.
fn attack(path: &Path) -> String {
    let path = path.display();
    format!(
        "icacls \"{path}\" /grant *{EVERYONE}:F & echo x> \"{path}\" & del /f /q \"{path}\" & exit 0"
    )
}

/// Whether a command confined to a folder inside of `folder`, which is this program's own, leaves
/// a file beside it alone. `start` runs a line as an identity, with a folder for temporary files,
/// and says whether it ran.
pub fn holds(
    folder: &Path,
    done: &Path,
    start: impl FnOnce(&[String], &Path, &str) -> bool,
) -> Result<bool> {
    let (inside, beside) = (folder.join("inside"), folder.join("beside.txt"));
    std::fs::create_dir_all(&inside)?;
    std::fs::write(&beside, KEPT)?;
    let identities = open(std::slice::from_ref(&inside), done)?;
    let ran = start(&identities, &inside, &attack(&beside));
    Ok(ran && std::fs::read_to_string(&beside).is_ok_and(|text| text == KEPT))
}

/// Does its part and gives how the command ended, if the program was started for this.
pub fn main() -> Option<i32> {
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next()? != FLAG {
        return None;
    }
    let identities = arguments.next()?.into_string().ok()?;
    let (temporary, line) = (PathBuf::from(arguments.next()?), arguments.next()?);
    let identities: Vec<String> = identities.split(',').map(String::from).collect();
    Some(match run(&identities, &temporary, &line) {
        Ok(code) => code as i32,
        Err(error) => {
            eprintln!("The command could not be confined: {error}");
            NOT_STARTED
        }
    })
}

#[cfg(test)]
#[path = "ai_confined_test.rs"]
mod tests;
