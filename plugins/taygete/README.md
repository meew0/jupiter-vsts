# Taygete

Taygete is a drum sample browser and sequencer that takes in your drum samples, analyzes them, clusters them by similarity (or other configurable parameters) and then lets you explore them and build patterns with them. It is inspired by XLN Audio's XO, but does not take any code from it.

![Taygete](docs/screenshot.png)

## Controls

By default, the pattern from the built-in sequencer is played. Select **MIDI In** in the top row to switch to MIDI input.

### Browse

First, add some folders containing drum samples using the **Folders...** button on the left.

On the first page, **Browse**, you are shown the 2D grid of samples. Click any point to play the sample located there.

Below the grid, you can explore **Similar** samples to the one you selected.

On the bottom, you see the currently selected **Kit** of 8 samples. On startup, this is randomized. Click the **Load** button below a pad to load the selected sample into it; enable **Hot Swap** to instantly load a sample into this pad on selection. On the right side, you can use the arrows to walk left or right towards similar overall kits, or press **Random Kit** to randomize the pads entirely.

On the right side of the screen, you can select the parameters by which the samples are arranged on the grid. Below that, you can set filters to only show a part of the available samples.

### Sound

![The Sound page](docs/sound.png)

The **Sound** page, selectable above the grid, lets you configure post-processing for each pad, and for the kit as a whole. Hover over a control to see what it does. You can click on the sample waveform to modify it in certain ways.

### Beat

![The Beat page](docs/beat.png)

The **Beat** page lets you define a drum pattern. Press the Play button (in the top row, to the right of the page selector) to hear the pattern. To the right of that, you can explore various preset patterns.

Click a grid square to set a note there. Drag up/down to adjust the velocity. Click one of the **Draw** buttons below to switch note modes. In the **Pattern** panel you can define alternating patterns, and change the time signature. Use **Tools** to change the pattern as a whole. The **Accentuator** lets you accentuate parts of the pattern.

### Combine

The **Combine** page serves as a resettable playground for experimenting with the sound. On the left side, you are shown random candidates for new rhythms for each pad. On the right side, you can explore similar samples for each pad's sample. Use the **Random** buttons to randomize things. Press **Keep** to save the exploration, or **Cancel** to reset everything to how it was before you entered the Combine tab.

### More controls

On the top row, you can also drag out a **Kit** (only for Bitwig Studio: creates a Drum Machine with the selected samples and the MIDI pattern), a **Beat** (the MIDI pattern), and the **Audio** (rendered audio of the pattern) into your DAW. 

Press the Undo/Redo arrows to undo/redo your changes.