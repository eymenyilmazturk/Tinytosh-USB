#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod fps;
#[cfg(windows)]
mod game;
#[cfg(windows)]
mod media;
mod flash;
mod proxy;
mod state;
mod usb;
mod visualizer;

use state::{AppState, DeviceScreen, FirmwareKind, MediaStats};
use std::env;
use std::thread;
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{TrayIconBuilder, TrayIconEvent, MouseButton, MouseButtonState};
use tauri::{Manager, WindowEvent, Size, LogicalSize}; 
use sysinfo::{System, Disks, Networks}; 
use usb::LinkStatus;
use tauri_plugin_autostart::ManagerExt;
use mac_address::get_mac_address;
#[cfg(not(windows))]
use any_ascii::any_ascii;
#[cfg(target_os = "linux")]
use futures::StreamExt;
#[cfg(target_os = "linux")]
use nowhear::{MediaEvent, MediaSourceBuilder, MediaSource};

// Main Loop
const LOOP_INTERVAL_MS: u64 = 1000;          // Base speed of the main background loop

// Tray Icon Badge
const TRAY_ID: &str = "main";
const TRAY_BADGE_DIAMETER: f32 = 0.46;      // Badge size as a fraction of the tray icon
const TRAY_BADGE_GAP: f32 = 0.06;           // Transparent cut-out around the badge, so it reads on any menu bar
const TRAY_BADGE_RING: f32 = 0.11;          // Ring thickness for the hollow badges
const TRAY_GREEN: [u8; 3] = [52, 199, 89];
const TRAY_AMBER: [u8; 3] = [255, 159, 10];
const TRAY_GRAY: [u8; 3] = [142, 142, 147];

// A full sync on the device can take a while when a server is slow, it answers afterwards
const FETCH_CONFIG_TIMEOUT: Duration = Duration::from_secs(45);
const SAVE_CONFIG_TIMEOUT: Duration = Duration::from_secs(45);

const WINDOW_MIN_WIDTH: f64 = 760.0;        
const WINDOW_MIN_HEIGHT: f64 = 600.0;       

// Structs

#[derive(serde::Serialize)]
struct BridgeStats {
    pc_id: String,
    cpu_percent: f32,
    net_down_kb: u64, 
    mem_percent: f64,
    disk_percent: u64,
    audio_playing: bool,
    /// Empty while no game is running
    game: String,
    fps: u32,
    gpu_percent: Option<u32>,
    gpu_temp: u32,
    #[serde(flatten)]
    media: MediaStats,
}

#[derive(serde::Serialize)]
struct PortStatus {
    ports: Vec<String>,
    connected: Option<String>,
    status_text: String,
}

// Commands

#[tauri::command]
fn set_autostart(app: tauri::AppHandle, enable: bool) -> Result<(), String> {
    let autostart_manager = app.autolaunch();
    if enable {
        autostart_manager.enable().map_err(|e| e.to_string())?;
    } else {
        autostart_manager.disable().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn check_autostart(app: tauri::AppHandle) -> bool {
    app.autolaunch().is_enabled().unwrap_or(false)
}

#[tauri::command]
fn get_stats(state: tauri::State<AppState>) -> String {
    state.stats.lock().unwrap().clone()
}

#[tauri::command]
fn get_ports(state: tauri::State<AppState>) -> PortStatus {
    let ports = serialport::available_ports()
        .map(|p| p.into_iter().map(|x| x.port_name).collect())
        .unwrap_or_default();
    let connected = match &*state.link.lock().unwrap() {
        LinkStatus::Connected(port) => Some(port.clone()),
        _ => None,
    };
    let status_text = state.status_msg.lock().unwrap().clone();

    PortStatus { ports, connected, status_text }
}

#[tauri::command]
fn get_logs(state: tauri::State<AppState>) -> Vec<String> {
    let mut l = state.device_logs.lock().unwrap();
    let cp = l.clone();
    l.clear();
    cp
}

#[tauri::command]
fn toggle_logging(state: tauri::State<AppState>, enable: bool) {
    *state.log_reading_enabled.lock().unwrap() = enable;
    if !enable {
        state.device_logs.lock().unwrap().clear();
    }
}

/// An empty port name disconnects and stays disconnected until the user connects again.
#[tauri::command]
fn toggle_connection(state: tauri::State<AppState>, port_name: String) {
    *state.manual_disconnect.lock().unwrap() = port_name.is_empty();
    *state.requested_port.lock().unwrap() = port_name;
}

// The commands below wait for the device, (async) keeps that off the window's thread

#[tauri::command(async)]
fn fetch_device_data(state: tauri::State<AppState>) -> Result<String, String> {
    state.config.clear();
    state.send("GET_UPDATE\n".into())?;
    state.config.wait(FETCH_CONFIG_TIMEOUT).ok_or_else(|| "Device timeout".into())
}

#[tauri::command(async)]
fn save_device_settings(state: tauri::State<AppState>, json_payload: String) -> Result<(), String> {
    state.save_result.clear();
    state.send(format!("SAVE_CFG:{}\n", json_payload))?;
    match state.save_result.wait(SAVE_CONFIG_TIMEOUT).as_deref() {
        Some("SAVE_OK") => Ok(()),
        Some(_) => Err("The device rejected the settings".into()),
        None => Err("Device timeout".into()),
    }
}

#[derive(serde::Serialize)]
struct ApiCheck {
    code: u16,
    body: String,
    ms: u64,
}

/// Runs a request the way the device's own ones are run, for the API status list.
#[tauri::command(async)]
fn check_api(request: proxy::DeviceRequest) -> ApiCheck {
    let started = Instant::now();
    let (code, body) = proxy::perform(&ureq::agent(), &request);
    ApiCheck { code, body, ms: started.elapsed().as_millis() as u64 }
}

#[tauri::command]
fn send_device_command(state: tauri::State<AppState>, command: String) -> Result<(), String> {
    if !["next", "prev", "lock", "sync", "restart"].contains(&command.as_str()) {
        return Err("Unknown command".into());
    }
    state.send(format!("CMD:{}\n", command))
}

/// Switches the device to a screen
#[tauri::command]
fn show_screen(state: tauri::State<AppState>, id: u8) -> Result<(), String> {
    state.send(format!("CMD:show:{}\n", id))
}

/// Unsaved settings, used only for the previews. Empty text ends that.
#[tauri::command]
fn set_draft(state: tauri::State<AppState>, json_payload: String) -> Result<(), String> {
    state.send(format!("DRAFT:{}\n", json_payload))
}

/// Whether frames can be counted: ready, denied, sign_out, unknown or unsupported
#[tauri::command]
fn fps_status() -> &'static str {
    #[cfg(windows)]
    return fps::status();
    #[cfg(not(windows))]
    "unsupported"
}

#[tauri::command(async)]
fn allow_fps() -> Result<(), String> {
    #[cfg(windows)]
    return fps::ask_permission();
    #[cfg(not(windows))]
    Err("Only available on Windows".into())
}

/// Asks the device to draw screens for the window without showing them, they arrive in `get_screen`
#[tauri::command]
fn request_previews(state: tauri::State<AppState>, ids: Vec<u8>) -> Result<(), String> {
    state.send(ids.iter().map(|id| format!("PREVIEW:{}\n", id)).collect())
}

/// Returns the previews that arrived since the last call, and the live picture if it isn't the `seen` one
#[tauri::command]
fn get_screen(state: tauri::State<AppState>, seen: u64) -> DeviceScreen {
    state.screen.lock().unwrap().news(seen)
}

#[derive(serde::Serialize)]
struct FirmwareStatus {
    /// The version that ships with the app
    bundled: &'static str,
    /// What is on Tinytosh, empty when unknown or not Tinytosh USB
    device: String,
    /// "install" when the board has other firmware, "update" when it is older, else empty
    offer: &'static str,
    port: String,
}

/// Version numbers like 3.2.0, compared part by part. An empty one is older than any other.
fn version_parts(version: &str) -> Vec<u32> {
    version.split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

#[tauri::command]
fn firmware_status(state: tauri::State<AppState>) -> FirmwareStatus {
    let seen = state.firmware.lock().unwrap().clone();
    let connected = matches!(&*state.link.lock().unwrap(), LinkStatus::Connected(port) if *port == seen.port);
    let (device, offer) = match &seen.kind {
        FirmwareKind::Tinytosh(version) if connected => {
            let older = version_parts(version) < version_parts(flash::FIRMWARE_VERSION);
            (version.clone(), if older { "update" } else { "" })
        }
        FirmwareKind::Other if !connected => (String::new(), "install"),
        _ => (String::new(), ""),
    };
    FirmwareStatus { bundled: flash::FIRMWARE_VERSION, device, offer, port: seen.port }
}

#[tauri::command]
fn install_firmware(app: tauri::AppHandle, port_name: String, erase: bool) -> Result<(), String> {
    flash::start(app, port_name, erase)
}

#[tauri::command]
fn install_progress(state: tauri::State<AppState>) -> flash::Progress {
    state.flash.lock().unwrap().clone()
}

#[derive(Clone, Copy, PartialEq)]
enum TrayStatus { Usb, Connecting, Disconnected }

const TRAY_STATUSES: [TrayStatus; 3] = [TrayStatus::Usb, TrayStatus::Connecting, TrayStatus::Disconnected];

fn render_tray_icon(base: &tauri::image::Image<'_>, status: TrayStatus) -> tauri::image::Image<'static> {
    let (width, height) = (base.width(), base.height());
    let mut rgba = base.rgba().to_vec();

    let size = width.min(height) as f32;
    let radius = size * TRAY_BADGE_DIAMETER / 2.0;
    let ring = (size * TRAY_BADGE_RING).max(1.5);
    let cut_radius = radius + size * TRAY_BADGE_GAP;
    let (cx, cy) = (width as f32 - radius, height as f32 - radius);

    let (color, hollow, half_filled) = match status {
        TrayStatus::Usb => (TRAY_GREEN, false, false),
        TrayStatus::Connecting => (TRAY_AMBER, true, true),
        TrayStatus::Disconnected => (TRAY_GRAY, true, false),
    };

    for y in 0..height {
        for x in 0..width {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let dist = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
            let i = ((y * width + x) * 4) as usize;

            let keep = (dist - cut_radius).clamp(0.0, 1.0);
            rgba[i + 3] = (rgba[i + 3] as f32 * keep) as u8;

            let inside = (radius - dist + 0.5).clamp(0.0, 1.0);
            let mut coverage = if hollow { inside * (dist - (radius - ring) + 0.5).clamp(0.0, 1.0) } else { inside };
            if half_filled { coverage = coverage.max(inside * (cx - px + 0.5).clamp(0.0, 1.0)); }
            if coverage <= 0.0 { continue; }

            let base_alpha = rgba[i + 3] as f32 / 255.0;
            let out_alpha = coverage + base_alpha * (1.0 - coverage);
            for c in 0..3 {
                let blended = color[c] as f32 * coverage + rgba[i + c] as f32 * base_alpha * (1.0 - coverage);
                rgba[i + c] = (blended / out_alpha) as u8;
            }
            rgba[i + 3] = (out_alpha * 255.0) as u8;
        }
    }

    tauri::image::Image::new_owned(rgba, width, height)
}

fn tray_tooltip(status: TrayStatus, connection: &str) -> String {
    match status {
        TrayStatus::Usb => format!("Tinytosh: Connected via USB ({})", connection),
        TrayStatus::Connecting => format!("Tinytosh: Connecting ({})...", connection),
        TrayStatus::Disconnected => "Tinytosh: Not connected".to_string(),
    }
}

fn update_tray(app_handle: &tauri::AppHandle, icons: &[tauri::image::Image<'static>], status: TrayStatus, connection: &str, last: &mut Option<(TrayStatus, String)>) {
    let tooltip = tray_tooltip(status, connection);
    if last.as_ref() == Some(&(status, tooltip.clone())) { return; }
    if let Some(tray) = app_handle.tray_by_id(TRAY_ID) {
        let index = TRAY_STATUSES.iter().position(|s| *s == status).unwrap_or(0);
        let _ = tray.set_icon(Some(icons[index].clone()));
        let _ = tray.set_tooltip(Some(tooltip.as_str()));
    }
    *last = Some((status, tooltip));
}

fn show_window_safely(app_handle: &tauri::AppHandle, window: tauri::WebviewWindow) {
    #[cfg(target_os = "macos")]
    let _ = app_handle.set_activation_policy(tauri::ActivationPolicy::Regular);

    let _ = window.set_min_size(Some(Size::Logical(LogicalSize { width: WINDOW_MIN_WIDTH, height: WINDOW_MIN_HEIGHT })));
    let _ = window.unminimize(); 
    let _ = window.show();
    *app_handle.state::<AppState>().mirror.lock().unwrap() = true;
    let _ = window.set_focus();
}

fn main() {
    let app_state = AppState::default();

    let my_pc_id = match get_mac_address() {
        Ok(Some(mac)) => {
            let mac_str = mac.to_string().replace(":", "").to_lowercase();
            let pid = std::process::id();
            if mac_str.len() >= 4 { format!("pc-{}:{}", &mac_str[mac_str.len() - 4..], pid) } 
            else { format!("pc-fallback-{}", pid) }
        }
        _ => format!("pc-fallback-{}", std::process::id()), 
    };

    tauri::Builder::default()
        // Opening the app again, from the Start menu for example, brings the running one forward:
        // only one program can use the USB port
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") { show_window_safely(app, w); }
        }))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--minimized"])))
        .manage(app_state) 
        .invoke_handler(tauri::generate_handler![
            get_stats, get_ports, toggle_connection, set_autostart, check_autostart,
            fetch_device_data, save_device_settings, send_device_command, show_screen, set_draft, fps_status, allow_fps, request_previews, get_screen, check_api, get_logs, toggle_logging,
            firmware_status, install_firmware, install_progress
        ])
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            let is_minimized = env::args().any(|a| a == "--minimized");

            #[cfg(target_os = "macos")]
            if is_minimized {
                let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            } else {
                let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
            }

            let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let show_i = MenuItem::with_id(app, "show", "Show", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_i, &quit_i])?;
            let base_icon = app.default_window_icon().unwrap().clone();
            let tray_icons: Vec<tauri::image::Image<'static>> = TRAY_STATUSES.iter().map(|s| render_tray_icon(&base_icon, *s)).collect();
            let disconnected_index = TRAY_STATUSES.iter().position(|s| *s == TrayStatus::Disconnected).unwrap();

            let _tray = TrayIconBuilder::with_id(TRAY_ID).icon(tray_icons[disconnected_index].clone())
                .tooltip(tray_tooltip(TrayStatus::Disconnected, ""))
                .menu(&menu)
                .on_menu_event(|app: &tauri::AppHandle, event| {
                    match event.id().as_ref() {
                        "quit" => app.exit(0),
                        "show" => { if let Some(w) = app.get_webview_window("main") { show_window_safely(app, w); } }
                        _ => {}
                    }
                })
                .on_tray_icon_event(|tray: &tauri::tray::TrayIcon, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        let app = tray.app_handle();
                        if let Some(w) = app.get_webview_window("main") {
                            
                            let is_visible = w.is_visible().unwrap_or(false);
                            let is_minimized = w.is_minimized().unwrap_or(false);
                            let is_focused = w.is_focused().unwrap_or(false);

                            if is_visible && !is_minimized && is_focused { 
                                let _ = w.hide();
                                *app.state::<AppState>().mirror.lock().unwrap() = false;
                                
                                #[cfg(target_os = "macos")]
                                let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
                            } else { 
                                show_window_safely(app, w); 
                            }
                        }
                    }
                })
                .build(app)?;
            
            let app_handle_media = app.handle().clone();
            #[cfg(windows)]
            thread::spawn(move || media::run(&app_handle_media.state::<AppState>()));
            #[cfg(windows)]
            {
                let app_handle_game = app.handle().clone();
                thread::spawn(move || game::run(&app_handle_game.state::<AppState>()));
                thread::spawn(fps::run);
            }

            #[cfg(target_os = "linux")]
            tauri::async_runtime::spawn(async move {
                match MediaSourceBuilder::new().build().await {
                    Ok(source) => {                        
                        let mut current_player: Option<String> = None;

                        if let Ok(players) = source.list_players().await {
                            for player_name in players {
                                if let Ok(info) = source.get_player(&player_name).await {
                                    let title = info.current_track.as_ref().map(|t| t.title.trim().to_string()).unwrap_or_default();
                                    let has_title = !title.is_empty() && title.to_lowercase() != "unknown";
                                    if !has_title { continue; }
                                    
                                    let status = format!("{:?}", info.playback_state).to_lowercase();
                                    if status == "playing" || status == "paused" {
                                        current_player = Some(player_name.clone());
                                        let state = app_handle_media.state::<AppState>();
                                        let mut m = state.media_info.lock().unwrap();
                                        m.media_status = status.clone();
                                        if let Some(track) = info.current_track {
                                            m.media_name = any_ascii(&track.title);
                                            m.media_author = any_ascii(&track.artist.join(", "));
                                            m.media_album = any_ascii(&track.album.unwrap_or_default());
                                        }
                                        if status == "playing" { break; }
                                    }
                                }
                            }
                        }

                        if let Ok(mut stream) = source.event_stream().await {
                            while let Some(event) = stream.next().await {
                                if matches!(event, MediaEvent::PositionChanged { .. }) { continue; }

                                match event {
                                    MediaEvent::TrackChanged { player_name, .. } | MediaEvent::StateChanged { player_name, .. } => {
                                        if let Ok(info) = source.get_player(&player_name).await {
                                            let status = format!("{:?}", info.playback_state).to_lowercase();
                                            let title = info.current_track.as_ref().map(|t| t.title.trim().to_string()).unwrap_or_default();
                                            let has_title = !title.is_empty() && title.to_lowercase() != "unknown";

                                            if status == "stopped" || (!has_title && current_player.as_ref() == Some(&player_name)) {
                                                if current_player.as_ref() == Some(&player_name) {
                                                    current_player = None;
                                                    let state = app_handle_media.state::<AppState>();
                                                    let mut m = state.media_info.lock().unwrap();
                                                    m.media_status = "stopped".to_string();
                                                    m.media_name = String::new();
                                                    m.media_author = String::new();
                                                    m.media_album = String::new();
                                                }
                                            } else if has_title {
                                                let is_stealing_focus = status == "playing";
                                                let is_current = current_player.as_ref() == Some(&player_name);

                                                if is_stealing_focus || is_current {
                                                    current_player = Some(player_name.clone());
                                                    let state = app_handle_media.state::<AppState>();
                                                    let mut m = state.media_info.lock().unwrap();
                                                    m.media_status = status.clone();
                                                    if let Some(track) = info.current_track {
                                                        m.media_name = any_ascii(&track.title);
                                                        m.media_author = any_ascii(&track.artist.join(", "));
                                                        m.media_album = any_ascii(&track.album.unwrap_or_default());
                                                    }
                                                }
                                            }
                                        }
                                    },
                                    MediaEvent::PlayerRemoved { player_name } => {
                                        if current_player.as_ref() == Some(&player_name) {
                                            current_player = None;
                                            let state = app_handle_media.state::<AppState>();
                                            let mut m = state.media_info.lock().unwrap();
                                            m.media_status = "stopped".to_string();
                                            m.media_name = String::new();
                                            m.media_author = String::new();
                                            m.media_album = String::new();
                                        }
                                    },
                                    _ => {}
                                }

                                if current_player.is_none() {
                                    if let Ok(players) = source.list_players().await {
                                        for p_name in players {
                                            if let Ok(info) = source.get_player(&p_name).await {
                                                let status = format!("{:?}", info.playback_state).to_lowercase();
                                                let title = info.current_track.as_ref().map(|t| t.title.trim().to_string()).unwrap_or_default();
                                                let has_title = !title.is_empty() && title.to_lowercase() != "unknown";
                                                
                                                if has_title && (status == "playing" || status == "paused") {
                                                    current_player = Some(p_name.clone());
                                                    let state = app_handle_media.state::<AppState>();
                                                    let mut m = state.media_info.lock().unwrap();
                                                    m.media_status = status;
                                                    if let Some(track) = info.current_track {
                                                        m.media_name = any_ascii(&track.title);
                                                        m.media_author = any_ascii(&track.artist.join(", "));
                                                        m.media_album = any_ascii(&track.album.unwrap_or_default());
                                                    }
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Err(_) => {}
                }
            });

            #[cfg(target_os = "macos")]
            thread::spawn(move || {
                let state = app_handle_media.state::<AppState>();
                
                loop {
                    let mut m = state.media_info.lock().unwrap();
                    
                    if let Some(info) = mediaremote_rs::get_now_playing() {
                        let title = info.title.trim().to_string();
                        let has_title = !title.is_empty() && title.to_lowercase() != "unknown";
                        
                        if !has_title {
                            m.media_status = "stopped".to_string();
                            m.media_name = String::new();
                            m.media_author = String::new();
                            m.media_album = String::new();
                        } else {
                            m.media_status = if info.playing { "playing".to_string() } else { "paused".to_string() };
                            m.media_name = any_ascii(&title);
                            m.media_author = any_ascii(&info.artist.unwrap_or_default());
                            m.media_album = any_ascii(&info.album.unwrap_or_default());
                        }
                    } else {
                        m.media_status = "stopped".to_string();
                        m.media_name = String::new();
                        m.media_author = String::new();
                        m.media_album = String::new();
                    }
                    
                    drop(m);
                    thread::sleep(Duration::from_millis(1000));
                }
            });

            let app_handle_usb = app.handle().clone();
            thread::spawn(move || usb::run(&app_handle_usb.state::<AppState>()));

            let app_handle_visualizer = app.handle().clone();
            thread::spawn(move || visualizer::run(&app_handle_visualizer.state::<AppState>()));
            let app_handle_playback = app.handle().clone();
            thread::spawn(move || visualizer::watch_playback(&app_handle_playback.state::<AppState>()));

            let args: Vec<String> = env::args().collect();
            if !args.contains(&"--minimized".to_string()) {
                if let Some(w) = app.get_webview_window("main") { 
                    show_window_safely(&app.handle(), w); 
                }
            }

            let app_handle = app.handle().clone();
            let thread_pc_id = my_pc_id.clone();
            
            thread::spawn(move || {
                let state = app_handle.state::<AppState>();
                let mut sys = System::new_all();
                let mut disks = Disks::new_with_refreshed_list();
                let mut networks = Networks::new_with_refreshed_list(); 
                
                let mut last_tray: Option<(TrayStatus, String)> = None;

                loop {
                    let (tray_status, tray_connection) = match state.link.lock().unwrap().clone() {
                        LinkStatus::Connected(port) => (TrayStatus::Usb, port),
                        LinkStatus::Connecting(port) => (TrayStatus::Connecting, port),
                        LinkStatus::Disconnected => (TrayStatus::Disconnected, String::new()),
                    };
                    update_tray(&app_handle, &tray_icons, tray_status, &tray_connection, &mut last_tray);

                    sys.refresh_cpu_usage(); 
                    sys.refresh_memory();
                    disks.refresh_list(); 
                    networks.refresh(); 

                    let cpu = sys.global_cpu_usage(); 
                    let ram = sys.used_memory() as f64 / sys.total_memory() as f64 * 100.0;
                    
                    let disk_usage = disks.list().iter()
                        .find(|d| d.mount_point().to_str() == Some("/")) 
                        .or_else(|| disks.list().iter().find(|d| d.mount_point().to_str() == Some("C:\\"))) 
                        .map(|d| (d.total_space() - d.available_space()) * 100 / d.total_space())
                        .unwrap_or(0);

                    let total_rx_bytes: u64 = networks.iter().map(|(_, n)| n.received()).sum();
                    let download_kb = total_rx_bytes / 1024; 

                    let media_data = state.media_info.lock().unwrap().clone();

                    #[cfg(windows)]
                    let game = state.game.lock().unwrap().clone().map(|g| (g.name, g.fps, g.gpu_percent, g.gpu_temp)).unwrap_or_default();
                    #[cfg(not(windows))]
                    let game: (String, u32, Option<u32>, u32) = Default::default();

                    let data = BridgeStats { 
                        pc_id: thread_pc_id.clone(),
                        cpu_percent: cpu, 
                        net_down_kb: download_kb, 
                        mem_percent: ram, 
                        disk_percent: disk_usage,
                        audio_playing: *state.audio_playing.lock().unwrap(),
                        game: game.0,
                        fps: game.1,
                        gpu_percent: game.2,
                        gpu_temp: game.3,
                        media: media_data
                    };
                    
                    *state.stats.lock().unwrap() = serde_json::to_string(&data).unwrap_or("{}".to_string());
                    thread::sleep(Duration::from_millis(LOOP_INTERVAL_MS));
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| { 
            if let WindowEvent::CloseRequested { api, .. } = event { 
                window.hide().unwrap(); 
                *window.state::<AppState>().mirror.lock().unwrap() = false;
                api.prevent_close(); 
                #[cfg(target_os = "macos")]
                let _ = window.app_handle().set_activation_policy(tauri::ActivationPolicy::Accessory);
            } 
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}