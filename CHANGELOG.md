# Changelog

## Unreleased

- First version: 22 modules, 17 presets, variants, measures and a command line.
- Fixed unison balance, filter resonance above 0.89, early releases, reverb predelay in stereo, chorus and wavetable levels, DC from `drive.bias`, and filters cut off while they ring. Patches that use them sound different.
- `drive` no longer aliases: over 80 dB under a 7 kHz note at 24 dB, whatever `oversample` is. It costs more.
