//! Audio file decoding, shared with the other plugins (`jupiter_common::decode`).

use std::path::Path;

pub use jupiter_common::decode::{is_audio_file, DecodeError, SampleData, AUDIO_EXTENSIONS};
use jupiter_common::decode::Overlong;

/// Decodes a file; anything beyond `max_seconds` is cut off.
pub fn decode_file(path: &Path, max_seconds: f32) -> Result<SampleData, DecodeError> {
    jupiter_common::decode::decode_file(path, max_seconds, Overlong::Truncate)
}

/// Decodes a file held in memory.
pub fn decode_bytes(bytes: &'static [u8], extension: &str, max_seconds: f32) -> Result<SampleData, DecodeError> {
    jupiter_common::decode::decode_bytes(bytes, extension, max_seconds, Overlong::Truncate)
}
