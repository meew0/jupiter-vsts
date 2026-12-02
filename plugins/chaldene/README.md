# Chaldene

A sample-based spectral synthesis engine. Allows loading up to four samples, which are divided into short frames. The frames are clustered by timbral similarity and placed onto a 2D map. Then, frames from the map can be played back using spectral synthesis, by following various types of paths along the map.

Inspired by Minuit's Solstice, but no reverse engineering was performed. In particular, it supports some features Solstice doesn't (like loading multiple samples at once, and Orbit mode).

![Chaldene](docs/screenshot.png)

## Controls

Chaldene includes a “first light” example sample that is loaded automatically at startup.

In the middle you can see the 2D map. Click anywhere on the map to play the timbres located at that point, and to set the cursor there. Playing a MIDI note will play the selected timbres at the MIDI pitch.

At the bottom you can load up to four samples, by clicking on the pad, or by dragging a file onto it. Up to 2 minutes of each sample will be used. You can play the raw sample with the play button, and adjust the left/right boundaries. The overall root key of the sample will be calculated and shown on the right; it can be adjusted by dragging up/down on the values.

Near the top you can adjust some parameters of the map: **Scatter** will distribute the frames over the map more, such that there is more variation in space, and **Mingle** will blend together frames of different samples.

On the top bar you can select the motion mode:

- In **Static** mode, the playback cursor will stay in one place, with only slight local variability as determined by the Wander control. The X and Y coordinates can be automated/modulated from the DAW for precise control.
- In **Orbit** mode, the playback cursor will rotate around the selection cursor at a constant frequency.
- In **Path** mode, you can draw a path of four points, which the playback cursor will follow.
- In **Drift** mode, the playback cursor will make random movements across the map.

On the right side you can change various playback parameters:

- The **Motion** panel controls details of the playback cursor's motion across the map. In particular, the **Fuse** dial will merge together frames of different samples. Enable **Hold** to preserve parameter values for a note over the time it is played back; if Hold is off, changing parameters will change the sound of live notes, not just those that are played in the future. 
- The **Tune** panel allows fine tuning of pitches.
- The **Envelope** panel lets you control an ADSR envelope over the spectral synthesis.
- The **Spectrum** panel lets you change various details of the spectral synthesis itself. Hover over each dial to show a tooltip at the bottom.
- The **Saturate** and **Filter** panels control a saturation waveshaper and an EQ filter over the output.
- The **Reverb** panel controls a reverb filter.
- The **Output** panel lets you control and compress the output gain/volume.