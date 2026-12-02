# Isonoe

Isonoe is a pitch remapping plugin that takes in arbitrary sounds and draws the frequencies onto defined pitches. The input can be anything: noise, drums, metal samples, an out-of-tune instrument, or anything else. The output pitches can be defined as a scale or by MIDI note input.

It is inspired by Zynaptiq's PITCHMAP and Xynth Audio's Chroma, but does not take any code from them. No reverse engineering was performed.

![Screenshot](docs/screenshot.png)

## Controls

At the very top you can cycle between different presets, and toggle the plugin on and off. Depending on the exact selected settings it adds around 100 ms of latency; the toggle button keeps the sample delay while toggling processing on and off.

In the middle you can see a visualization of the pitch remapping. The piano shows the pitches that serve as remapping targets. You can also change the mapping here. Above the piano is a vertical spectrogram of the input signal; below you can see the remapped output with remapped frequencies highlighted in red.

The **Key** panel lets you configure the scale, and the way MIDI notes are handled. By default, MIDI notes are ignored (**Off** mode). Alternatively, you can use the input notes repeated every octave (**Scale** mode) or the raw notes with configurable harmonic timbre (**Notes** mode) as the pitch targets.

The **Shift** panel lets you configure the sources for remapped pitches, and the frame size, which primarily determines the processing latency.

**Resonate** adds a resonator bank effect at the defined pitches that highlights them in the output beyond just remapping input frequencies. **String** mode adds additional harmonics to the resonance frequencies.

**Output** lets you configure the processing amount (dry/wet mix), the output level, and toggle a limiter on the output (useful for experimenting with resonances).

### Sound tab

In the Sound tab's **Shift** panel, you can configure various details of how exactly frequencies are shifted, to retain more or less unpitched material. **Resonate** in the Sound tab configures the resonator in more detail. **Shape** determines how much the output loudness depends on the shape of the input signal. **Tuning** lets you configure the base tuning, and also change what happens to frequencies that are not remapped from the input. **Range** configures the frequency range between which remapping occurs (this can also be changed on the spectrogram itself).

### Map tab

Here you can configure the pitch remapping in even more detail than in the **Key** panel. You can also change some additional **Rules** of how frequencies in between notes are dealt with, and what happens in MIDI mode if no key is pressed.

### Timbre tab

This is only enabled if MIDI mode is set to Notes above. Here you can add harmonics to the input notes, to give them a more complex sound rather than just a sine wave.