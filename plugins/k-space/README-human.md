# K-SPACE

K-SPACE is a virtual instrument plugin that emulates the sounds of an MRI scanner, for a hypnotizing, repetitive, buzzy electric sound. It is available as a free VST3 or CLAP plugin for Windows, macOS, and Linux.

![Screenshot](docs/gui.png)

## Overview

A magnetic resonance imaging (MRI) machine uses very strong magnets to magnetically align hydrogen atoms in living tissues. This alignment is then shifted out of balance by a magnetic pulse. Then, the atoms quickly become realigned again. This realignment can be measured as subtle fluctuations in the magnetic field, and because the exact realignment processes are different for various kinds of tissue, a cross-sectional image of the body can be produced using precise *sequences* of pulses.

The magnetic pulses are produced using a plethora of coils, which make up the bulk of what is inside the MRI scanner housing. Of these, the *gradient coils* are most important to determine the nature of the sequence, and to encode the positioning within the tissue. To produce the correct fields, these coils need to be switched on and off many hundreds of times per second, causing intense vibrations that are audible as loud noises.

Depending on the exact sequence used, the noises range from short clicks, to intermittent buzzing, to continuous buzzing, sometimes also including beep-like sounds. Some patients consider them unpleasant and anxiety-inducing, but others have reported a hypnotic, calming effect. MRI sounds have significant unexplored potential for use in electronic music production. K-SPACE aims to change this by providing a convenient method to synthesize MRI sounds for DAWs.

K-SPACE is not a sampler: it contains a real physical model of how an MRI scan controller would drive the gradient coils, followed by a sound model that synthesizes the coil noise from the simulated electric currents, based on the resonances of a particular scanner model and environment.

## Controls

You can double-click most controls to reset them to the default value; Shift-drag them to make small adjustments; and also use the mouse wheel to scroll the value.

### Sequence selector (middle column)

The most important control is the sequence selector, which determines the pulse sequence that the controller would send to the gradient coils. Different sequences create significantly different sounds. A schematic of the sound profile can be seen on each sequence button, but you should try them all out yourself and see what sounds you get.

See “List of sequences” below for a list of what each sequence does.

At the bottom, you can see a short description of the selected sequence, together with the information which physical parameter is driven by the note pitch.

### Sequence controls (right column)

The top half contains an oscilloscope showing the currents driving the X, Y, and Z gradient coils. The oscilloscope span size can be adjusted on the right.

At the bottom of the oscilloscope, the **scan position** can be changed, which subtly modulates the timing of the different pulses in one shot of the sequence. (The exact physical parameter that changes over time depends on the sequence and is shown below the “Scan Position” text.) While the scan position slider is dragged, the scan does not advance on its own (as set via the “Scan speed” dial below).

#### Protocol tab

The **pitch** of the pulses can be set either via the sequence protocol (“Protocol”) for a constant sound for each pulse train, or it can be set via the MIDI note input (“Keyboard”). **Tempo Sync** synchronizes the shot timing to the DAW host tempo. Enabling **One Shot** mode will cause a note hit to play only one shot of the sequence, rather than running the scan forward for as long as the note is held. **Resume** makes subsequent notes continue the scan rather than resetting the position to where it was before the start of the note. Clicking the Resume toggle again enables **Song Lock** mode, where the scan position directly follows the playback position in the song according to the DAW's transport.

The following dials are available in the top row:

- **Octave** and **tune** adjust the pitch in the expected way.
- **Shot**: the shot period, i.e. how frequently a pulse train is started, in effect determining the tempo of the sequence. If Tempo Sync is enabled, it can be adjusted as note lengths.
- **Train** determines how much of the sequence is filled by pulses and how much by gaps. The selected value scales a constant specific to the sequence. Higher values create longer sustains at the same tempo.
- **Scan speed** adjusts how fast a sustained note moves through the scan timing, speeding up how fast subtle modulation patterns occur. It can be set to 0 to freeze the scan position where it is currently set.
- **Bandwidth** changes the shape of readout lobes within the sequence to fit a particular receiver bandwidth. Higher values create shorter, higher lobes, subtly changing the character of the sound.

Preparation panel:

- The first dial has a different name for different sequences. It adjusts the size and/or timing of preparation pulses in sequences that have them: inversion spoiler pulses in IR sequences, diffusion lobes in DWI, etc. If a sequence does not have such a pulse, the dial is disabled.
- **IR Part**: if an IR sequence (MP-RAGE, STIR, or FLAIR) is selected, the inversion part or the readout part can be played on its own rather than playing one after the other.
- **IR Group**: for FLAIR, adjusts the number of inversion parts and readout trains per shot.

The options in the slice panel determine the assignment of different pulse types within the sequence to the X, Y, and Z gradient coils. In a real MRI scanner, this would determine the scan plane. At the bottom, you can select the axis-aligned scan plane (hover over the controls to see the exact assignment). The **Tilt** and **Rotate** dials let you make off-axis adjustments.

#### Layers & Coils tab

Here you can scale the amplitude of different pulse types (“layers”) within the sequence. The exact available layers depend on the selected sequence. You can also scale and toggle the X, Y, and Z coils one by one. If Tilt and Rotate are set to 0, there is a relatively straightforward mapping between layers and coils.

#### Room & Amp tab

- **Position**: determines the position of the listener within the MRI suite. The selected position is visualized on the left. Larger values create a more damped sound.
- **Room**: how much of the room's reverb is mixed in.
- **Width**: determines the stereo width of the resulting sound. With larger values, the two channels will contain more different resonances. At zero, the output signal will be nearly mono.
- **Attack**: Attack value of an AR envelope on the gradient currents. Higher values result in a fade-in on note hit.
- **Release**: Release value of an AR envelope on the gradient currents. Higher values result in a fade-out on note release.
- **Velocity**: Determines the velocity sensitivity. For higher values, larger changes in MIDI velocity will result in larger changes to output volume. Set to 0 to get the same volume regardless of velocity.

### Scanner controls (left column)

The top half of the left column lets you select a model of scanner. Different scanner models have slightly different sounds due to different resonances within their housings. Hover over the buttons to get explanations, or just try all the sounds out yourself.

The bottom half contains six dials to adjust specific parameters of the scanner:

- **Field B₀**: the field strength of the static magnetic field. This determines the “strength” and signal-to-noise ratio of the scanner. 1.5 T and 3 T MRI machines are most common in clinical use. 7 T scanners are used more rarely, in specialized applications. Higher field strengths create buzzier noises, with less ringing; lower field strengths make the noises quieter.
- **Gradient**: the amplitude to which the gradient coils are driven. (Controllable independently of the output volume.) Higher values create more saturated, deeper noises; lower values create hollower, simpler noises.
- **Slew Rate**: how fast the gradient coils are capable of changing their fields. Higher values excite resonant frequencies more, creating a brighter, buzzier sound, akin to a cleaner square wave. Lower values create a more subdued, darker noise.
- **Body Size**: with a larger scanner body size, resonance frequencies are scaled down, creating more low-end energy.
- **Damping**: by how much vibrations are damped within the machine. Higher values reduce lower-frequency energy.
- **Rattle**: adds a scalable panel rattle to the scanner, as if the scanner housing was mounted more loosely.

### Top row

In the Top row, you can select a preset (or create a new one), adjust the output gain, see the output volume, or toggle the Scan button to continuously run the scan regardless of note hits.

## List of sequences

For each sequence, the physical background, the resulting sound, and the clinical applications are listed.

### Prescan

Gain calibration signal: one excitation lobe per axis, then a single readout, emulating a single pulse of a real scanning sequence, for the purpose of calibrating transmitter/receiver gain (rather than producing an image). Creates short click/chirp sounds with long gaps in between. This is usually done at the very start of an MRI scan.

### Localizer

A fast gradient echo sequence run very quickly, to get low-resolution scout images of the scan volume, to help in selecting the exact slices to scan later on. Creates bursts of a relatively constant buzz sound, with fast but subtle modulation, that iterate through the three scan planes over and over.

### GRE

A simple spoiled gradient echo sequence with continuously repeating excitations and echoes, that takes 2D slices of the scan volume in one plane over the course of the scan. By default, it creates a sustained buzz sound that modulates very slowly. Reduce the Train control to create gaps in the sound.

Most commonly used to create simple T1 weighted images, that show the scanned anatomy without highlighting any particular tissue details.

### bSSFP

A balanced SSFP (steady-state free precession) gradient echo sequence, that retains magnetization from one pulse to the next. By default it creates a buzz sound with slow modulation, very similar to basic GRE, but at a higher pitch. Reducing the Train creates quickly-modulating bursts.

In practice, this sequence creates T2/T1-weighted images, useful for imaging fluid-filled structures: the heart, the bladder, the gallbladder, the cerebrospinal fluid, etc.

### MP-RAGE

“Magnetization Prepared Rapid Gradient Echo”: an inversion-prepared gradient echo sequence capable of imaging 3D volumes as a whole rather than only 2D slices. The basic sound is similar to the other gradient echo sequences, but MP-RAGE inserts an inversion pulse before the readout, resulting in a click followed by a buzz. Use the IR Part control to hear only the click or only the buzz.

Used to create similar T1 weighted images to GRE, but the 3D image acquisition makes it capable of imaging smaller structures that would get lost between 2D slices, at the cost of more motion artefacts.

### Dixon

Dual-echo gradient echo sequence, with an in-phase and opposite-phase echo that makes it possible to separate the image into fat and water components. Creates a gradient echo buzz sound without much modulation, but with the varying pulse amplitude timing creating a subtle polyrhythmic feel as the scan advances.

This sequence can be used anywhere it is useful to have a separate fat image and water image, for instance in MRI of abdominal organs.

### TSE

Simple fast/turbo spin echo sequence that creates 2D slices. Compared to the droning buzz of gradient echo sequences, spin echo sequences create more of a rhythmic, beating sound. There are still the usual subtle modulation and timing changes as the scan advances.

Used to create T2-weighted images that highlight inflammation or edema in tissues, or cerebrospinal fluid in brain scans. Can also be used to create more basic T1-weighted images in certain situations, like where metal artefacts are a concern (for instance in orthopedic imaging).

### STIR

Short TI inversion recovery fast spin echo: similar to TSE but with each burst preceded by an inversion pulse for fat suppression. Sound-wise, this is the spin echo equivalent of MP-RAGE, with spin-echo beats preceded by inversion clicks, creating a rhythmic sound. The IR Part control works like in MP-RAGE. There is also an “Inv Time” control that adjusts the timing between the parts.

In practice it is used mainly in orthopedic imaging, for T2-weighted images that need fat suppression, e.g. to visualize inflammation in bones or soft tissues. It can also be used for fat suppression in cases where other methods do not work due to metal artefacts.

### FLAIR

Fluid-attenuated inversion recovery: like STIR, but with a much longer inversion time, suppressing fluids instead of fat. To keep scan times down, multiple inversions and readouts are interleaved, resulting in a characteristic “ritual” sound: a run of inversion clicks, then a pause, then a run of readout buzzes/beats. Use the IR Part control like in STIR or MP-RAGE, and the IR Group control to adjust the number of bursts in a run.

FLAIR is very commonly used in brain imaging, when the signal from cerebrospinal fluid needs to be suppressed; it is *the* sequence for detecting inflammatory lesions in the brain, for instance in multiple sclerosis.

### HASTE

Half-Fourier Acquisition Single Shot TSE (Siemens term; called by different acronyms by other vendors). A very fast pulse train containing short echoes acquires a complete image in one burst with only one excitation, by sampling the minimum amount of information necessary to estimate the whole image. Creates buzzy burst sounds with fast modulation within a burst, lacking any changes over the course of the scan.

The fast scan times mean this sequence is very resistant to motion artefacts, making it useful to image anything that moves unpredictably: fetuses, children, the gut.

### 3D-TSE

3D turbo spin echo sequence with many echoes per excitation, similar to HASTE, but with the aim of acquiring as much information as possible from a 3D volume per burst, rather than a single 2D slice. Creates a similar buzzy burst sound as HASTE, but more high pitched and shorter by default, and with more energy in the lower frequencies at the same pitch.

This sequence is capable of imaging 3D volumes in equal-sized voxels, creating 3D images that can then be freely reconstructed in any of the 3 axis-aligned planes, for instance when imaging small joints. It can also produce very high-resolution contiguous images of complex anatomy (inner ear, cranial nerves).

### PROPELLER

TSE sequence that uses a special “rotating” sampling and reconstruction method that allows for correction of motion artefacts in post-processing. Creates a sound similar to basic TSE but with much faster modulation that repeats over and over as the scan proceeds.

This correction for motion artefacts gives it similar applications to HASTE, for instance when imaging uncooperative patients.

### EPI

Echo-planar imaging: a single excitation followed by rapidly switching gradients that are able to traverse an entire slice in a single shot extremely quickly (less than 100 ms) at low resolution. The switching gradients during the readout give this sequence a beeping sound, cleaner and more pitched than the buzzes of gradient echo.

The extremely fast image acquisition times make EPI useful to follow tissue properties over time rather than imaging at a single time point. Most importantly this is used to follow blood oxygen levels for the purposes of fMRI, but also e.g. to visualize tissue perfusion.

### DWI

Diffusion-weighted imaging: a modified EPI sequence with large *diffusion sensitization* gradients inserted before the readout, to allow tracking rapid motion of molecules over very short time spans, i.e. diffusion. At the start of the scan the sound is similar to basic EPI, but as the scan progresses, the diffusion gradients come into play and create low-frequency energy that abruptly changes every few bursts.

This sensitivity allows quantifying and visualizing diffusion, for the purpose of detecting certain disease processes that are known to feature reduced diffusion on MRI: strokes/infarctions, certain types of cancer, abscesses.

### Spiral

Variation of echo-planar imaging where the switching gradients form a spiral pattern starting from the center, rather than lines running back and forth. This makes it more robust to gross motion, similar to PROPELLER sequences, and ensures the most important parts of the images are sampled within milliseconds. The spiral structure of the gradient currents gives this sequence a harsh vibrating and pulsating sound nearly devoid of pitch.

Together with the fast image acquisition of EPI, spiral sampling methods are used for real-time imaging of flow processes, e.g. for real-time MRI of the heart, or for visualizing the coronary arteries; and in certain specialized applications where a passable image must be acquired extremely quickly (e.g. in hyperpolarized ¹²⁹Xe MRI where the magnetization is not renewable).

### Cold head

The primary magnet of the MRI scanner must be cooled to superconducting temperatures to produce the strong fields required for imaging. This cooling is achieved using liquid helium, which, after being warmed within the scanner, is recondensed and recycled using a system called the *cold head*. As the magnet stays on 24/7, the cold head must also stay on 24/7. It creates a characteristic two-phase hissing/chirping noise that is always audible in the background in an MRI suite, regardless of whether a scan is running or not.

K-SPACE simulates the cold head as a special “sequence” that generates noise bypassing the coil model. The timing parameters can be adjusted in the Protocol panel like with other sequences. The individual components of the cold head noise, including the compressor hum in the background, can be adjusted in the Layers & Coils tab.