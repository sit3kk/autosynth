# Roadmap

## Known issues

- [ ] `reverb`: a band that is to decay in under 0.5 s can ring too long: by up to 14 % from 0.25 s, 20 % at 0.2 s, half and more at 0.1 s, and to 3.5 times its length at 0.03 s. A `treble` of 0.1 also shortens the band two octaves below `damping_hz`, by up to 41 % with a `decay_s` of 0.3
- [ ] `reverb`: at 22.05 kHz with `oversample` 1, a decay from 7 to 8.5 kHz is up to 27 % short at 2 s and 69 % at 12 s with a `size` of 0.2; from 8.5 to 10 kHz 56 % and 88 %. With `oversample` 2 it is within 4 %
- [ ] `body`: at 22.05 kHz `guitar` is 2.7 dB lower at 6 kHz and 3.6 dB at 8 kHz than at 96 kHz; at 44.1 kHz 0.5 dB
- [ ] `room`: the tail falls within 10 % of the formula, but the first reflections fade as the shape makes them. With walls alike, an `absorb` up to 0.2 and the longest side up to 5 times the shortest the whole decay, measured from 5 to 35 dB down, is within 10 % too; with sides up to 10 to 1 it was up to 14 % longer. Over that it is longer still: by 14 % at 0.4 in a room 3 to 5 times as long as high, and up to 11 times in a long, narrow one with an `absorb` over 0.5
- [ ] `room`: the walls are smooth mirrors, so a large one starts with single echoes: 25 by 45 by 15 m is as dense as noise only after 200 to 300 ms, where `reverb` as `hall` is after about 20
- [ ] `room`: a stereo input is added up to one source, so sides that are opposite cancel in it
- [ ] `drive`: over 24 dB on high notes it still aliases; at 48 dB on a 7 kHz note 62 dB under it, `fold` 24 dB
- [ ] `drive`: a jump of `bias` from -1 to 1 without smoothing thumps, worst at a `drive_db` of 0: a peak up to 2.3 times the steady one on `diode`, 1.5 on `tube` and 3.7 on `fold`
- [ ] `drive`: `tube`, and every shape with a `bias`, moves its rest with the level, so a note starts and ends with a thump. On `tube` at 24 dB it is 0.2 of the peak at the start, 0.14 after a release of 30 ms, 0.03 after 400 ms and up to 0.48 after a dead stop. An `amp` after the drive hides the one at the end
- [ ] `drive`, `ladder`, `svf` and `sallen_key` come out late against a path or a bus beside them without one: at 110 Hz and 48 kHz 1.6, 3.0, 2.2 and 2.5 samples, 5.2, 6.6, 5.7 and 6.1 with `oversample` 1. The filters are measured at −40 dB in, with the cutoff at 20 kHz, a `resonance` of 0, `svf` at slope 12 and `ladder` as `transistor`; a lower cutoff, a louder input or `diode` makes `ladder` later, a lower cutoff `svf`
- [ ] `ladder`: aliases at −70 dBc with resonance 0.8, `bass_keep` and 24 dB of drive on a 7 kHz note
- [ ] `ladder` as an OTA cascade, four stages that a loud sound slows down, was tried and left out. To solve first: a saw driven hard shifts its rest, so a note at C4 with 24 dB of drive starts with a thump of 0.71 of the peak; aliases at −25 dBc on a 9973 Hz note with 36 dB; 20 dB of level lost under a low corner with 36 dB; 2.5 times the cost of `transistor`
- [ ] `ladder`: a filter after one that sings is cut without ringing out
- [ ] `svf`: with 24 dB of drive on a 7 kHz note, aliases at −41 dBc with `highpass`, slope 24, resonance 0.8 and the cutoff at 20 kHz; at −60 dBc with `notch`, slope 24 and the cutoff at 7 kHz
- [ ] `sallen_key`: with a `resonance` of 0.8 and the cutoff at 20 kHz, aliases on a 7 kHz note at −68 dBc with 24 dB of drive and −63 with 36, as `highpass` at −81 and −64; on a 9973 Hz note at −63 and −60, as `highpass` at −67 and −60
- [ ] `sallen_key` as `highpass`: a saw driven hard shifts its rest. A high-pass at 8 Hz on the output takes the shift off, but its start and end are left as a thump: at C4 with 24 dB of drive and the cutoff at 1 kHz, under 25 Hz, 0.17 of the peak at the start, 0.17 after a release of 5 ms and 0.03 after 400 ms; an `amp` after the filter hides the end. `lowpass` keeps the shift, up to 0.09 of the peak: an A3 saw with 36 dB of drive and the cutoff at 100 Hz
- [ ] `sallen_key` as `highpass`: `drive_db` makes what the corner holds back louder: a saw at 110 Hz by 5 dB with 36 dB of drive, the default `resonance` and the cutoff at 2 kHz
- [ ] `chorus`: in mono an `ensemble` at a `mix` of 1 lets a low note come and go: a saw at 110 Hz by up to 1.9 dB from its mean level at a `depth_ms` of 4, 3.2 at 7 and 5.8 at 12
- [ ] `filter`, `ladder` and `svf` with audio on `cutoff_hz`, at the default `oversample` of 2: at 48 kHz, a 1760 Hz sine with the cutoff moved ±5 octaves round 1 kHz at 5280 Hz aliases at −57, −48 and −60 dBc, `ladder` as `diode` at −40; with a `resonance` of 0.8 and 24 dB of drive, `ladder` at −39 and `svf` at −41. At 22.05 kHz, ±2 octaves at 3080 Hz under 440 Hz give −78 dBc on `svf` as `highpass`, and −75 on `ladder` with a `resonance` of 0.8 and 12 dB of drive. With `oversample` 1, `filter` is at −30 instead of −57. The same sweep gives −58 on `sallen_key` and −55 as `highpass`
- [ ] `phaser`: with a `smooth_ms` of 0 a jump thumps on low notes. A square at 110 Hz with every parameter jumping between its ends comes out at up to 12.3 times its peak with 12 stages at 96 kHz, 9.6 at 48 kHz; with 5 ms, 4.5
- [ ] `osc`: phase modulation of a triangle, saw or pulse aliases unless `clean` is on
- [ ] `osc`: with `clean`, a 1760 Hz note with a `pm_depth` of 24 from 5280 Hz aliases at up to −62 dBc, and a sine with a `sync_st` of 45 or more at up to −54 dBc; a sine with a `sync_st` of 60 already does at −65 dBc with a `pm_depth` of 4. `oversample` does not help
- [ ] `osc`: a `pm_depth` of 1 from its own pitch halts the phase on the edge of a pulse with a `width` of 0.5: aliases at −70 dBc at 110 Hz
- [ ] `osc`: `fm` and `clean` come out about 5 samples late at 48 kHz, 4 at 96 kHz, against a plain `osc` beside them, and as the modulator of another: a stack of three sines with `clean` differs from a plain one by 2 dB at 440 Hz and 10 dB at 1760 Hz
- [ ] `osc`: an `fm_depth` of 16 over `sync_st` aliases at up to −64 dBc at 44.1 kHz and −56 dBc at 22.05 kHz
- [ ] `wavetable`: with `sync`, the fast wave of a high note has nothing left under 20 kHz: a saw at C7 is 17 dB quieter with a `warp_amount` of 0.9 and silent at 1. At F6 it is within 1 dB
- [ ] `additive`: a partial at full level that glides up out of the band folds back as it fades: the peak of all that folds is −90 dBFS with 2 octaves a second and −62 with 10 at 48 kHz, −76 and −52 at 22.05 kHz
- [ ] `pluck` in `mono`, with no `bend` and with `mute`, `bend_st` and `hammer` at 0: a tied note reads the ringing string at another place, which can click. From A3 to E3 the largest step is 93 times that of the ringing string at 48 kHz, 63 with a `glide_ms` of 100. On a `string` in `poly` it is 0.5 and 0.6. Kept, as old patches would sound different
- [ ] `pluck`: at 22.05 kHz with `oversample` 1, a bend of a semitone in 100 ms moves the level of an E6 by 1.5 dB

## Planned

| Stage | Done when |
| --- | --- |
| Audio test bench | Finds every issue in `tests/regressions.rs`, under 60 s |
| Better unison | Level steady over voices and detune |
| Audio-rate modulation of more than `cutoff_hz` | Aliases under −70 dBc |
| Wavetable import | 1 LU between frames |
| 12 reference instruments | Blind listening test |
| Sampler, granular and spectral sources | Pitch within 0.1 cent |
| Macro sensitivity and search towards a target | Half the distance in 64 previews |
