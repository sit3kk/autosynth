# Roadmap

## Known issues

- [ ] `reverb`: the tail is thin
- [ ] `drive`: over 24 dB on high notes it still aliases; at 48 dB on a 7 kHz note 62 dB under it, `fold` 24 dB
- [ ] `drive`: a jump of `bias` from -1 to 1 thumps: a peak up to 1.4 times the steady one on `tube`, `diode` and `tape`, up to 2.8 times on the other shapes
- [ ] `drive`: a sound that stops dead leaves a thump: on `tube` 0.11 to 0.31 of its peak at 12 to 48 dB; with `bias` at 1 on every shape, up to 0.8 on `fold`
- [ ] `ladder`: aliases at −70 dBc with resonance 0.8, `bass_keep` and 24 dB of drive on a 7 kHz note
- [ ] `ladder`: a filter after one that sings is cut without ringing out
- [ ] `svf`: with 24 dB of drive on a 7 kHz note, aliases at −41 dBc with `highpass`, slope 24, resonance 0.8 and the cutoff at 20 kHz; at −60 dBc with `notch`, slope 24 and the cutoff at 7 kHz
- [ ] `osc`: phase modulation of a saw aliases

## Planned

| Stage | Done when |
| --- | --- |
| Audio test bench | Finds every issue in `tests/regressions.rs`, under 60 s |
| Sync, through-zero FM, audio-rate modulation, better unison | Pitch within 0.1 cent, aliases under −70 dBc |
| Wavetable import, morphing and warps | 1 LU between frames |
| Modulated reverb, ensemble, phaser, multiband dynamics | Decay time within 5 % in three bands |
| 12 reference instruments | Blind listening test |
| Sampler, granular, additive and spectral sources | Pitch within 0.1 cent |
| Macro sensitivity and search towards a target | Half the distance in 64 previews |
