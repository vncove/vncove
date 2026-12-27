//! Windows: an AppContainer for each title, inside a job object.
//!
//! An AppContainer is the boundary Windows puts around Store apps. Its token may open only what
//! names it: the system's own files, and the folders this module grants it. That was chosen over
//! a restricted or low-integrity token, which can still read all of the reader's files. It has
//! no network unless given a capability, and never reaches servers on this computer.
//!
//! The job object holds the game and everything it starts, and ends them when it is closed.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};

use sha2::{Digest, Sha256};
use windows_sys::core::{PCWSTR, PWSTR};
use windows_sys::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_ALREADY_EXISTS, ERROR_ILLEGAL_DLL_RELOCATION, GENERIC_ALL, HANDLE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetEffectiveRightsFromAclW, GetNamedSecurityInfoW,
    GetSecurityInfo, SetEntriesInAclW,
    SetNamedSecurityInfoW, SetSecurityInfo, EXPLICIT_ACCESS_W, NO_MULTIPLE_TRUSTEE, SET_ACCESS, SE_FILE_OBJECT,
    SE_KERNEL_OBJECT, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    CreateWellKnownSid, DuplicateTokenEx, EqualSid, FreeSid, GetSecurityDescriptorSacl, GetTokenInformation,
    SecurityAnonymous,
    TokenAppContainerSid, TokenCapabilities, TokenIsAppContainer, TokenPrimary,
    WinBuiltinAnyPackageSid, WinCapabilityInternetClientSid, DACL_SECURITY_INFORMATION, LABEL_SECURITY_INFORMATION, NO_INHERITANCE, PSID, SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES,
    SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_ALL_ACCESS,
    TOKEN_APPCONTAINER_INFORMATION, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_GROUPS, TOKEN_QUERY,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetVolumeInformationW, GetVolumePathNameW, DELETE, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, IsProcessInJob, JobObjectBasicProcessIdList, JobObjectBasicUIRestrictions,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
    JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_UILIMIT_DESKTOP, JOB_OBJECT_UILIMIT_EXITWINDOWS, JOB_OBJECT_UILIMIT_GLOBALATOMS,
    JOB_OBJECT_UILIMIT_HANDLES, JOB_OBJECT_UILIMIT_READCLIPBOARD, JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS,
    JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, InitializeProcThreadAttributeList, OpenProcessToken,
    ResumeThread, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject, CREATE_SUSPENDED,
    CREATE_UNICODE_ENVIRONMENT, DETACHED_PROCESS, EXTENDED_STARTUPINFO_PRESENT, INFINITE, PROCESS_INFORMATION,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, STARTUPINFOEXW,
};

use super::{supervisor, Job};

const READ: u32 = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE;
const CHANGE: u32 = READ | FILE_GENERIC_WRITE | DELETE;
/// `FILE_PERSISTENT_ACLS`: the drive can record who may open a file.
const HAS_PERMISSIONS: u32 = 0x8;
const SE_GROUP_ENABLED: u32 = 0x4;

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

fn failed(what: &str) -> String {
    format!("{what}: {}", std::io::Error::last_os_error())
}

fn code(what: &str, code: u32) -> Result<(), String> {
    match code {
        0 => Ok(()),
        _ => Err(format!("{what}: {}", std::io::Error::from_raw_os_error(code as i32))),
    }
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// A title's own AppContainer identity.
struct Container(PSID);

impl Drop for Container {
    fn drop(&mut self) {
        unsafe { FreeSid(self.0) };
    }
}

/// The same title always gets the same name, so its permissions stay valid between launches.
fn container_name(root: &Path) -> String {
    let hash = Sha256::digest(root.to_string_lossy().to_lowercase().as_bytes());
    let hex: String = hash.iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("VNCove.Title.{hex}")
}

impl Container {
    fn new(root: &Path) -> Result<Self, String> {
        let name = wide(container_name(root));
        let title = wide("VNCove title");
        let mut sid: PSID = null_mut();
        let mut result =
            unsafe { CreateAppContainerProfile(name.as_ptr(), title.as_ptr(), title.as_ptr(), null(), 0, &mut sid) };
        if result as u32 == 0x8007_0000 | ERROR_ALREADY_EXISTS {
            result = unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut sid) };
        }
        if result < 0 || sid.is_null() {
            return Err(format!("Windows couldn’t create an AppContainer (error {:#x}).", result as u32));
        }
        Ok(Self(sid))
    }

    /// Let this title open everything in `folder`, now and later, with `access`.
    fn grant(&self, folder: &Path, access: u32) -> Result<(), String> {
        check(folder)?;
        let what = format!("Windows couldn’t set permissions on “{}”", folder.display());
        let path = wide(folder);
        let entry = entry(self.0, access, SUB_CONTAINERS_AND_OBJECTS_INHERIT);
        unsafe {
            let (mut old, mut new, mut descriptor) = (null_mut(), null_mut(), null_mut());
            code(&what, GetNamedSecurityInfoW(
                path.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION,
                null_mut(), null_mut(), &mut old, null_mut(), &mut descriptor,
            ))?;
            let result = code(&what, SetEntriesInAclW(1, &entry, old, &mut new)).and_then(|()| {
                code(&what, SetNamedSecurityInfoW(
                    path.as_ptr() as PWSTR, SE_FILE_OBJECT, DACL_SECURITY_INFORMATION,
                    null_mut(), null_mut(), new, null(),
                ))
            });
            LocalFree(new.cast());
            LocalFree(descriptor);
            result
        }
    }

    /// Let this title use a process, thread or token that is its own. `label` is the integrity
    /// label Windows gives such an object.
    fn own(&self, object: HANDLE, label: &str) -> std::io::Result<()> {
        let result = |code: u32| match code {
            0 => Ok(()),
            code => Err(std::io::Error::from_raw_os_error(code as i32)),
        };
        let entry = entry(self.0, GENERIC_ALL, NO_INHERITANCE);
        unsafe {
            let (mut old, mut new, mut descriptor, mut labels) = (null_mut(), null_mut(), null_mut(), null_mut());
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(wide(label).as_ptr(), 1, &mut labels, null_mut()) == 0 {
                return Err(std::io::Error::last_os_error());
            }
            let (mut present, mut defaulted, mut sacl) = (0, 0, null_mut());
            GetSecurityDescriptorSacl(labels, &mut present, &mut sacl, &mut defaulted);
            let done = result(GetSecurityInfo(
                object, SE_KERNEL_OBJECT, DACL_SECURITY_INFORMATION,
                null_mut(), null_mut(), &mut old, null_mut(), &mut descriptor,
            ))
            .and_then(|()| result(SetEntriesInAclW(1, &entry, old, &mut new)))
            .and_then(|()| result(SetSecurityInfo(
                object, SE_KERNEL_OBJECT, DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION,
                null_mut(), null_mut(), new, sacl,
            )));
            for memory in [new.cast(), descriptor, labels] {
                LocalFree(memory);
            }
            done
        }
    }
}

fn entry(who: PSID, access: u32, inherited: u32) -> EXPLICIT_ACCESS_W {
    EXPLICIT_ACCESS_W {
        grfAccessPermissions: access,
        grfAccessMode: SET_ACCESS,
        grfInheritance: inherited,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: who as PWSTR,
        },
    }
}

/// Let every container read and start `program`, as Windows does for what is in Program Files.
/// Only for VNCove's own, which is public. See [`super::speaker`].
fn let_games_read(program: &Path) -> Result<(), String> {
    let mut sid = [0u32; 17];
    let mut size = size_of_val(&sid) as u32;
    let all: PSID = sid.as_mut_ptr().cast();
    if unsafe { CreateWellKnownSid(WinBuiltinAnyPackageSid, null_mut(), all, &mut size) } == 0 {
        return Err(failed("Windows couldn’t name the containers"));
    }
    let what = format!("Windows couldn’t set permissions on “{}”", program.display());
    let path = wide(program);
    let entry = entry(all, READ, NO_INHERITANCE);
    unsafe {
        let (mut old, mut new, mut descriptor, mut has) = (null_mut(), null_mut(), null_mut(), 0);
        code(&what, GetNamedSecurityInfoW(
            path.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION,
            null_mut(), null_mut(), &mut old, null_mut(), &mut descriptor,
        ))?;
        let result = match code(&what, GetEffectiveRightsFromAclW(old, &entry.Trustee, &mut has)) {
            Ok(()) if has & READ == READ => Ok(()),
            _ => code(&what, SetEntriesInAclW(1, &entry, old, &mut new)).and_then(|()| {
                code(&what, SetNamedSecurityInfoW(
                    path.as_ptr() as PWSTR, SE_FILE_OBJECT, DACL_SECURITY_INFORMATION,
                    null_mut(), null_mut(), new, null(),
                ))
            }),
        };
        LocalFree(new.cast());
        LocalFree(descriptor);
        result
    }
}

/// Whether the drive holding `folder` supports what the sandbox needs.
pub(super) fn check(folder: &Path) -> Result<(), String> {
    if has_permissions(folder) {
        return Ok(());
    }
    Err(format!(
        "“{}” is on a drive without file permissions (such as exFAT), which the sandbox needs. Move the title to an NTFS drive.",
        folder.display()
    ))
}

/// Remove what Windows keeps about a title's container.
pub(super) fn forget(root: &Path) {
    unsafe { DeleteAppContainerProfile(wide(container_name(root)).as_ptr()) };
}

fn has_permissions(folder: &Path) -> bool {
    let path = wide(folder);
    let mut volume = [0u16; 1024];
    let mut flags = 0;
    unsafe {
        GetVolumePathNameW(path.as_ptr(), volume.as_mut_ptr(), volume.len() as u32) != 0
            && GetVolumeInformationW(
                volume.as_ptr(), null_mut(), 0, null_mut(), null_mut(), &mut flags, null_mut(), 0,
            ) != 0
            && flags & HAS_PERMISSIONS != 0
    }
}

struct JobObject(Handle);

impl JobObject {
    fn new() -> Result<Self, String> {
        let job = unsafe { CreateJobObjectW(null(), null()) };
        if job.is_null() {
            return Err(failed("Windows couldn’t create a job object"));
        }
        let job = Self(Handle(job));
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // No handles to other programs' windows, no system settings, no log-off. The clipboard limits
        // only stop the plain calls: a game can still read and change it through Windows' own
        // programs, so VNCove doesn't call it protected.
        // Changing the screen resolution stays allowed, since old games do it for full screen.
        let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
            UIRestrictionsClass: JOB_OBJECT_UILIMIT_DESKTOP
                | JOB_OBJECT_UILIMIT_EXITWINDOWS
                | JOB_OBJECT_UILIMIT_GLOBALATOMS
                | JOB_OBJECT_UILIMIT_HANDLES
                | JOB_OBJECT_UILIMIT_READCLIPBOARD
                | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS
                | JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
        };
        let set = unsafe {
            SetInformationJobObject(
                job.handle(), JobObjectExtendedLimitInformation,
                (&raw const limits).cast(), size_of_val(&limits) as u32,
            ) != 0
                && SetInformationJobObject(
                    job.handle(), JobObjectBasicUIRestrictions, (&raw const ui).cast(), size_of_val(&ui) as u32,
                ) != 0
        };
        if set { Ok(job) } else { Err(failed("Windows couldn’t limit a job object")) }
    }

    fn handle(&self) -> HANDLE {
        self.0 .0
    }

    fn processes(&self) -> Vec<u32> {
        // Two counts, then the list.
        let mut list = vec![0usize; 1025];
        let read = unsafe {
            QueryInformationJobObject(
                self.handle(), JobObjectBasicProcessIdList, list.as_mut_ptr().cast(),
                size_of_val(&list[..]) as u32, null_mut(),
            )
        };
        if read == 0 {
            return Vec::new();
        }
        let counts = unsafe { *list.as_ptr().cast::<[u32; 2]>() };
        let first = 8 / size_of::<usize>();
        list.iter().skip(first).take(counts[1] as usize).map(|&pid| pid as u32).collect()
    }

    fn end(&self) {
        unsafe { TerminateJobObject(self.handle(), 1) };
    }
}

/// Space for the settings that a contained process needs from its first instruction.
struct Attributes {
    list: Vec<usize>,
}

impl Attributes {
    fn new(settings: &[(u32, *const std::ffi::c_void, usize)]) -> std::io::Result<Self> {
        let count = settings.len() as u32;
        let mut size = 0;
        unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size) };
        let mut list = vec![0usize; size.div_ceil(size_of::<usize>())];
        if unsafe { InitializeProcThreadAttributeList(list.as_mut_ptr().cast(), count, 0, &mut size) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut attributes = Self { list };
        for &(attribute, value, size) in settings {
            let list = attributes.list.as_mut_ptr().cast();
            if unsafe { UpdateProcThreadAttribute(list, 0, attribute as usize, value, size, null_mut(), null()) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(attributes)
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.list.as_mut_ptr().cast()) };
    }
}

/// Create the game's process in the job object, held before its first instruction. With
/// `capabilities` it is in its container from the start.
fn create(
    job: &Job,
    object: &JobObject,
    speaker: Option<&Path>,
    capabilities: Option<&SECURITY_CAPABILITIES>,
) -> std::io::Result<(Handle, Handle, u32)> {
    let jobs = [object.handle()];
    let mut settings = vec![(PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs.as_ptr().cast(), size_of_val(&jobs))];
    if let Some(capabilities) = capabilities {
        let size = size_of_val(capabilities);
        settings.push((PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, std::ptr::from_ref(capabilities).cast(), size));
    }
    let mut attributes = Attributes::new(&settings)?;
    let program = wide(&job.program);
    let cwd = wide(&job.cwd);
    let mut command = wide(command_line(&job.program.to_string_lossy(), &job.args));
    let mut env = super::job_env(job);
    env.extend(speaker.into_iter().flat_map(|program| super::speaker::env(&program.to_string_lossy())));
    let environment = environment_block(env);
    let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.lpAttributeList = attributes.list.as_mut_ptr().cast();
    let mut process: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let made = unsafe {
        CreateProcessW(
            program.as_ptr(), command.as_mut_ptr(), null(), null(),
            0, // inherits no open files
            CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT | DETACHED_PROCESS,
            environment.as_ptr().cast(), cwd.as_ptr() as PCWSTR, &startup.StartupInfo, &mut process,
        )
    };
    match made {
        0 => Err(std::io::Error::last_os_error()),
        _ => Ok((Handle(process.hProcess), Handle(process.hThread), process.dwProcessId)),
    }
}

/// Put a process that hasn't run yet in its container.
///
/// Windows doesn't create a process in a container for a program that can only be loaded at one
/// address, which Ren'Py's launchers and many old games are. That rule protects a program from
/// its own flaws, and has no part in what the container lets it reach. So such a program is
/// created outside, held, and given the container's token before its first instruction. Whether
/// it has it is then checked like for any other.
///
/// Such a process still belongs only to the reader, so it couldn't even open itself, which
/// Python needs at its start. It gets the same permissions as one Windows made in a container.
fn contain(
    process: &Handle,
    thread: &Handle,
    container: &Container,
    capabilities: &SECURITY_CAPABILITIES,
) -> std::io::Result<()> {
    #[repr(C)]
    struct ProcessToken {
        token: HANDLE,
        thread: HANDLE,
    }
    #[link(name = "kernelbase", kind = "raw-dylib")]
    extern "system" {
        fn CreateAppContainerToken(from: HANDLE, capabilities: *const SECURITY_CAPABILITIES, token: *mut HANDLE) -> i32;
    }
    #[link(name = "ntdll", kind = "raw-dylib")]
    extern "system" {
        fn NtSetInformationProcess(process: HANDLE, class: i32, info: *const ProcessToken, size: u32) -> i32;
        fn RtlNtStatusToDosError(status: i32) -> u32;
    }
    const PROCESS_ACCESS_TOKEN: i32 = 9;
    let last = std::io::Error::last_os_error;
    unsafe {
        let (mut own, mut token, mut primary) = (null_mut(), null_mut(), null_mut());
        if OpenProcessToken(process.0, TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY, &mut own) == 0 {
            return Err(last());
        }
        let own = Handle(own);
        if CreateAppContainerToken(own.0, capabilities, &mut token) == 0 {
            return Err(last());
        }
        let token = Handle(token);
        if DuplicateTokenEx(token.0, TOKEN_ALL_ACCESS, null(), SecurityAnonymous, TokenPrimary, &mut primary) == 0 {
            return Err(last());
        }
        let primary = Handle(primary);
        container.own(primary.0, "S:(ML;;NW;;;LW)")?;
        container.own(process.0, "S:(ML;;NWNR;;;LW)")?;
        container.own(thread.0, "S:(ML;;NWNR;;;LW)")?;
        let info = ProcessToken { token: primary.0, thread: null_mut() };
        match NtSetInformationProcess(process.0, PROCESS_ACCESS_TOKEN, &info, size_of_val(&info) as u32) {
            0.. => Ok(()),
            status => Err(std::io::Error::from_raw_os_error(RtlNtStatusToDosError(status) as i32)),
        }
    }
}

/// Start the job in its container, stay until the game and everything it started is gone.
pub(super) fn run(
    job: &Job,
    may_start: impl FnOnce(u32) -> bool,
    running: impl FnOnce(),
) -> Result<(), String> {
    let policy = &job.policy;
    let container = Container::new(&policy.root)?;
    container.grant(&policy.root, CHANGE)?;
    // Set again at every launch: files moved into the folder since keep their old permissions.
    container.grant(&policy.game, READ)?;
    for dir in &policy.writable {
        container.grant(dir, CHANGE)?;
    }
    if let Some(runtime) = &job.runtime {
        container.grant(runtime, READ)?;
    }

    let speaker = std::env::current_exe().ok().filter(|program| let_games_read(program).is_ok());

    let object = JobObject::new()?;
    // The internet, but not the local network, and never this computer.
    let mut internet = [0u32; 17];
    let mut size = size_of_val(&internet) as u32;
    let internet_sid = internet.as_mut_ptr().cast();
    if unsafe { CreateWellKnownSid(WinCapabilityInternetClientSid, null_mut(), internet_sid, &mut size) } == 0 {
        return Err(failed("Windows couldn’t prepare the network rule"));
    }
    let mut capability = SID_AND_ATTRIBUTES { Sid: internet_sid, Attributes: SE_GROUP_ENABLED };
    let capabilities = SECURITY_CAPABILITIES {
        AppContainerSid: container.0,
        Capabilities: if policy.allow_network { &mut capability } else { null_mut() },
        CapabilityCount: u32::from(policy.allow_network),
        Reserved: 0,
    };
    let speaker = speaker.as_deref();
    let started = match create(job, &object, speaker, Some(&capabilities)) {
        Err(e) if e.raw_os_error() == Some(ERROR_ILLEGAL_DLL_RELOCATION as i32) => {
            create(job, &object, speaker, None)
                .and_then(|made| contain(&made.0, &made.1, &container, &capabilities).map(|()| made))
        }
        made => made,
    };
    let (main, thread, pid) = started.map_err(|e| {
        object.end();
        format!("Windows couldn’t start the game in its sandbox: {e}")
    })?;
    // Nothing of the game runs before both answers. If this process ends first, so does the job.
    if !is_contained(&main, &container, &object, capabilities.CapabilityCount) {
        unsafe { TerminateProcess(main.0, 1) };
        return Err("Windows didn’t confirm that the sandbox was applied.".into());
    }
    if !may_start(pid) {
        object.end();
        return Ok(());
    }
    if unsafe { ResumeThread(thread.0) } == u32::MAX {
        let why = failed("Windows couldn’t start the game");
        object.end();
        return Err(why);
    }
    running();
    if unsafe { WaitForSingleObject(main.0, INFINITE) } == WAIT_OBJECT_0 {
        supervisor::outlast(|| object.processes());
    }
    object.end();
    Ok(())
}

/// Ask Windows, rather than trust, that the process has this title's container and job, and as many
/// capabilities as it was meant to get.
fn is_contained(process: &Handle, container: &Container, object: &JobObject, capabilities: u32) -> bool {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(process.0, TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let token = Handle(token);
        let (mut yes, mut size) = (0u32, 0);
        let known = GetTokenInformation(token.0, TokenIsAppContainer, (&raw mut yes).cast(), 4, &mut size);
        let mut info = [0usize; 32];
        let named = GetTokenInformation(
            token.0, TokenAppContainerSid, info.as_mut_ptr().cast(), size_of_val(&info) as u32, &mut size,
        );
        let sid = (*info.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>()).TokenAppContainer;
        let mut list = [0usize; 32];
        let listed = GetTokenInformation(
            token.0, TokenCapabilities, list.as_mut_ptr().cast(), size_of_val(&list) as u32, &mut size,
        );
        let count = (*list.as_ptr().cast::<TOKEN_GROUPS>()).GroupCount;
        let mut in_job = 0;
        IsProcessInJob(process.0, object.handle(), &mut in_job);
        known != 0 && yes == 1 && named != 0 && !sid.is_null() && EqualSid(sid, container.0) != 0 && in_job != 0
            && listed != 0 && count == capabilities
    }
}

/// Whether this process is in an AppContainer. A program in one can't start another outside it.
/// If Windows doesn't say, assume that it is.
pub(super) fn is_inside() -> bool {
    /// What `GetCurrentProcessToken` in Windows' headers stands for. It needs no permission.
    const OWN_TOKEN: HANDLE = -4isize as HANDLE;
    let (mut yes, mut size) = (0u32, 0);
    let known = unsafe { GetTokenInformation(OWN_TOKEN, TokenIsAppContainer, (&raw mut yes).cast(), 4, &mut size) };
    known == 0 || yes != 0
}

/// Quote arguments the way Windows programs split them again.
fn command_line(program: &str, args: &[String]) -> String {
    let mut line = format!("\"{program}\"");
    for arg in args {
        line.push_str(" \"");
        let mut slashes = 0;
        for c in arg.chars() {
            if c == '"' {
                line.push_str(&"\\".repeat(slashes + 1));
            }
            slashes = if c == '\\' { slashes + 1 } else { 0 };
            line.push(c);
        }
        line.push_str(&"\\".repeat(slashes));
        line.push('"');
    }
    line
}

/// `NAME=value` entries, sorted as Windows expects.
fn environment_block(env: std::collections::HashMap<String, String>) -> Vec<u16> {
    let mut entries: Vec<_> = env.into_iter().collect();
    entries.sort_by_key(|(name, _)| name.to_uppercase());
    let mut block: Vec<u16> = entries.iter().flat_map(|(name, value)| wide(format!("{name}={value}"))).collect();
    block.push(0);
    block
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW,
    };
    use windows_sys::Win32::Security::{
        GetSidSubAuthority, InitializeSecurityDescriptor, SetSecurityDescriptorDacl,
        TokenDefaultDacl, TokenElevation, TokenElevationType, TokenGroups, TokenIntegrityLevel, TokenPrivileges,
        TokenRestrictedSids, TokenUIAccess, TokenVirtualizationEnabled, ACL,
        PSECURITY_DESCRIPTOR, SECURITY_DESCRIPTOR,
    };

    use super::*;

    /// A program that writes `ran`.
    struct Lab {
        _dir: tempfile::TempDir,
        job: Job,
        ran: std::path::PathBuf,
    }

    impl Lab {
        /// `change` may alter the program's bytes.
        fn new(change: impl FnOnce(&mut [u8])) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let at = crate::containment::clean_canonicalize(dir.path()).unwrap();
            let (root, game, ran) = (at.join("box"), at.join("Title"), at.join("box/ran"));
            for folder in [&root, &game] {
                std::fs::create_dir_all(folder).unwrap();
            }
            // 32-bit, so it is an ordinary old program on every kind of PC.
            let mut bytes = std::fs::read(r"C:\Windows\SysWOW64\tar.exe").unwrap();
            change(&mut bytes);
            let program = game.join("Title.exe");
            std::fs::write(&program, bytes).unwrap();
            std::fs::write(game.join("from"), "x").unwrap();
            let args = ["-cf", &ran.to_string_lossy(), "from"].map(String::from).to_vec();
            let env = crate::sandbox::launch_env(&root).into_iter().collect();
            let policy = crate::containment::Policy { root, game: game.clone(), writable: vec![], allow_network: false };
            Self { _dir: dir, job: Job { program, args, cwd: game, env, policy, runtime: None }, ran }
        }
    }

    impl Drop for Lab {
        fn drop(&mut self) {
            forget(&self.job.policy.root);
        }
    }

    #[test]
    fn no_part_of_a_game_runs_before_vncove_answers() {
        let Lab { job, ran, .. } = &Lab::new(|_| ());
        let not_yet = |_| {
            std::thread::sleep(std::time::Duration::from_millis(500));
            assert!(!ran.exists(), "it ran before VNCove answered");
            false
        };
        run(job, not_yet, || panic!("it was reported as running")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(!ran.exists(), "it ran though VNCove had given up");
        run(job, |_| true, || ()).unwrap();
        assert!(ran.exists(), "the program itself doesn’t work");
    }

    /// A capability is what lets a game use the network.
    #[test]
    fn a_process_with_other_capabilities_is_not_contained() {
        let lab = Lab::new(|_| ());
        let policy = &lab.job.policy;
        let (container, object) = (Container::new(&policy.root).unwrap(), JobObject::new().unwrap());
        container.grant(&policy.root, CHANGE).unwrap();
        container.grant(&policy.game, READ).unwrap();
        let none = SECURITY_CAPABILITIES {
            AppContainerSid: container.0, Capabilities: null_mut(), CapabilityCount: 0, Reserved: 0,
        };
        let (main, ..) = create(&lab.job, &object, None, Some(&none)).unwrap();
        let seen = [0, 1].map(|capabilities| is_contained(&main, &container, &object, capabilities));
        object.end();
        assert_eq!(seen, [true, false]);
    }

    /// Like Ren'Py's own launchers: Windows can only load such a program at one address.
    fn fix_address(bytes: &mut [u8]) {
        let number = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let header = number(0x3C);
        assert_eq!(&bytes[header..header + 6], b"PE\0\0\x4C\x01", "it isn’t a 32-bit program");
        bytes[header + 22] |= 1; // no relocation data
        bytes[header + 24 + 70] &= !0x40; // can't be moved
        bytes[header + 24 + 96 + 5 * 8..][..8].fill(0);
    }

    #[test]
    fn a_program_that_can_not_be_moved_in_memory_starts() {
        let lab = Lab::new(fix_address);
        run(&lab.job, |_| true, || ()).unwrap();
        assert!(lab.ran.exists());
    }

    /// Windows sets up a process it creates in a container itself. One that got there the other
    /// way must be able to do exactly the same, no less (such as open itself) and no more.
    #[test]
    fn both_ways_into_the_container_give_the_same_process() {
        let seen = |lab: Lab| {
            let mut seen = None;
            run(&lab.job, |pid| { seen = Some(describe(pid, &lab.job.policy.root)); false }, || ()).unwrap();
            seen.unwrap()
        };
        let (usual, moved) = (seen(Lab::new(|_| ())), seen(Lab::new(fix_address)));
        println!("{usual:#?}");
        assert!(usual.iter().any(|part| part.contains("CONTAINER")), "nothing names the container");
        assert_eq!(usual, moved);
    }

    /// Who may use the process, its first thread and its token, and what the token allows.
    fn describe(pid: u32, root: &Path) -> Vec<String> {
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
        };
        use windows_sys::Win32::System::Threading::{OpenProcess, OpenThread, PROCESS_ALL_ACCESS, THREAD_ALL_ACCESS};
        let container = Container::new(root).unwrap();
        let mut parts = vec![];
        unsafe {
            let process = Handle(OpenProcess(PROCESS_ALL_ACCESS, 0, pid));
            let mut token = null_mut();
            assert_ne!(OpenProcessToken(process.0, TOKEN_ALL_ACCESS, &mut token), 0);
            let token = Handle(token);
            let threads = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0));
            let mut entry: THREADENTRY32 = std::mem::zeroed();
            entry.dwSize = size_of::<THREADENTRY32>() as u32;
            let mut more = Thread32First(threads.0, &mut entry);
            while more != 0 && entry.th32OwnerProcessID != pid {
                more = Thread32Next(threads.0, &mut entry);
            }
            assert_ne!(more, 0, "it has no thread");
            let thread = Handle(OpenThread(THREAD_ALL_ACCESS, 0, entry.th32ThreadID));
            let what = DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION;
            for object in [&process, &thread, &token] {
                let mut descriptor = null_mut();
                let read = GetSecurityInfo(
                    object.0, SE_KERNEL_OBJECT, what,
                    null_mut(), null_mut(), null_mut(), null_mut(), &mut descriptor,
                );
                assert_eq!(read, 0);
                parts.push(text(descriptor, what, &container));
                LocalFree(descriptor);
            }
            let read = |class, bytes| {
                let (mut info, mut size) = (vec![0usize; 1024], 0);
                let known = GetTokenInformation(token.0, class, info.as_mut_ptr().cast(), bytes, &mut size);
                assert_ne!(known, 0, "{class}: {}", std::io::Error::last_os_error());
                (info, size)
            };
            let (info, _) = read(TokenDefaultDacl, 8192);
            let mut descriptor: SECURITY_DESCRIPTOR = std::mem::zeroed();
            let at = (&raw mut descriptor).cast();
            assert_ne!(InitializeSecurityDescriptor(at, 1), 0);
            assert_ne!(SetSecurityDescriptorDacl(at, 1, *info.as_ptr().cast::<*const ACL>(), 0), 0);
            parts.push(text(at, DACL_SECURITY_INFORMATION, &container));
            // Plain numbers. Lists of accounts hold addresses, so compare how many there are.
            let (privileges, size) = read(TokenPrivileges, 8192);
            parts.push(format!("privileges {:?}", &privileges[..(size as usize).div_ceil(8)]));
            for class in [TokenGroups, TokenRestrictedSids, TokenCapabilities] {
                parts.push(format!("list {class}: {}", read(class, 8192).0[0] as u32));
            }
            for class in [TokenElevation, TokenElevationType, TokenUIAccess, TokenVirtualizationEnabled] {
                parts.push(format!("setting {class}: {}", read(class, 4).0[0] as u32));
            }
            let (level, _) = read(TokenIntegrityLevel, 8192);
            let sid = (*level.as_ptr().cast::<SID_AND_ATTRIBUTES>()).Sid;
            parts.push(format!("integrity {}", *GetSidSubAuthority(sid, 0)));
        }
        parts
    }

    /// Permissions as text, in a fixed order, with the container called `CONTAINER`.
    unsafe fn text(descriptor: PSECURITY_DESCRIPTOR, what: u32, container: &Container) -> String {
        let read = |start: PWSTR| {
            let length = (0..).take_while(|&i| *start.add(i) != 0).count();
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(start, length));
            LocalFree(start.cast());
            text
        };
        let (mut all, mut sid) = (null_mut(), null_mut());
        assert_ne!(ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor, 1, what, &mut all, null_mut()), 0);
        assert_ne!(ConvertSidToStringSidW(container.0, &mut sid), 0);
        // `AI` notes how a rule was set, and permits nothing.
        let all = read(all).replace(&read(sid), "CONTAINER").replace("S:AI", "S:");
        let mut parts: Vec<_> = all.split(['(', ')']).filter(|part| !part.is_empty()).collect();
        parts.sort_unstable();
        parts.join(" ")
    }

    #[test]
    fn arguments_survive_quoting() {
        let args = [r"C:\My Game\", r#"say "hi""#, ""].map(String::from);
        assert_eq!(command_line(r"C:\a b\x.exe", &args), r#""C:\a b\x.exe" "C:\My Game\\" "say \"hi\"" """#);
    }

    #[test]
    fn every_title_has_its_own_lasting_name() {
        let name = container_name(Path::new(r"C:\data\sandboxes\one"));
        assert_eq!(name, container_name(Path::new(r"c:\Data\sandboxes\ONE")));
        assert_ne!(name, container_name(Path::new(r"C:\data\sandboxes\two")));
        assert!(name.len() <= 64);
    }
}
