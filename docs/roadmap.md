# Roadmap

## Known issues

- [ ] `reverb`: the tail is thin
- [ ] `drive`: over 24 dB on high notes it still aliases; at 48 dB on a 7 kHz note 62 dB under it, `fold` 24 dB
- [ ] `drive`: a jump of `bias` from -1 to 1 without smoothing thumps, worst at a `drive_db` of 0: a peak up to 2.3 times the steady one on `diode`, 1.5 on `tube` and 3.7 on `fold`
- [ ] `drive`: `tube`, and every shape with a `bias`, moves its rest with the level, so a note starts and ends with a thump. On `tube` at 24 dB it is 0.2 of the peak at the start, 0.14 after a release of 30 ms, 0.03 after 400 ms and up to 0.48 after a dead stop. An `amp` after the drive hides the one at the end
- [ ] `ladder`: aliases at −70 dBc with resonance 0.8, `bass_keep` and 24 dB of drive on a 7 kHz note
- [ ] `ladder`: a filter after one that sings is cut without ringing out
- [ ] `svf`: with 24 dB of drive on a 7 kHz note, aliases at −41 dBc with `highpass`, slope 24, resonance 0.8 and the cutoff at 20 kHz; at −60 dBc with `notch`, slope 24 and the cutoff at 7 kHz
- [ ] `osc`: phase modulation of a triangle, saw or pulse aliases unless `clean` is on
- [ ] `osc`: a 1760 Hz triangle modulated at 5280 Hz aliases at −60 dBc with `clean` and a `pm_depth` of 24, and at −54 dBc with an `fm_depth` of 16, sync and `oversample` 1
- [ ] `osc`: at `oversample` 1 a 1760 Hz saw, sine or pulse with `clean`, sync and an `fm_depth` of 16 from 5280 Hz aliases at −62 to −67 dBc

## Planned

| Stage | Done when |
| --- | --- |
| Audio test bench | Finds every issue in `tests/regressions.rs`, under 60 s |
| Better unison | Level steady over voices and detune |
| Audio-rate modulation of any parameter | Aliases under −70 dBc |
| Wavetable import, morphing and warps | 1 LU between frames |
| Modulated reverb, ensemble, phaser, multiband dynamics | Decay time within 5 % in three bands |
| 12 reference instruments | Blind listening test |
| Sampler, granular, additive and spectral sources | Pitch within 0.1 cent |
| Macro sensitivity and search towards a target | Half the distance in 64 previews |
