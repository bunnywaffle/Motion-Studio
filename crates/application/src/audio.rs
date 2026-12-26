//! Audio footage probing and waveform decoding.
//!
//! Mirrors `video.rs`: decoding shells out to the machine-local ffmpeg /
//! ffprobe pair. Waveforms are peak-per-bucket envelopes for the timeline.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

/// Audio stream metadata (also used to detect a video's audio track).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioInfo {
    /// Duration in seconds (0 when unknown).
    pub duration: f64,
    pub channels: u32,
    pub sample_rate: u32,
    pub has_stream: bool,
}

fn probe_cache() -> &'static Mutex<HashMap<PathBuf, Option<AudioInfo>>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Option<AudioInfo>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Probe the first audio stream of a file. `None` when ffprobe is missing,
/// the file cannot be read, or it carries no audio stream.
pub fn probe_audio(path: &Path) -> Option<AudioInfo> {
    if let Some(hit) = probe_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(path)
    {
        return *hit;
    }
    let info = probe_audio_uncached(path);
    probe_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(path.to_path_buf(), info);
    info
}

fn probe_audio_uncached(path: &Path) -> Option<AudioInfo> {
    let ffprobe = crate::video::find_ffprobe()?;
    let out = Command::new(&ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=duration,channels,sample_rate:format=duration",
            "-of",
            "json",
            "-i",
        ])
        .arg(path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let stream = v.get("streams")?.get(0)?;
    let parse_dur = |val: Option<&serde_json::Value>| -> Option<f64> {
        val.and_then(|d| d.as_str())
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|d| d.is_finite() && *d >= 0.0)
    };
    let duration = parse_dur(stream.get("duration"))
        .or_else(|| parse_dur(v.get("format").and_then(|f| f.get("duration"))))
        .unwrap_or(0.0);
    let channels = stream.get("channels").and_then(|c| c.as_u64()).unwrap_or(2) as u32;
    let sample_rate = stream
        .get("sample_rate")
        .and_then(|s| s.as_str())
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(48_000);
    Some(AudioInfo {
        duration,
        channels,
        sample_rate,
        has_stream: true,
    })
}

type PeakCache = OnceLock<Mutex<HashMap<(PathBuf, usize), Vec<f32>>>>;

fn waveform_cache() -> &'static Mutex<HashMap<(PathBuf, usize), Vec<f32>>> {
    static CACHE: PeakCache = PeakCache::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Peak amplitude per bucket in `0.0..=1.0` (mono mix, 4 kHz envelope).
/// Returns `buckets` zeroes when ffmpeg is unavailable or decode fails.
pub fn waveform_peaks(path: &Path, buckets: usize) -> Vec<f32> {
    let buckets = buckets.max(1);
    let key = (path.to_path_buf(), buckets);
    if let Some(hit) = waveform_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
    {
        return hit.clone();
    }
    let peaks = decode_waveform(path, buckets);
    waveform_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, peaks.clone());
    peaks
}

fn decode_waveform(path: &Path, buckets: usize) -> Vec<f32> {
    let mut peaks = vec![0.0f32; buckets];
    let Some(ffmpeg) = export::find_ffmpeg() else {
        return peaks;
    };
    let out = Command::new(&ffmpeg)
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args(["-vn", "-ac", "1", "-ar", "4000", "-f", "s16le", "pipe:1"])
        .output();
    let Ok(out) = out else {
        return peaks;
    };
    if !out.status.success() || out.stdout.len() < 2 {
        return peaks;
    }
    let samples: Vec<i16> = out
        .stdout
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect();
    if samples.is_empty() {
        return peaks;
    }
    for (i, peak) in peaks.iter_mut().enumerate() {
        let start = i * samples.len() / buckets;
        let end = ((i + 1) * samples.len() / buckets)
            .max(start + 1)
            .min(samples.len());
        let mut max_abs = 0i32;
        for &s in &samples[start..end] {
            max_abs = max_abs.max((s as i32).abs());
        }
        *peak = (max_abs as f32 / 32768.0).clamp(0.0, 1.0).sqrt();
    }
    peaks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_has_no_audio_stream() {
        assert!(probe_audio(Path::new("Z:/definitely_missing_audio.wav")).is_none());
        assert_eq!(
            waveform_peaks(Path::new("Z:/definitely_missing_audio.wav"), 8).len(),
            8
        );
    }
}
