<!-- AGENTS/LLMS: see README-llm.md file -->

# Jupiter plugins

A small collection of DAW plugins, available for Linux, Windows, and macOS in VST3 and CLAP formats.

It contains some plugins inspired by existing commercial ones:

- [**Taygete**](plugins/taygete/): a drum sample browser and sequencer with a 2D selection map, inspired by XO
- [**Chaldene**](plugins/chaldene/): a sample-based spectral synthesis engine that lets you walk along paths in timbre similarity space, inspired by Solstice
- [**Isonoe**](plugins/isonoe/): a pitch remapper that draws unpitched audio material onto a configured scale or onto MIDI notes, inspired by PITCHMAP and Chroma

No reverse engineering was performed for any of these.

It also contains some entirely original plugins:

- [**K-SPACE**](plugins/k-space/): a virtual instrument that emulates an MRI scanner by physically simulating the gradient coils
- [**Ananke**](plugins/ananke/): a dispersion line effect, i.e. a frequency curve-based delay, that turns impulses into sweeps in a highly configurable way

Code written by Claude (Fable 5.2) with targeted modifications by meew0. All documentation (`README.md` files) is fully human-written.

You can download prebuilt binaries on [nightly.link](https://nightly.link/meew0/jupiter-vsts/workflows/ci/master). The Linux versions were extensively tested; the Windows versions received some basic testing but might still contain bugs. The macOS versions were not tested at all as I don't own an Apple device. You're on your own for that.

For instructions on building the plugins yourself, scroll down.

## Screenshots

![Taygete](plugins/taygete/docs/screenshot.png)

![Chaldene](plugins/chaldene/docs/screenshot.png)

![Isonoe](plugins/isonoe/docs/screenshot.png)

![K-SPACE](plugins/k-space/docs/gui.png)

![Ananke](plugins/ananke/docs/screenshot.png)

## Building

You need a [Rust toolchain](https://rustup.rs). On Linux, install the following dependencies:

```bash
sudo apt install libasound2-dev libgl-dev libjack-jackd2-dev libx11-dev libx11-xcb-dev libxcb1-dev libxcb-dri2-0-dev libxcb-icccm4-dev libxcursor-dev libxkbcommon-dev libxcb-shape0-dev libxcb-xfixes0-dev libwayland-dev
```

Then, use `cargo xtask` to build the plugins, either using e.g. `cargo xtask bundle isonoe --release` to build a specific one, or build all of them at once:

```bash
cargo xtask bundle -p ananke -p chaldene -p isonoe -p kspace -p taygete --release
```

The resulting `.clap`, `.vst3`, and standalone binaries will be placed in `target/bundled`. On
macOS, you can use `cargo xtask bundle-universal` to build for Intel and Apple Silicon at the same time (if the correct Rust toolchain is present:
`rustup target add x86_64-apple-darwin aarch64-apple-darwin`).

## Licensing

nih-plug's VST3 bindings are licensed under GPLv3, so all VST3 builds of the plugins are GPLv3 licensed as well. Unless noted otherwise, all plugin code is licensed under the ISC.
