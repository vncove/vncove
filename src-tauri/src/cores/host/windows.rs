//! Which programs are running, asked of Windows itself. VNCove asks every second while a title is
//! open, so this starts no program of its own.

use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, HANDLE, INVALID_HANDLE_VALUE, UNICODE_STRING, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE,
};

use super::process::Process;

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is open and belongs to this value alone.
        unsafe { CloseHandle(self.0) };
    }
}

fn open(pid: u32, access: u32) -> Option<Handle> {
    // SAFETY: takes no pointers.
    let handle = unsafe { OpenProcess(access, 0, pid) };
    (!handle.is_null()).then_some(Handle(handle))
}

/// Whether the process is still running. One that VNCove may not look at is.
pub(super) fn is_alive(pid: u32) -> bool {
    match open(pid, PROCESS_SYNCHRONIZE) {
        // SAFETY: the handle stays open during the call.
        Some(process) => unsafe { WaitForSingleObject(process.0, 0) == WAIT_TIMEOUT },
        // SAFETY: takes no pointers.
        None => unsafe { GetLastError() == ERROR_ACCESS_DENIED },
    }
}

pub(super) fn processes() -> Vec<Process> {
    let mut all = vec![];
    // SAFETY: the snapshot stays open while it is read, and the entry says how long it is.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return all;
        }
        let snapshot = Handle(snapshot);
        let mut buffer = buffer();
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot.0, &mut entry);
        while more != 0 {
            let pid = entry.th32ProcessID;
            let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION);
            all.push(Process {
                pid,
                command: process.as_ref().and_then(|p| command_line(p, &mut buffer)).unwrap_or_default(),
                program: process.as_ref().and_then(|p| program(p, &mut buffer)),
            });
            more = Process32NextW(snapshot.0, &mut entry);
        }
    }
    all
}

/// Room for the longest path and the longest command line that Windows knows, for all processes in
/// turn. Whole pointers, so the structure at the start of a command line is aligned.
fn buffer() -> Vec<usize> {
    vec![0; (64 * 1024 + size_of::<UNICODE_STRING>()) / size_of::<usize>()]
}

fn program(process: &Handle, buffer: &mut [usize]) -> Option<String> {
    let mut length = (size_of_val(buffer) / 2) as u32;
    let path: *mut u16 = buffer.as_mut_ptr().cast();
    // SAFETY: the buffer is as long as stated, and holds `length` characters afterwards.
    unsafe {
        let found = QueryFullProcessImageNameW(process.0, 0, path, &mut length);
        (found != 0).then(|| String::from_utf16_lossy(std::slice::from_raw_parts(path, length as usize)))
    }
}

fn command_line(process: &Handle, buffer: &mut [usize]) -> Option<String> {
    let mut size = size_of_val(buffer) as u32;
    // SAFETY: the buffer is as long as stated. On success it starts with a string that points into it.
    unsafe {
        let status =
            NtQueryInformationProcess(process.0, ProcessCommandLineInformation, buffer.as_mut_ptr().cast(), size, &mut size);
        let line = &*buffer.as_ptr().cast::<UNICODE_STRING>();
        (status == 0 && !line.Buffer.is_null())
            .then(|| String::from_utf16_lossy(std::slice::from_raw_parts(line.Buffer, line.Length as usize / 2)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_buffer_serves_every_process() {
        // Nearly as long as Windows allows, so that it leaves a lot behind.
        let long = "x".repeat(32_000);
        let mut children = [
            crate::tool::tool("powershell").args(["-NoProfile", "-Command", "Start-Sleep 30 #", &long]).spawn().unwrap(),
            crate::tool::tool("ping").args(["-n", "30", "-w", "1000", "127.0.0.1", "-4"]).spawn().unwrap(),
        ];
        let [first, second] = children.each_ref().map(|c| open(c.id(), PROCESS_QUERY_LIMITED_INFORMATION).unwrap());
        let mut buffer = buffer();
        for _ in 0..2 {
            assert!(command_line(&first, &mut buffer).unwrap().ends_with(&long));
            assert!(command_line(&second, &mut buffer).unwrap().ends_with("-n 30 -w 1000 127.0.0.1 -4"));
            assert!(program(&first, &mut buffer).unwrap().to_ascii_lowercase().ends_with("\\powershell.exe"));
            assert!(program(&second, &mut buffer).unwrap().to_ascii_lowercase().ends_with("\\ping.exe"));
        }
        for child in &mut children {
            child.kill().unwrap();
            child.wait().unwrap();
        }
    }

    #[test]
    fn a_running_program_is_listed_until_it_ends() {
        let mut child = crate::tool::tool("ping").args(["-n", "30", "-w", "1000", "127.0.0.1"]).arg("-4").spawn().unwrap();
        let pid = child.id();
        let found = processes().into_iter().find(|p| p.pid == pid).expect("it isn't listed");
        assert!(is_alive(pid));
        assert!(found.command.ends_with("-n 30 -w 1000 127.0.0.1 -4"), "{}", found.command);
        assert!(found.program.unwrap().to_ascii_lowercase().ends_with("\\ping.exe"));
        child.kill().unwrap();
        child.wait().unwrap();
        // `child` still holds the ended process, so its number can't belong to another yet.
        assert!(!is_alive(pid) && !is_alive(0));
        assert!(processes().iter().any(|p| p.pid == std::process::id()));
    }
}
