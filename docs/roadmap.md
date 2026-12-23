# Roadmap

## Known issues

- [ ] `reverb`: the tail is thin
- [ ] `drive`: over 24 dB on high notes it still aliases; at 48 dB on a 7 kHz note 62 dB under it, `fold` 24 dB
- [ ] `ladder`: bends only its input, and aliases when driven hard
- [ ] `osc`: phase modulation of a saw aliases

## Planned

| Stage | Done when |
| --- | --- |
| Audio test bench | Finds every issue in `tests/regressions.rs`, under 60 s |
| Nonlinear filters: a curve in every stage of the ladder, diode ladder, comb | Aliases under −80 dBc |
| Sync, through-zero FM, audio-rate modulation, better unison | Pitch within 0.1 cent, aliases under −70 dBc |
| Wavetable import, morphing and warps | 1 LU between frames |
| Modulated reverb, ensemble, phaser, multiband dynamics | Decay time within 5 % in three bands |
| 12 reference instruments | Blind listening test |
| Sampler, granular, additive and spectral sources | Pitch within 0.1 cent |
| Macro sensitivity and search towards a target | Half the distance in 64 previews |
