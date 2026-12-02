//! Audio file decoding through symphonia. Every file comes out as two channels of `f32`.

use std::fs::File;
use std::io::Cursor;
use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub const AUDIO_EXTENSIONS: [&str; 8] = ["wav", "wave", "aif", "aiff", "flac", "mp3", "ogg", "oga"];

/// Decoded audio, always stored as two channels.
#[derive(Debug, Default)]
pub struct SampleData {
    pub sample_rate: f32,
    /// Channel count of the file itself (the audio is always kept as two channels).
    pub channels: u8,
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

impl SampleData {
    pub fn frames(&self) -> usize {
        self.l.len()
    }
    pub fn seconds(&self) -> f32 {
        self.l.len() as f32 / self.sample_rate.max(1.0)
    }
    /// A downsampled peak overview for drawing waveforms.
    pub fn overview(&self, buckets: usize) -> Vec<f32> {
        let n = self.frames();
        if n == 0 || buckets == 0 {
            return vec![0.0; buckets];
        }
        (0..buckets)
            .map(|b| {
                let a = b * n / buckets;
                let e = (((b + 1) * n) / buckets).max(a + 1).min(n);
                let mut m = 0f32;
                for i in a..e {
                    m = m.max(self.l[i].abs()).max(self.r[i].abs());
                }
                m
            })
            .collect()
    }
}

pub fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            let e = e.to_ascii_lowercase();
            AUDIO_EXTENSIONS.contains(&e.as_str())
        })
        .unwrap_or(false)
}

/// What to do with a file longer than the limit given to [`decode_file`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlong {
    /// Keep the first `max_seconds` and drop the rest.
    Truncate,
    /// Fail with [`DecodeError::TooLong`], early if the header gives the length.
    Reject,
}

#[derive(Debug)]
pub enum DecodeError {
    Io(String),
    Unsupported(String),
    /// The file is longer than the requested limit (it is probably a loop or a song).
    TooLong(f32),
    Empty,
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::Io(e) => write!(f, "io error: {e}"),
            DecodeError::Unsupported(e) => write!(f, "unsupported: {e}"),
            DecodeError::TooLong(s) => write!(f, "too long ({s:.1} s)"),
            DecodeError::Empty => write!(f, "no audio"),
        }
    }
}

/// Decodes a file. What happens to audio beyond `max_seconds` is up to `overlong`: either it is cut
/// off, or the file is rejected (early, using the header, when possible).
pub fn decode_file(path: &Path, max_seconds: f32, overlong: Overlong) -> Result<SampleData, DecodeError> {
    let file = File::open(path).map_err(|e| DecodeError::Io(e.to_string()))?;
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    decode(Box::new(file), hint, max_seconds, overlong)
}

/// Decodes a file held in memory, such as one built into the plugin; `extension` says what kind
/// it is.
pub fn decode_bytes(bytes: &'static [u8], extension: &str, max_seconds: f32, overlong: Overlong) -> Result<SampleData, DecodeError> {
    let mut hint = Hint::new();
    hint.with_extension(extension);
    decode(Box::new(Cursor::new(bytes)), hint, max_seconds, overlong)
}

fn decode(source: Box<dyn MediaSource>, hint: Hint, max_seconds: f32, overlong: Overlong) -> Result<SampleData, DecodeError> {
    let mss = MediaSourceStream::new(source, Default::default());
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| DecodeError::Unsupported(e.to_string()))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| DecodeError::Unsupported("no audio track".into()))?;
    let track_id = track.id;
    let params = track.codec_params.clone();
    let sample_rate = params.sample_rate.unwrap_or(44100) as f32;
    if let (Overlong::Reject, Some(n)) = (overlong, params.n_frames) {
        let secs = n as f32 / sample_rate;
        if secs > max_seconds {
            return Err(DecodeError::TooLong(secs));
        }
    }
    let mut decoder = symphonia::default::get_codecs()
        .make(&params, &DecoderOptions::default())
        .map_err(|e| DecodeError::Unsupported(e.to_string()))?;

    let max_frames = (max_seconds * sample_rate) as usize;
    let mut l = Vec::new();
    let mut r = Vec::new();
    if let Some(n) = params.n_frames {
        // The header is not trusted beyond the length limit.
        let n = (n as usize).min(max_frames + 1);
        l.reserve(n);
        r.reserve(n);
    }
    let mut file_channels = 0u8;
    let mut buf: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(_)) | Err(SymError::ResetRequired) => break,
            Err(e) => {
                if l.is_empty() {
                    return Err(DecodeError::Unsupported(e.to_string()));
                }
                break;
            }
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymError::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        file_channels = channels.min(255) as u8;
        if buf.as_ref().map(|b| b.capacity() < decoded.capacity() * channels).unwrap_or(true) {
            buf = Some(SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
        }
        let sb = buf.as_mut().unwrap();
        sb.copy_interleaved_ref(decoded);
        let s = sb.samples();
        if channels == 1 {
            l.extend_from_slice(s);
            r.extend_from_slice(s);
        } else {
            for fr in s.chunks_exact(channels) {
                l.push(fr[0]);
                r.push(fr[1]);
            }
        }
        match overlong {
            Overlong::Truncate if l.len() >= max_frames => {
                l.truncate(max_frames);
                r.truncate(max_frames);
                break;
            }
            Overlong::Reject if l.len() > max_frames => {
                return Err(DecodeError::TooLong(l.len() as f32 / sample_rate));
            }
            _ => {}
        }
    }
    if l.is_empty() {
        return Err(DecodeError::Empty);
    }
    // Guard against NaNs / infinities from broken files.
    for v in l.iter_mut().chain(r.iter_mut()) {
        if !v.is_finite() {
            *v = 0.0;
        }
    }
    Ok(SampleData { sample_rate, channels: file_channels, l, r })
}
