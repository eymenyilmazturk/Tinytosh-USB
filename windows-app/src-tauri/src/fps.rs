//! Counts the frames a game shows, from the events Windows' graphics system writes for each of them.
//! Reading those needs an administrator, or membership of "Performance Log Users". The user can join
//! that group with one click in the app, so the app itself never has to run as administrator.

use std::collections::VecDeque;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use std::sync::Mutex;
use std::thread::sleep;
use std::time::Duration;
use windows::core::{w, GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, ERROR_SUCCESS};
use windows::Win32::System::Diagnostics::Etw::*;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

const SESSION: &str = "TinytoshFrames";
const RETRY_INTERVAL: Duration = Duration::from_secs(30);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PERFORMANCE_LOG_USERS: &str = "S-1-5-32-559";

const DXGI: GUID = GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9);
const D3D9: GUID = GUID::from_u128(0x783aca0a_790e_4d7f_8451_aa850511c6b9);
const KERNEL: GUID = GUID::from_u128(0x802ec45a_1e99_4b83_9920_87c98277ba9d);
const DXGI_PRESENTS: &[u16] = &[42, 55];
const D3D9_PRESENTS: &[u16] = &[1];
const KERNEL_PRESENTS: &[u16] = &[184];
const KERNEL_PRESENT_KEYWORDS: u64 = 0x800_0001;

const UNKNOWN: u8 = 0;
const READY: u8 = 1;
const DENIED: u8 = 2;
const SIGN_OUT: u8 = 3;

static STATUS: AtomicU8 = AtomicU8::new(UNKNOWN);
static WATCHED: AtomicU32 = AtomicU32::new(0);
/// Times of the frames, for DirectX 10 and up, DirectX 9, and everything else (Vulkan, OpenGL)
static FRAMES: Mutex<[VecDeque<i64>; 3]> = Mutex::new([VecDeque::new(), VecDeque::new(), VecDeque::new()]);

pub fn status() -> &'static str {
    match STATUS.load(Ordering::Relaxed) { READY => "ready", DENIED => "denied", SIGN_OUT => "sign_out", _ => "unknown" }
}

/// Counts the frames of this process from now on, 0 stops counting
pub fn watch(pid: u32) {
    if WATCHED.swap(pid, Ordering::Relaxed) != pid { FRAMES.lock().unwrap().iter_mut().for_each(|f| f.clear()); }
}

/// Frames per second, 0 if unknown
pub fn current() -> u32 {
    let (mut now, mut second) = (0, 0);
    unsafe {
        let _ = QueryPerformanceCounter(&mut now);
        let _ = QueryPerformanceFrequency(&mut second);
    }
    FRAMES.lock().unwrap().iter_mut().map(|frames| rate(frames, now, second)).find(|fps| *fps > 0).unwrap_or(0)
}

/// Events arrive in batches up to a second late, so the rate comes from the frames' own times
fn rate(frames: &mut VecDeque<i64>, now: i64, second: i64) -> u32 {
    while frames.front().is_some_and(|t| now - t > 4 * second) { frames.pop_front(); }
    let Some(&last) = frames.back() else { return 0 };
    let recent: Vec<i64> = frames.iter().copied().filter(|t| last - t <= second).collect();
    let Some(&first) = recent.first() else { return 0 };
    if recent.len() < 2 || last <= first { return 0; }
    ((recent.len() - 1) as f64 * second as f64 / (last - first) as f64).round() as u32
}

pub fn run() {
    loop {
        let result = unsafe { listen() };
        if result == ERROR_ACCESS_DENIED.0 && STATUS.load(Ordering::Relaxed) != SIGN_OUT { STATUS.store(DENIED, Ordering::Relaxed); }
        sleep(RETRY_INTERVAL);
    }
}

#[repr(C)]
struct SessionProperties {
    properties: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}

fn session_properties() -> SessionProperties {
    let mut session = SessionProperties { properties: Default::default(), name: [0; 64] };
    session.properties.Wnode.BufferSize = size_of::<SessionProperties>() as u32;
    session.properties.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    session.properties.Wnode.ClientContext = 1; // time stamps from QueryPerformanceCounter
    session.properties.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    session.properties.FlushTimer = 1;
    session.properties.LoggerNameOffset = std::mem::offset_of!(SessionProperties, name) as u32;
    session
}

unsafe fn stop(handle: CONTROLTRACE_HANDLE, name: &HSTRING) {
    let mut session = session_properties();
    let _ = ControlTraceW(handle, name, (&mut session as *mut SessionProperties).cast(), EVENT_TRACE_CONTROL_STOP);
}

/// Blocks while the session runs, returns the error if it can't start
unsafe fn listen() -> u32 {
    let name = HSTRING::from(SESSION);
    stop(CONTROLTRACE_HANDLE::default(), &name); // left over if the app was killed

    let mut session = session_properties();
    let mut handle = CONTROLTRACE_HANDLE::default();
    let started = StartTraceW(&mut handle, &name, (&mut session as *mut SessionProperties).cast());
    if started != ERROR_SUCCESS { return started.0; }

    for (provider, keywords, events) in [(DXGI, 0, DXGI_PRESENTS), (D3D9, 0, D3D9_PRESENTS), (KERNEL, KERNEL_PRESENT_KEYWORDS, KERNEL_PRESENTS)] {
        // EVENT_FILTER_EVENT_ID: include, reserved, count, ids
        let mut ids = vec![1u16, events.len() as u16];
        ids.extend(events);
        let mut filter = EVENT_FILTER_DESCRIPTOR { Ptr: ids.as_ptr() as u64, Size: (ids.len() * 2) as u32, Type: EVENT_FILTER_TYPE_EVENT_ID };
        let parameters = ENABLE_TRACE_PARAMETERS { Version: ENABLE_TRACE_PARAMETERS_VERSION_2, EnableFilterDesc: &mut filter, FilterDescCount: 1, ..Default::default() };
        let _ = EnableTraceEx2(handle, &provider, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, TRACE_LEVEL_INFORMATION as u8, keywords, 0, 0, Some(&parameters));
    }

    let mut log = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(name.as_ptr() as *mut _), ..Default::default() };
    log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
    log.Anonymous2.EventRecordCallback = Some(on_event);
    let trace = OpenTraceW(&mut log);
    let result = if trace.Value == u64::MAX { ERROR_ACCESS_DENIED.0 } else {
        STATUS.store(READY, Ordering::Relaxed);
        let result = ProcessTrace(&[trace], None, None).0;
        let _ = CloseTrace(trace);
        result
    };
    stop(handle, &name);
    result
}

unsafe extern "system" fn on_event(event: *mut EVENT_RECORD) {
    let header = &(*event).EventHeader;
    if header.ProcessId == 0 || header.ProcessId != WATCHED.load(Ordering::Relaxed) { return; }
    let id = header.EventDescriptor.Id;
    let source = match header.ProviderId {
        DXGI if DXGI_PRESENTS.contains(&id) => 0,
        D3D9 if D3D9_PRESENTS.contains(&id) => 1,
        KERNEL if KERNEL_PRESENTS.contains(&id) => 2,
        _ => return,
    };
    FRAMES.lock().unwrap()[source].push_back(header.TimeStamp);
}

/// Adds the user to "Performance Log Users", Windows asks for the administrator's consent
pub fn ask_permission() -> Result<(), String> {
    let output = Command::new("whoami.exe").args(["/user", "/fo", "csv", "/nh"]).creation_flags(CREATE_NO_WINDOW).output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&output.stdout);
    let sid = user_sid(&text).ok_or("Your Windows account could not be read")?;
    let parameters = HSTRING::from(format!(
        "-NoProfile -NonInteractive -Command \"try {{ Add-LocalGroupMember -SID '{PERFORMANCE_LOG_USERS}' -Member '{sid}' -ErrorAction Stop }} \
         catch {{ if ($_.FullyQualifiedErrorId -notlike 'MemberExists*') {{ exit 1 }} }}\""
    ));
    unsafe {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: w!("runas"),
            lpFile: w!("powershell.exe"),
            lpParameters: PCWSTR(parameters.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        ShellExecuteExW(&mut info).map_err(|_| "Windows permission was not given")?;
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 1;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        if code != 0 { return Err("Windows did not accept the change".into()); }
    }
    STATUS.store(SIGN_OUT, Ordering::Relaxed);
    Ok(())
}

fn user_sid(text: &str) -> Option<&str> {
    let sid = text.trim().rsplit(',').next()?.trim_matches('"');
    (sid.starts_with("S-1-") && sid.bytes().all(|b| b == b'S' || b == b'-' || b.is_ascii_digit())).then_some(sid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_follows_the_frame_times() {
        let mut frames: VecDeque<i64> = (0..600).map(|i| i * 10_000_000 / 144).collect();
        let last = *frames.back().unwrap();
        assert_eq!(rate(&mut frames, last + 9_000_000, 10_000_000), 144);
        assert_eq!(rate(&mut frames, last + 60_000_000, 10_000_000), 0, "a game that stopped drawing has no rate");
    }

    #[test]
    fn only_a_real_account_id_is_used() {
        assert_eq!(user_sid("\"pc\\someone\",\"S-1-5-21-1-2-3-1001\"\r\n"), Some("S-1-5-21-1-2-3-1001"));
        assert_eq!(user_sid("\"pc\\x\",\"S-1-5'; evil\""), None);
    }
}
