# Roadmap

## Known issues

- [ ] `osc`, `wavetable`: odd unison counts lean to one side (3 voices: +4.8 dB)
- [ ] `filter`: `resonance` does nothing above 0.89
- [ ] `adsr`: with `sustain` 0, an early release is cut short
- [ ] `reverb`: `predelay_ms` moves only the mid signal; the tail is thin
- [ ] `chorus`: +2.9 dB at depth 0
- [ ] `drive`: `bias` puts out DC in silence
- [ ] `drive`: aliases at −35 dBc at 4x (tanh, 7 kHz, 24 dB)
- [ ] `osc`: phase modulation of a saw aliases
- [ ] `wavetable`: level jumps by up to 9 LU across `position`
- [ ] A self-oscillating filter stops with its exciter
- [ ] `evolving_pad`: half of the position modulation is clamped

## Planned

| Stage | Done when |
| --- | --- |
| Fix the known issues | A regression test for each |
| Audio test bench | Finds every issue above, under 60 s |
| Nonlinear filters and distortion with antiderivative anti-aliasing and local oversampling | Aliases under −80 dBc in high quality |
| Sync, through-zero FM, audio-rate modulation, better unison | Pitch within 0.1 cent, aliases under −70 dBc |
| Wavetable import, morphing and warps | 1 LU between frames |
| Modulated reverb, ensemble, phaser, multiband dynamics | Decay time within 5 % in three bands |
| 12 reference instruments | Blind listening test |
| Sampler, granular, additive and spectral sources | Pitch within 0.1 cent |
| Macro sensitivity and search towards a target | Half the distance in 64 previews |
