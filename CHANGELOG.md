# Changelog

## Unreleased

- First version: 22 modules, 17 presets, variants, measures and a command line.
- Fixed unison balance, filter resonance above 0.89, early releases, reverb predelay in stereo, chorus and wavetable levels, DC from `drive.bias`, and filters cut off while they ring. Patches that use them sound different.
- `drive` aliases far less: over 80 dB under a 7 kHz note at 24 dB, at a sample rate of 44.1 kHz or more. Hard folds of high notes get quieter, as the partials that came back as aliases are gone. It costs more.
