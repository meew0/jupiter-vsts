//! The two ways of handling files longer than the limit (Chaldene cuts them, Taygete rejects
//! them), and the stereo conversion.
#![cfg(feature = "decode")]

use std::path::PathBuf;

use jupiter_common::decode::{decode_file, is_audio_file, DecodeError, Overlong};

const SR: u32 = 48000;

/// A WAV file of `secs` seconds in the target directory, mono or stereo.
fn wav(name: &str, secs: f32, channels: u16) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let spec = hound::WavSpec { channels, sample_rate: SR, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(&path, spec).unwrap();
    for i in 0..(secs * SR as f32) as usize {
        for c in 0..channels {
            w.write_sample(if c == 0 { 1000i16 } else { -1000 } * if i % 2 == 0 { 1 } else { 2 }).unwrap();
        }
    }
    w.finalize().unwrap();
    path
}

#[test]
fn truncate_keeps_the_first_seconds() {
    let path = wav("truncate.wav", 2.0, 1);
    let d = decode_file(&path, 0.5, Overlong::Truncate).unwrap();
    assert_eq!(d.frames(), SR as usize / 2);
    assert_eq!(d.channels, 1);
    assert_eq!(d.l, d.r, "mono is copied to both channels");
}

#[test]
fn reject_refuses_long_files() {
    let path = wav("reject.wav", 2.0, 2);
    match decode_file(&path, 0.5, Overlong::Reject) {
        Err(DecodeError::TooLong(s)) => assert!((s - 2.0).abs() < 0.01, "{s}"),
        other => panic!("expected TooLong, got {other:?}"),
    }
}

#[test]
fn short_files_decode_whole_either_way() {
    let path = wav("short.wav", 0.25, 2);
    for overlong in [Overlong::Truncate, Overlong::Reject] {
        let d = decode_file(&path, 1.0, overlong).unwrap();
        assert_eq!(d.frames(), SR as usize / 4);
        assert_eq!(d.sample_rate, SR as f32);
        assert_eq!(d.channels, 2);
        assert!(d.l[0] > 0.0 && d.r[0] < 0.0, "channels kept apart");
    }
}

#[test]
fn audio_extensions() {
    assert!(is_audio_file("a/b.WAV".as_ref()));
    assert!(is_audio_file("x.flac".as_ref()));
    assert!(!is_audio_file("x.txt".as_ref()));
}
