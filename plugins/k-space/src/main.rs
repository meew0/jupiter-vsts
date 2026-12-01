//! Standalone version, mostly for trying out the GUI without a host:
//!
//!     cargo run --release -- --backend jack     (or alsa, or dummy)

fn main() {
    #[cfg(feature = "plugin")]
    nih_plug::nih_export_standalone::<kspace::KSpace>();
}
