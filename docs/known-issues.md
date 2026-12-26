# Known issues

What is wrong today, by module, and what to do about it. "Aliases" are false tones off the harmonics; high notes with much drive show them most.

## Everything

- With `oversample` 2 or 4, what lies just over the highest frequency of the file folds back just under it, into the top tenth of the range: above 19.8 kHz at 44.1 kHz, above 9.9 kHz at 22.05 kHz. Render at 44.1 kHz or more.

## Sources

- `osc`: phase modulation of a triangle, saw or pulse aliases. Set `clean`.
- `osc`: with `clean`, very deep `pm_depth` or a `sync_st` of 45 or more on high notes still aliases a little. Use less; `oversample` does not help.
- `osc`: a pulse with a `width` of 0.5 and a `pm_depth` of 1 from its own pitch aliases. Set `width` to 0.45 or `pm_depth` to 0.9.
- `osc`: a high `fm_depth` together with `sync_st` aliases, more at low sample rates. Lower `fm_depth`.
- `osc`: with `fm`, or with `clean` and a `pm` input, it comes out a few samples late, so it partly cancels a plain `osc` mixed with it. Set `clean` on both, and give the one without a modulator a `pm` input too, with a `pm_depth` near 0.
- `wavetable`: with `warp` `sync` high notes go quiet, then silent, as `warp_amount` nears 1. Keep it under about 0.75, on the highest octave of a piano under 0.5.
- `wavetable`: a bright wave in `pm` or `fm`, such as a saw, aliases on high notes, most with bright frames or `sync`. Use a `sine`, or less depth; `oversample` at 1 helps too.
- `wavetable`: with `pm` or `fm` it comes out late, at 48 kHz by 5.5 samples at `oversample` 1, 4 at 2 and 3.5 at 4, so it partly cancels a plain `wavetable` mixed with it. Give the plain one a `pm` input too, with a `pm_depth` near 0.
- `wavetable`: with `warp` `sync` a deep `pm` makes the highest notes much quieter, in the end silent (C7 at a `pm_depth` of 12, C8 at 4, from an `osc` with a `ratio` of 3). Let `pm_depth` fall with the key, or leave out the warp.
- `additive`: a partial that glides quickly up out of hearing leaves a faint false tone. Glide slower.
- `pluck` in `mono`: a tied note can click. Set `mute` to 0.01, or play it in `poly` with both notes on one `string`.
- `pluck`: at 22.05 kHz a bend on a high note changes its level. Keep `oversample` at 2, or render at 44.1 kHz.
- `sampler`: a recording whose first frame is already loud clicks at the start, and it stands out more when played below its `root`. Set `start_ms` to 0.1, and it fades in over 1 ms.

## Filters

- `ladder`, `svf`, `sallen_key`: a hard-driven high note under a high cutoff aliases. Lower `drive_db`; `oversample` does not help.
- `filter`, `ladder`, `svf`, `sallen_key`: a deep sweep of `cutoff_hz` by audio aliases on high notes. Set `oversample` to 4, or lower the route's `amount`.
- `ladder`, `svf`, `sallen_key` come out a few samples late, so a dry path beside one loses highs. Set `oversample` to 4, which makes it less, or leave out the dry path.
- `ladder`, `svf`, `sallen_key` with a `resonance` that sings: the voice ends without letting a filter after it ring out. Put the `amp` with the `adsr` last.
- `ladder` and `sallen_key`: a saw driven hard comes out off centre (DC). Put an `eq` with a `lowcut_hz` of 20 in `shared_nodes`.
- `sallen_key` as `highpass`: a driven note starts and ends with a thump. An `amp` with an `adsr` after it hides the end, not the start; a lower `drive_db` makes both smaller.
- `sallen_key` as `highpass`: much `drive_db` brings back lows under the corner. Lower it, or put a `filter` as `highpass` after it.
- `body`: at 22.05 kHz `guitar` is duller. Render at 44.1 kHz or more.

## Colour

- `drive`: much drive on high notes aliases, most with `fold`. Keep `drive_db` at 24 or less there; `oversample` does not help.
- `drive`: a sudden change of `bias` thumps. Move it over 0.2 s or longer.
- `drive`: with `tube`, or a `bias`, a note starts and ends with a thump. An `amp` with an `adsr` after it hides the end, not the start.
- `drive` comes out a few samples late, so a dry path beside it loses highs. Use its `mix`.

## Space

- `chorus`: in mono, a low note through an `ensemble` at full `mix` swells and fades. Set `mix` to 0.4, or `depth_ms` to 4 or less.
- `phaser`: with an automation `smooth_ms` of 0, a jump thumps on low notes, and at the default of 5 still a little. Set it to 50 or more.
- `reverb`: a band that should decay in well under 0.5 s can ring too long. For a very short space use a small `room` with a high `absorb`.
- `reverb`: a very low `treble` also shortens the middle of the sound. Keep it at 0.3 or more.
- `reverb`: at 22.05 kHz with `oversample` 1 the highs decay too fast. Keep `oversample` at 2.
- `room`: a long, narrow room with a high `absorb` rings longer than its formula says. Bring the sides closer to each other.
- `room`: a large one starts with single echoes. For a smooth start use `reverb` as `hall`.
- `room`: it adds left and right into one source, so opposite sides cancel. Use `reverb` for such a sound.
