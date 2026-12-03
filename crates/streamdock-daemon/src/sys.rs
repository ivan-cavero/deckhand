//! The only OS-specific code in the daemon: the foreground window and the local clock.

use crate::clock::LocalTime;

/// Process id that owns the foreground window, if there is one.
#[cfg(windows)]
#[must_use]
pub fn foreground_pid() -> Option<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    // SAFETY: no arguments and no memory is touched; the call returns a window
    // handle value, or null when no window has the focus.
    let window = unsafe { GetForegroundWindow() };
    if window.is_null() {
        return None;
    }
    let mut pid = 0_u32;
    // SAFETY: `pid` is a live, writable u32 for the whole call. The window may be
    // destroyed between the two calls; the API then returns 0 and leaves `pid`
    // at 0, which is handled below.
    let thread = unsafe { GetWindowThreadProcessId(window, &raw mut pid) };
    (thread != 0 && pid != 0).then_some(pid)
}

/// File name of the executable of process `pid` (for example `Wow.exe`).
///
/// `None` when the process is gone or cannot be inspected (an elevated process
/// refuses a normal one).
#[cfg(windows)]
#[must_use]
pub fn exe_of_pid(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, FALSE};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    // SAFETY: all arguments are plain values. The returned handle, if non-null,
    // is owned by this function and closed exactly once below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid) };
    if process.is_null() {
        return None;
    }
    let mut buffer = [0_u16; 1024];
    let mut length = u32::try_from(buffer.len()).ok()?;
    // SAFETY: `process` is the valid handle opened above. `buffer` is writable
    // for `length` UTF-16 units and `length` is a live in/out u32: the API
    // writes at most that many units and stores the count it wrote.
    let ok =
        unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &raw mut length) };
    // SAFETY: `process` came from a successful OpenProcess and is not used again.
    unsafe { CloseHandle(process) };
    if ok == 0 {
        return None;
    }
    let written = buffer.get(..usize::try_from(length).ok()?)?;
    exe_name(&String::from_utf16_lossy(written))
}

/// The local wall-clock time.
#[cfg(windows)]
#[must_use]
pub fn local_time() -> LocalTime {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;

    // SAFETY: SYSTEMTIME is eight u16 fields; all-zero is a valid value.
    let mut now: SYSTEMTIME = unsafe { std::mem::zeroed() };
    // SAFETY: `now` is a live, writable SYSTEMTIME; the call only fills it in.
    unsafe { GetLocalTime(&raw mut now) };
    LocalTime {
        year: i32::from(now.wYear),
        month: u32::from(now.wMonth),
        day: u32::from(now.wDay),
        hour: u32::from(now.wHour),
        minute: u32::from(now.wMinute),
        second: u32::from(now.wSecond),
    }
}

/// The foreground window is not observable here; nothing ever matches.
#[cfg(not(windows))]
#[must_use]
pub fn foreground_pid() -> Option<u32> {
    None
}

/// See the Windows version.
#[cfg(not(windows))]
#[must_use]
pub fn exe_of_pid(_pid: u32) -> Option<String> {
    None
}

/// UTC stands in for local time where the platform call is not written.
#[cfg(not(windows))]
#[must_use]
pub fn local_time() -> LocalTime {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(0));
    LocalTime::from_unix(seconds)
}

/// The file name in a Windows or POSIX path, or `None` for an empty one.
#[must_use]
pub fn exe_name(path: &str) -> Option<String> {
    let name = path.rsplit(['\\', '/']).next()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_exe_name_is_the_last_path_component() {
        assert_eq!(
            exe_name(r"C:\Program Files\World of Warcraft\_retail_\Wow.exe").as_deref(),
            Some("Wow.exe")
        );
        assert_eq!(exe_name("/usr/bin/game").as_deref(), Some("game"));
        assert_eq!(exe_name("Wow.exe").as_deref(), Some("Wow.exe"));
        assert_eq!(exe_name(r"C:\dir\"), None);
        assert_eq!(exe_name(""), None);
    }

    #[cfg(windows)]
    #[test]
    fn this_very_process_has_an_exe_name() {
        let pid = std::process::id();
        let name = exe_of_pid(pid).expect("our own process can be inspected");
        assert!(name.to_ascii_lowercase().ends_with(".exe"), "{name}");
        // Whatever has the focus while tests run, the call must not fault.
        let _ = foreground_pid();
        assert!(local_time().month >= 1);
    }
}
