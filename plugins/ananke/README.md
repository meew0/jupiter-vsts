# Ananke

A dispersion line filter. It simulates a medium through which different frequencies pass at different speeds. The resulting effect is a frequency-dependent delay, where lower or higher frequencies are delayed more or less.

It can simulate an open dispersion line, where frequencies are dispersed once, or a closed loop that simulates resonances like a string or bell. Independent of the path mode, it also allows adding additional feedback echoes to the sound.

![Path mode](docs/screenshot.png)

![Resonator mode](docs/resonator.png)

## Controls

At the top, you can select a preset and switch between **Path** and **Resonator** mode. In Path mode, the input sound will receive a frequency-dependent delay once, with echoes potentially added later on. In Resonator mode, the input sound will continuously resonate like a string, with the size (i.e. frequency) determined by MIDI notes.

Below that, you can select the dispersion curve/law (i.e. the “material” through which the dispersion occurs). You can also draw your own one using the **Drawn** option. On the right, you can change the field of view of the spectrogram, and **Reverse** the dispersion curve in time (earlier frequencies becoming later, and vice versa).

In the middle there is the spectrogram, which shows the output audio signal in the background, and the dispersion curve (with echoes, if present) shown in yellow in the foreground.

On the bottom there are five panels:

- **Distance** lets you change the distance the sound travels through the medium, i.e. the amount of dispersion, i.e. the delay time. **Anchor** changes the frequency to which the distance is anchored. **Tempo** allows the delay time to be synced to the DAW tempo.

  In Resonator mode, Distance is replaced by **Stiffness**, which changes the resonator stiffness from a string to a bell/bar. **Pitch** determines the resonator pitch if no MIDI note is pressed, and **Gate** gates the output on a MIDI note being pressed at all.
- **Curve** lets you change the shape of the dispersion curve. Some curves have a **Shape** knob that changes the shape directly. **Low** and **High** let you set the lower and upper cutoffs for the curve, beyond which no further dispersion occurs. **Repeat Every Octave** repeats the dispersion curve over every octave, such that higher notes in an octave are dispersed more/less, rather than higher notes overall. **Root** lets you set the root note for octave repeats and the scale on the Steps panel.
- **Steps** lets you change the stepping mode of the curve:
  - **Off** (default) is a continuous curve.
  - **Semi** is a curve that steps chromatically in semitones.
  - **Scale** is a curve that steps for every note in a scale (that can be changed below).
  - **Oct** is a curve that steps every octave.
  
  Changing **Arrival** to “In Turn” will make it so that the delay time is not directly determined by the curve, but rather will make every part of the curve step forward by a constant amount determined by the Distance value, with the curve only determining the shape of these steps. This creates an arpeggiating effect. The **Scale** can be freely configured by changing the preset or toggling individual notes below.
- In Path mode, the **Echo** panel lets you add additional delayed reflections/echoes by increasing the **Feedback** amount. The delay **Time** is configurable and can be tempo-synced using **Time by Tempo**. **Damping** will progressively low-pass filter the echoes. In Resonator mode, the **Ring** panel lets you configure the decay behavior of the resonator.
- The **Output** panel lets you change panning and volume, as well as toggle a **Limiter** in case of runaway feedbacks.  
