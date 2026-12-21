//! Listens to what the PC is playing and turns it into levels for the device's visualizer screen.
//! The analysis comes from Tini, a desktop visualizer. Audio is only captured while the device asks
//! for it, and only the levels leave the PC.

use crate::state::AppState;
use std::time::Duration;

pub const WAVE_SAMPLES: usize = 128;

/// The device's settings, sent with VIZ_ON
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Request {
    pub bands: usize,
    pub sensitivity: f32,
    pub smooth: f32,
    pub auto_gain: bool,
}

impl Request {
    /// Reads `<bands>:<sensitivity>:<smoothing>:<auto gain>`
    pub fn parse(text: &str) -> Option<Request> {
        let values: Vec<u32> = text.split(':').map(|v| v.parse().ok()).collect::<Option<_>>()?;
        let [bands, sensitivity, smooth, auto_gain] = values[..] else { return None };
        if !(1..=64).contains(&bands) { return None; }
        Some(Request {
            bands: bands as usize,
            sensitivity: sensitivity.min(100) as f32 / 100.0,
            smooth: smooth.min(100) as f32 / 100.0,
            auto_gain: auto_gain != 0,
        })
    }
}

const FFT_SIZE: usize = 4096;
const FREQ_LOW: f32 = 35.0;
const FREQ_HIGH: f32 = 15_000.0;
const SILENCE_PEAK: f32 = 0.0002;

pub struct Analyzer {
    window: Vec<f32>,
    agc: f32,
    bands: Vec<f32>,
    peaks: Vec<f32>,
    fall_speed: Vec<f32>,
    hold: Vec<f32>,
    wave: [f32; WAVE_SAMPLES],
    loudness: f32,
}

impl Default for Analyzer {
    fn default() -> Self {
        let window = (0..FFT_SIZE).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / FFT_SIZE as f32).cos()).collect();
        Analyzer { window, agc: 0.8, bands: vec![], peaks: vec![], fall_speed: vec![], hold: vec![], wave: [0.0; WAVE_SAMPLES], loudness: 0.0 }
    }
}

impl Analyzer {
    /// `samples` are the newest FFT_SIZE mono samples, `dt` the seconds since the last call.
    pub fn update(&mut self, samples: &[f32], rate: f32, request: &Request, dt: f32) {
        let n = request.bands;
        if self.bands.len() != n {
            self.bands = vec![0.0; n];
            self.peaks = vec![0.0; n];
            self.fall_speed = vec![0.0; n];
            self.hold = vec![0.0; n];
        }
        let quiet = samples.iter().all(|s| s.abs() < SILENCE_PEAK);
        let ease = |seconds: f32| 1.0 - (-dt / seconds).exp();

        let mut raw = vec![0.0f32; n];
        if !quiet {
            let magnitudes = self.spectrum(samples);
            let bin_hz = rate / FFT_SIZE as f32;
            let ratio = (FREQ_HIGH.min(rate * 0.48) / FREQ_LOW).powf(1.0 / n as f32);
            let mut low = FREQ_LOW;
            for value in raw.iter_mut() {
                let (from, to) = (low / bin_hz, low * ratio / bin_hz);
                let magnitude = if to - from < 1.5 {
                    interpolate(&magnitudes, (from + to) / 2.0)  // narrow bass bands share bins
                } else {
                    let end = (to.ceil() as usize).min(magnitudes.len() - 1);
                    magnitudes[(from as usize).min(end)..end].iter().copied().fold(0.0, f32::max)
                };
                let db = 20.0 * (magnitude + 1e-9).log10() + 3.4 * (low / 1000.0).log2();
                *value = ((db + (request.sensitivity - 0.5) * 44.0 + 66.0) / 52.0).max(0.0);
                low *= ratio;
            }
        }

        let top = raw.iter().copied().fold(0.0, f32::max);
        if request.auto_gain {
            if top > self.agc { self.agc += (top - self.agc) * ease(0.08); }
            else if top > 0.12 { self.agc += (top - self.agc) * ease(5.0); }
            self.agc = self.agc.clamp(0.35, 2.2);
        } else {
            self.agc = 1.0;
        }
        let gain = if request.auto_gain { (0.62 + 0.6 * request.sensitivity) / self.agc } else { 1.0 };
        for value in raw.iter_mut() { *value = (*value * gain).powf(1.75).min(1.0); }

        let spread = 0.10 + 0.22 * request.smooth;
        let (rise, fall) = (ease(0.008 + 0.055 * request.smooth), ease(0.045 + 0.26 * request.smooth));
        for i in 0..n {
            let neighbours = raw[i.saturating_sub(1)] + raw[(i + 1).min(n - 1)];
            let target = raw[i] * (1.0 - 2.0 * spread) + spread * neighbours;
            let mut level = self.bands[i];
            level += (target - level) * if target > level { rise } else { fall };
            if level < 0.0008 { level = 0.0; }
            self.bands[i] = level;

            if level >= self.peaks[i] {
                self.peaks[i] = level;
                self.fall_speed[i] = 0.0;
                self.hold[i] = 0.28;
            } else if self.hold[i] > 0.0 {
                self.hold[i] -= dt;
            } else {
                self.fall_speed[i] += 2.1 * dt;
                self.peaks[i] = level.max(self.peaks[i] - self.fall_speed[i] * dt);
            }
        }
        self.update_wave(samples, quiet, request, dt);
    }

    /// An oscilloscope that starts at a zero crossing, so the wave stands still
    fn update_wave(&mut self, samples: &[f32], quiet: bool, request: &Request, dt: f32) {
        if quiet {
            let decay = (-dt / 0.08).exp();
            self.wave.iter_mut().for_each(|v| *v *= decay);
            return;
        }
        const STEP: usize = 14;
        let latest = FFT_SIZE - WAVE_SAMPLES * STEP - 1;
        let start = (latest - 900..=latest).rev().find(|&i| samples[i] <= 0.0 && samples[i + 1] > 0.0).unwrap_or(latest);
        let peak = samples.iter().fold(0.0f32, |top, s| top.max(s.abs()));
        self.loudness += (peak - self.loudness) * (1.0 - (-dt / if peak > self.loudness { 0.08 } else { 2.0 }).exp());
        let gain = if request.auto_gain { (0.4 + 1.2 * request.sensitivity) / self.loudness.max(0.005) } else { 0.4 + 2.4 * request.sensitivity };
        let follow = 1.0 - (-dt / (0.006 + 0.05 * request.smooth)).exp();
        for (i, value) in self.wave.iter_mut().enumerate() {
            let from = start + i * STEP;
            let mean = samples[from..from + STEP].iter().sum::<f32>() / STEP as f32;
            *value += ((mean * gain).tanh() - *value) * follow;
        }
    }

    fn spectrum(&self, samples: &[f32]) -> Vec<f32> {
        let bits = FFT_SIZE.trailing_zeros();
        let mut re = vec![0.0f32; FFT_SIZE];
        let mut im = vec![0.0f32; FFT_SIZE];
        for i in 0..FFT_SIZE {
            re[(i as u32).reverse_bits() as usize >> (32 - bits)] = samples[i] * self.window[i];
        }
        let mut length = 2;
        while length <= FFT_SIZE {
            let half = length / 2;
            for k in 0..half {
                let angle = -2.0 * std::f32::consts::PI * k as f32 / length as f32;
                let (sin, cos) = angle.sin_cos();
                for a in (k..FFT_SIZE).step_by(length) {
                    let b = a + half;
                    let (tr, ti) = (re[b] * cos - im[b] * sin, re[b] * sin + im[b] * cos);
                    (re[b], im[b]) = (re[a] - tr, im[a] - ti);
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            length *= 2;
        }
        (0..FFT_SIZE / 2).map(|i| re[i].hypot(im[i]) * 4.0 / FFT_SIZE as f32).collect()
    }

    /// The line described in the firmware's VisualizerService.h
    pub fn line(&self) -> String {
        let digit = |v: f32| (b'0' + (v * 63.0).round().clamp(0.0, 63.0) as u8) as char;
        let mut line = format!("VIZ:{:02}", self.bands.len());
        line.extend(self.bands.iter().chain(&self.peaks).map(|v| digit(*v)));
        line.extend(self.wave.iter().map(|v| (b'0' + (32.0 + v * 31.0).round().clamp(0.0, 63.0) as u8) as char));
        line.push('\n');
        line
    }
}

fn interpolate(values: &[f32], position: f32) -> f32 {
    let i = (position as usize).clamp(1, values.len() - 3);
    let t = (position - i as f32).clamp(0.0, 1.0);
    let (a, b, c, d) = (values[i - 1], values[i], values[i + 1], values[i + 2]);
    (b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))).max(0.0)
}

#[cfg(windows)]
pub use capture::{run, watch_playback};

#[cfg(not(windows))]
pub fn run(_state: &AppState) { loop { std::thread::sleep(Duration::from_secs(3600)); } }
#[cfg(not(windows))]
pub fn watch_playback(_state: &AppState) { loop { std::thread::sleep(Duration::from_secs(3600)); } }

#[cfg(windows)]
mod capture {
    use super::*;
    use std::collections::VecDeque;
    use std::thread::sleep;
    use std::time::Instant;
    use windows::core::Result;
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::*;

    const FRAME_INTERVAL: Duration = Duration::from_millis(33);
    const POLL_INTERVAL: Duration = Duration::from_millis(4);
    const IDLE_INTERVAL: Duration = Duration::from_millis(50);
    const RETRY_INTERVAL: Duration = Duration::from_millis(700);
    const DEVICE_CHECK_INTERVAL: Duration = Duration::from_millis(500);
    const PLAYING_HOLD: Duration = Duration::from_secs(5); // pauses between songs
    const PLAYING_PEAK: f32 = 0.0005;

    const FORMAT_FLOAT: u16 = 3;
    const FORMAT_EXTENSIBLE: u16 = 0xFFFE;

    pub fn run(state: &AppState) {
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
        loop {
            if state.visualizer.lock().unwrap().is_none() {
                sleep(IDLE_INTERVAL);
                continue;
            }
            // Fails when the output is unplugged or busy, a new one is usually there a moment later
            if unsafe { session(state) }.is_err() { sleep(RETRY_INTERVAL); }
        }
    }

    /// Keeps `audio_playing` up to date. This only reads the volume meter, nothing is captured.
    pub fn watch_playback(state: &AppState) {
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
        let mut last_sound: Option<Instant> = None;
        loop {
            if unsafe { output_peak() }.unwrap_or(0.0) > PLAYING_PEAK { last_sound = Some(Instant::now()); }
            // Paused music counts as silence, even if something else makes a sound
            if state.media_info.lock().unwrap().media_status == "paused" { last_sound = None; }
            *state.audio_playing.lock().unwrap() = last_sound.is_some_and(|t| t.elapsed() < PLAYING_HOLD);
            sleep(DEVICE_CHECK_INTERVAL);
        }
    }

    unsafe fn default_output() -> Result<IMMDevice> {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        enumerator.GetDefaultAudioEndpoint(eRender, eConsole)
    }

    unsafe fn output_peak() -> Result<f32> {
        default_output()?.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None)?.GetPeakValue()
    }

    unsafe fn device_id(device: &IMMDevice) -> Result<String> {
        let id = device.GetId()?;
        let text = id.to_string().unwrap_or_default();
        CoTaskMemFree(Some(id.0 as *const _));
        Ok(text)
    }

    unsafe fn session(state: &AppState) -> Result<()> {
        let device = default_output()?;
        let opened = device_id(&device)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;

        let format = client.GetMixFormat()?;
        let WAVEFORMATEX { wFormatTag, nChannels, nSamplesPerSec, nBlockAlign, wBitsPerSample, .. } = *format;
        // The sub format's first two bytes are the real tag
        let tag = if wFormatTag == FORMAT_EXTENSIBLE { *(format as *const u8).add(24).cast::<u16>() } else { wFormatTag };
        let started = client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 2_000_000, 0, format, None);
        CoTaskMemFree(Some(format as *const _));
        started?;

        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;

        let rate = nSamplesPerSec as f32;
        let sample_bytes = wBitsPerSample as usize / 8;
        let used_channels = nChannels.min(2) as usize;
        let mut samples: VecDeque<f32> = VecDeque::from(vec![0.0; FFT_SIZE]);
        let mut analyzer = Analyzer::default();
        let mut last_packet = Instant::now();
        let mut last_frame = Instant::now();
        let mut next_frame = Instant::now();
        let mut last_check = Instant::now();

        loop {
            let Some(request) = *state.visualizer.lock().unwrap() else { break };

            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut::<u8>(), 0u32, 0u32);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                for frame in 0..frames as usize {
                    let mut mixed = 0.0;
                    for channel in 0..if silent { 0 } else { used_channels } {
                        let sample = data.add(frame * nBlockAlign as usize + channel * sample_bytes);
                        mixed += match (tag, sample_bytes) {
                            (FORMAT_FLOAT, _) => sample.cast::<f32>().read_unaligned(),
                            (_, 2) => sample.cast::<i16>().read_unaligned() as f32 / 32_768.0,
                            (_, 3) => (i32::from_le_bytes([0, *sample, *sample.add(1), *sample.add(2)]) >> 8) as f32 / 8_388_608.0,
                            _ => sample.cast::<i32>().read_unaligned() as f32 / 2_147_483_648.0,
                        };
                    }
                    let value = mixed / used_channels as f32;
                    samples.pop_front();
                    samples.push_back(if value.is_finite() { value } else { 0.0 });
                }
                capture.ReleaseBuffer(frames)?;
                last_packet = Instant::now();
            }

            // Windows sends nothing while nothing plays, the picture must not freeze on the last sound
            if last_packet.elapsed() > FRAME_INTERVAL * 3 { samples.iter_mut().for_each(|s| *s = 0.0); }

            if Instant::now() >= next_frame {
                next_frame = (next_frame + FRAME_INTERVAL).max(Instant::now());
                let dt = last_frame.elapsed().as_secs_f32().min(0.2);
                last_frame = Instant::now();
                analyzer.update(samples.make_contiguous(), rate, &request, dt);
                let _ = state.send(analyzer.line());
            }
            if last_check.elapsed() >= DEVICE_CHECK_INTERVAL {
                last_check = Instant::now();
                if device_id(&default_output()?)? != opened { break; } // follow the new default output
            }
            sleep(POLL_INTERVAL);
        }
        client.Stop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    fn analyse(frequency: f32, volume: f32) -> Analyzer {
        let request = Request::parse("32:50:45:1").unwrap();
        let samples: Vec<f32> = (0..FFT_SIZE).map(|i| volume * (2.0 * std::f32::consts::PI * frequency * i as f32 / RATE).sin()).collect();
        let mut analyzer = Analyzer::default();
        for _ in 0..30 { analyzer.update(&samples, RATE, &request, 0.033); }
        analyzer
    }

    #[test]
    fn a_tone_lights_up_its_own_band() {
        for frequency in [60.0f32, 440.0, 5_000.0] {
            let analyzer = analyse(frequency, 0.4);
            let loudest = (0..32).max_by(|a, b| analyzer.bands[*a].total_cmp(&analyzer.bands[*b])).unwrap();
            let expected = (frequency / FREQ_LOW).ln() / (FREQ_HIGH / FREQ_LOW).ln() * 32.0;
            assert!((loudest as f32 + 0.5 - expected).abs() <= 1.5, "{frequency} Hz is in band {loudest}, expected {expected}");
            assert!(analyzer.bands[loudest] > 0.4, "{frequency} Hz only reaches {}", analyzer.bands[loudest]);
        }
    }

    #[test]
    fn automatic_gain_makes_quiet_waves_visible() {
        for volume in [0.01, 0.8] {
            let top = analyse(440.0, volume).wave.iter().copied().fold(0.0, f32::max);
            assert!((0.4..0.95).contains(&top), "volume {volume} reaches {top}");
        }
    }

    #[test]
    fn silence_falls_to_zero() {
        let mut analyzer = analyse(440.0, 0.4);
        let request = Request::parse("32:50:45:1").unwrap();
        for _ in 0..90 { analyzer.update(&vec![0.0; FFT_SIZE], RATE, &request, 0.033); }
        assert_eq!(analyzer.line(), format!("VIZ:32{}{}\n", "0".repeat(64), "P".repeat(WAVE_SAMPLES)));
    }

    #[test]
    fn lines_have_the_length_the_firmware_expects() {
        let line = analyse(440.0, 1.0).line();
        assert_eq!(line.len(), 6 + 2 * 32 + WAVE_SAMPLES + 1);
        assert!(line[6..line.len() - 1].bytes().all(|b| (b'0'..=b'o').contains(&b)));
    }

    #[test]
    fn bad_requests_are_rejected() {
        for text in ["", "0:50:45:1", "65:50:45:1", "32:50:45", "32:x:45:1"] { assert!(Request::parse(text).is_none(), "{text}"); }
    }
}
