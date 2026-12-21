//! Finds the game that is running, its frame rate and how busy the graphics card is.
//! Nothing is put into the game itself: Windows reports the frames, as it does to PresentMon.

use crate::state::AppState;
use any_ascii::any_ascii;
use std::path::Path;
use std::thread::sleep;
use std::time::Duration;
use windows::core::{s, w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Performance::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow};

const POLL_INTERVAL: Duration = Duration::from_secs(1);

const GAME_FOLDERS: &[&str] = &[
    r"\steamapps\common\", r"\epic games\", r"\xboxgames\", r"\riot games\", r"\ea games\", r"\origin games\", r"\gog galaxy\games\",
    r"\gog games\", r"\ubisoft game launcher\games\", r"\battle.net games\", r"\rockstar games\",
];
const NOT_GAMES: &[&str] = &["launcher", "studio", "steam", "riotclient", "crash", "helper", "setup", "unins", "anticheat", "overlay", "wallpaper", "soundpad"];

#[derive(Clone, Default, Debug)]
pub struct GameStats {
    pub name: String,
    /// 0 if unknown
    pub fps: u32,
    pub gpu_percent: Option<u32>,
    /// 0 if unknown
    pub gpu_temp: u32,
}

struct Game {
    window: HWND,
    pid: u32,
    name: String,
}

pub fn run(state: &AppState) {
    let mut game: Option<Game> = None;
    let mut checked_pid = 0;
    let mut gpu: Option<Gpu> = None;
    loop {
        sleep(POLL_INTERVAL);

        // The game stays the game while another window is in front, as with a second monitor
        if game.as_ref().is_some_and(|g| unsafe { !IsWindow(Some(g.window)).as_bool() || IsIconic(g.window).as_bool() }) {
            game = None;
            checked_pid = 0;
        }
        let front = unsafe { GetForegroundWindow() };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(front, Some(&mut pid)); }
        if pid != checked_pid {
            checked_pid = pid;
            if let Some(path) = process_path(pid).filter(|p| is_game(p, &known_games())) {
                game = Some(Game { window: front, pid, name: game_name(&window_title(front), &path) });
            }
        }

        let Some(current) = &game else {
            // The card is left alone without a game, asking a sleeping laptop card wakes it up
            gpu = None;
            crate::fps::watch(0);
            *state.game.lock().unwrap() = None;
            continue;
        };
        crate::fps::watch(current.pid);
        let (gpu_percent, gpu_temp) = gpu.get_or_insert_with(Gpu::open).read(current.pid);
        *state.game.lock().unwrap() = Some(GameStats { name: current.name.clone(), fps: crate::fps::current(), gpu_percent, gpu_temp });
    }
}

fn process_path(pid: u32) -> Option<String> {
    if pid == 0 { return None; }
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let result = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut length);
        let _ = CloseHandle(process);
        result.ok()?;
        Some(String::from_utf16_lossy(&buffer[..length as usize]))
    }
}

fn window_title(window: HWND) -> String {
    let mut buffer = [0u16; 256];
    let length = unsafe { GetWindowTextW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

/// The programs Windows' own Game Mode has recognised as games, in lower case
fn known_games() -> Vec<String> {
    let mut games = vec![];
    unsafe {
        let mut root = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!(r"System\GameConfigStore\Children"), None, KEY_READ, &mut root).is_err() { return games; }
        for index in 0.. {
            let mut key = [0u16; 256];
            let mut key_length = key.len() as u32;
            if RegEnumKeyExW(root, index, Some(PWSTR(key.as_mut_ptr())), &mut key_length, None, None, None, None).is_err() { break; }
            let mut path = [0u16; 1024];
            let mut bytes = (path.len() * 2) as u32;
            if RegGetValueW(root, PCWSTR(key.as_ptr()), w!("MatchedExeFullPath"), RRF_RT_REG_SZ, None, Some(path.as_mut_ptr().cast()), Some(&mut bytes)).is_ok() {
                games.push(String::from_utf16_lossy(&path[..(bytes as usize / 2).saturating_sub(1)]).to_lowercase());
            }
        }
        let _ = RegCloseKey(root);
    }
    games
}

fn is_game(path: &str, known: &[String]) -> bool {
    let path = path.to_lowercase();
    let file = path.rsplit('\\').next().unwrap_or_default();
    if NOT_GAMES.iter().any(|name| file.contains(name)) { return false; }
    known.contains(&path) || GAME_FOLDERS.iter().any(|folder| path.contains(folder))
}

fn game_name(title: &str, path: &str) -> String {
    let title = any_ascii(&title.replace(['™', '®', '©'], ""));
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if !title.is_empty() { return title; }
    Path::new(path).file_stem().map(|s| any_ascii(&s.to_string_lossy())).unwrap_or_else(|| "Game".into())
}

// ---- Graphics card ----

type NvmlInit = unsafe extern "C" fn() -> i32;
type NvmlHandle = unsafe extern "C" fn(u32, *mut usize) -> i32;
type NvmlTemperature = unsafe extern "C" fn(usize, u32, *mut u32) -> i32;

/// The load comes from Windows and works with every card, the temperature only from NVIDIA's driver
struct Gpu {
    query: Option<(PDH_HQUERY, PDH_HCOUNTER)>,
    temperature: Option<(NvmlTemperature, usize)>,
}

impl Gpu {
    fn open() -> Gpu {
        unsafe {
            let mut query = PDH_HQUERY::default();
            let mut counter = PDH_HCOUNTER::default();
            let opened = PdhOpenQueryW(None, 0, &mut query) == 0
                && PdhAddEnglishCounterW(query, w!(r"\GPU Engine(*)\Utilization Percentage"), 0, &mut counter) == 0;
            if opened { PdhCollectQueryData(query); }
            Gpu { query: opened.then_some((query, counter)), temperature: Self::nvidia() }
        }
    }

    unsafe fn nvidia() -> Option<(NvmlTemperature, usize)> {
        let library = LoadLibraryW(w!("nvml.dll")).ok()?;
        let init: NvmlInit = std::mem::transmute(GetProcAddress(library, s!("nvmlInit_v2"))?);
        let handle: NvmlHandle = std::mem::transmute(GetProcAddress(library, s!("nvmlDeviceGetHandleByIndex_v2"))?);
        let temperature: NvmlTemperature = std::mem::transmute(GetProcAddress(library, s!("nvmlDeviceGetTemperature"))?);
        let mut device = 0;
        (init() == 0 && handle(0, &mut device) == 0).then_some((temperature, device))
    }

    fn read(&self, pid: u32) -> (Option<u32>, u32) {
        let mut degrees = 0;
        if let Some((temperature, device)) = self.temperature {
            if unsafe { temperature(device, 0, &mut degrees) } != 0 { degrees = 0; }
        }
        (self.load(pid), degrees)
    }

    fn load(&self, pid: u32) -> Option<u32> {
        let (query, counter) = self.query?;
        unsafe {
            if PdhCollectQueryData(query) != 0 { return None; }
            let (mut bytes, mut count) = (0u32, 0u32);
            PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None);
            if bytes == 0 { return None; }
            let mut buffer = vec![0u64; bytes as usize / 8 + 1];
            let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, Some(items)) != 0 { return None; }
            let items: Vec<(String, f64)> = std::slice::from_raw_parts(items, count as usize).iter()
                .filter(|i| i.FmtValue.CStatus == 0)
                .map(|i| (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.doubleValue))
                .collect();
            card_load(&items, pid)
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        if let Some((query, _)) = self.query { unsafe { PdhCloseQuery(query); } }
    }
}

/// The load of the card the game draws on, from every program that uses it.
/// Instances look like pid_1234_luid_0x00000000_0x0000A1B2_phys_0_eng_0_engtype_3D.
fn card_load(items: &[(String, f64)], pid: u32) -> Option<u32> {
    let engine = |name: &str| name.split_once("_luid_").map(|(_, rest)| rest.to_string());
    let own = format!("pid_{pid}_");
    let busiest = items.iter()
        .filter(|(name, _)| name.starts_with(&own) && name.ends_with("engtype_3D"))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .and_then(|(name, _)| engine(name))?;
    let total: f64 = items.iter().filter(|(name, _)| engine(name).as_ref() == Some(&busiest)).map(|(_, load)| load).sum();
    Some(total.round().clamp(0.0, 100.0) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_are_told_from_other_programs() {
        let known = vec![r"c:\games\mygame\mygame.exe".to_string(), r"c:\roblox\robloxstudiobeta.exe".to_string()];
        assert!(is_game(r"C:\Games\MyGame\MyGame.exe", &known));
        assert!(is_game(r"D:\SteamLibrary\steamapps\common\PEAK\PEAK.exe", &known));
        assert!(!is_game(r"C:\Roblox\RobloxStudioBeta.exe", &known));
        assert!(!is_game(r"D:\SteamLibrary\steamapps\common\wallpaper_engine\wallpaper64.exe", &known));
        assert!(!is_game(r"C:\Program Files\Google\Chrome\Application\chrome.exe", &known));
    }

    #[test]
    fn the_load_is_of_the_card_the_game_uses() {
        let item = |pid: u32, card: u32, kind: &str, load: f64| (format!("pid_{pid}_luid_0x0_0x{card}_phys_0_eng_0_engtype_{kind}"), load);
        let items = [item(7, 1, "3D", 80.0), item(9, 1, "3D", 6.4), item(9, 2, "3D", 50.0), item(7, 2, "3D", 1.0), item(7, 1, "Copy", 30.0)];
        assert_eq!(card_load(&items, 7), Some(86));
        assert_eq!(card_load(&items, 5), None);
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(game_name("Forza Horizon 4™ ", r"C:\x\ForzaHorizon4.exe"), "Forza Horizon 4");
        assert_eq!(game_name("", r"C:\x\cs2.exe"), "cs2");
    }
}
