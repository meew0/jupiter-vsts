//! Audio file decoding, shared with the other plugins (`jupiter_common::decode`).

use std::path::Path;

pub use jupiter_common::decode::{is_audio_file, DecodeError, SampleData, AUDIO_EXTENSIONS};
use jupiter_common::decode::Overlong;

/// Decodes a whole file. `max_seconds` rejects long files early (using the header when possible)
/// and stops decoding once the limit is exceeded.
pub fn decode_file(path: &Path, max_seconds: f32) -> Result<SampleData, DecodeError> {
    jupiter_common::decode::decode_file(path, max_seconds, Overlong::Reject)
}
