//! Reads what is playing from Windows' own media controls, the ones behind the volume flyout.

use crate::state::{AppState, MediaStats};
use any_ascii::any_ascii;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Media::MediaPlaybackType;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;

const POLL_INTERVAL: Duration = Duration::from_millis(500);
const RETRY_INTERVAL: Duration = Duration::from_secs(5);
/// A paused film stays on the video screen this long
const PAUSED_VIDEO_HOLD: Duration = Duration::from_secs(60);
const TICKS_PER_SECOND: i64 = 10_000_000;

// Browsers report everything as music, so the app decides where Windows can't tell
const VIDEO_APPS: &[&str] = &[
    "chrome", "msedge", "firefox", "308046b0af4a39cb", "brave", "opera", "vivaldi", "chromium", "netflix", "disney", "primevideo",
    "amazonvideo", "plex", "kodi", "vlc", "mpc-", "mpv", "potplayer", "zunevideo", "movies", "appletv", "twitch", "jellyfin", "stremio",
];
const MUSIC_APPS: &[&str] = &["spotify", "music", "itunes", "tidal", "deezer", "foobar", "aimp", "winamp", "soundcloud", "podcast"];

pub fn run(state: &AppState) {
    unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
    let mut current = String::new();
    let mut last_played: Option<Instant> = None;
    loop {
        let Ok(manager) = Manager::RequestAsync().and_then(|request| request.get()) else {
            sleep(RETRY_INTERVAL);
            continue;
        };
        while let Ok(mut media) = read(&manager, &mut current) {
            if media.media_status == "playing" { last_played = Some(Instant::now()); }
            media.media_video &= last_played.is_some_and(|t| t.elapsed() < PAUSED_VIDEO_HOLD);
            *state.media_info.lock().unwrap() = media;
            sleep(POLL_INTERVAL);
        }
        *state.media_info.lock().unwrap() = stopped();
        sleep(POLL_INTERVAL);
    }
}

fn stopped() -> MediaStats {
    MediaStats { media_status: "stopped".into(), ..Default::default() }
}

/// The session that plays, or else the paused one that was shown last
fn read(manager: &Manager, current: &mut String) -> Result<MediaStats> {
    let mut best: Option<(u8, String, MediaStats)> = None;
    for session in manager.GetSessions()? {
        // A session can close at any moment, that is no reason to drop the others
        let Ok((app, media)) = describe(&session) else { continue };
        if media.media_name.is_empty() { continue; }
        let rank = match (media.media_status == "playing", app == *current) { (true, true) => 3, (true, false) => 2, (false, true) => 1, _ => 0 };
        if best.as_ref().is_none_or(|(top, ..)| rank > *top) { best = Some((rank, app, media)); }
    }
    let Some((_, app, media)) = best else {
        current.clear();
        return Ok(stopped());
    };
    *current = app;
    Ok(media)
}

fn describe(session: &Session) -> Result<(String, MediaStats)> {
    let app = session.SourceAppUserModelId()?.to_string();
    let playback = session.GetPlaybackInfo()?;
    let status = playback.PlaybackStatus()?;
    let playing = status == Status::Playing;
    if !playing && status != Status::Paused && status != Status::Changing { return Ok((app, stopped())); }

    let details = session.TryGetMediaPropertiesAsync()?.get()?;
    let is_video_type = playback.PlaybackType().and_then(|t| t.Value()).is_ok_and(|t| t == MediaPlaybackType::Video);
    let rate = playback.PlaybackRate().and_then(|r| r.Value()).unwrap_or(1.0);
    let (position, length) = timeline(session, playing, rate).unwrap_or((0, 0));

    let title = details.Title()?.to_string();
    let title = title.trim();
    let media = MediaStats {
        media_status: if playing { "playing" } else { "paused" }.into(),
        media_name: if title.eq_ignore_ascii_case("unknown") { String::new() } else { any_ascii(title) },
        media_author: any_ascii(&details.Artist()?.to_string()),
        media_album: any_ascii(&details.AlbumTitle()?.to_string()),
        media_video: length > 0 && is_video(&app, is_video_type),
        media_position: position,
        media_length: length,
    };
    Ok((app, media))
}

fn is_video(app: &str, is_video_type: bool) -> bool {
    let app = app.to_lowercase();
    if MUSIC_APPS.iter().any(|name| app.contains(name)) { return false; }
    is_video_type || VIDEO_APPS.iter().any(|name| app.contains(name))
}

/// Position and length in seconds. Apps only report the position now and then, the rest is the time since.
fn timeline(session: &Session, playing: bool, rate: f64) -> Result<(i64, i64)> {
    let timeline = session.GetTimelineProperties()?;
    let start = timeline.StartTime()?.Duration;
    let length = timeline.EndTime()?.Duration - start;
    let now = unsafe { GetSystemTimeAsFileTime() };
    let now = ((now.dwHighDateTime as i64) << 32) | now.dwLowDateTime as i64;
    let since = if playing { now - timeline.LastUpdatedTime()?.UniversalTime } else { 0 };
    Ok(advance(timeline.Position()?.Duration - start, length, since, rate))
}

fn advance(position: i64, length: i64, since: i64, rate: f64) -> (i64, i64) {
    if length <= 0 { return (0, 0); }
    // Apps that never set the time of the update would give a nonsense offset
    let since = if (0..=length).contains(&since) { since } else { 0 };
    let position = (position + (since as f64 * rate) as i64).clamp(0, length);
    (position / TICKS_PER_SECOND, length / TICKS_PER_SECOND)
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = TICKS_PER_SECOND;

    #[test]
    fn position_runs_on_between_reports() {
        assert_eq!(advance(60 * S, 600 * S, 5 * S, 1.0), (65, 600));
        assert_eq!(advance(60 * S, 600 * S, 5 * S, 2.0), (70, 600));
        assert_eq!(advance(598 * S, 600 * S, 5 * S, 1.0), (600, 600), "never past the end");
        assert_eq!(advance(60 * S, 600 * S, 9_999_999 * S, 1.0), (60, 600), "update time missing");
        assert_eq!(advance(60 * S, 0, 5 * S, 1.0), (0, 0), "live streams have no length");
    }

    #[test]
    fn apps_decide_between_video_and_music() {
        assert!(is_video("Chrome", false));
        assert!(is_video("4DF9E0F8.Netflix_mcm4njqhnhss8!Netflix.App", false));
        assert!(is_video("SomePlayer.exe", true));
        assert!(!is_video("Spotify.exe", false));
        assert!(!is_video("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App", true));
        assert!(!is_video("SomePlayer.exe", false));
    }
}
