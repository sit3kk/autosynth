# Roadmap

## Known issues

- [ ] `reverb`: the tail is thin
- [ ] `drive`: aliases at −35 dBc at 4x (tanh, 7 kHz, 24 dB)
- [ ] `osc`: phase modulation of a saw aliases

## Planned

| Stage | Done when |
| --- | --- |
| Audio test bench | Finds every issue in `tests/regressions.rs`, under 60 s |
| Nonlinear filters and distortion with antiderivative anti-aliasing and local oversampling | Aliases under −80 dBc in high quality |
| Sync, through-zero FM, audio-rate modulation, better unison | Pitch within 0.1 cent, aliases under −70 dBc |
| Wavetable import, morphing and warps | 1 LU between frames |
| Modulated reverb, ensemble, phaser, multiband dynamics | Decay time within 5 % in three bands |
| 12 reference instruments | Blind listening test |
| Sampler, granular, additive and spectral sources | Pitch within 0.1 cent |
| Macro sensitivity and search towards a target | Half the distance in 64 previews |
