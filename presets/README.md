# Presets

Find a preset here, then read only its file, or print its patch with `autosynth presets ID`. `autosynth presets KIND` lists one kind. A file holds `about`, the `instrument`, and an `example` phrase to try it on.

This index is written by `cargo test --test presets -- --ignored`; do not edit it.

## Bass

| Preset | About | Macros |
|---|---|---|
| [acid](bass/acid.json) | a squealing mono line: `slide` on a note glides into it, `accent` opens and pushes it | Brightness, Squeal, Decay, Grit |
| [filterless_acid](bass/filterless_acid.json) | an acid line without a swept filter: a sine started again on every cycle makes the squeal as its pitch falls; `slide` on a note glides into it, `accent` starts it higher and louder | Open, Decay, Bottom, Grit |
| [pulse_bass](bass/pulse_bass.json) | a rolling low sequence with a hollow, moving middle; ducks on the beat to leave the kick its room | Brightness, Length, Grit, Kick room |
| [singing_bass](bass/singing_bass.json) | a plucked mono bass whose held notes turn into a voice: a saw behind a mouth-like filter swells in under the string | Sing, Swell, Finger |
| [growling_bass](bass/growling_bass.json) | a mono bass with a jaw: a sine an octave under the note shakes the filter into a growl, and a mouth opens and shuts every three quarters of a beat, starting with each note; the low sine under it stays plain | Growl, Jaw, Press, Weight |
| [tearing_bass](bass/tearing_bass.json) | a mono bass on a plain sine: over it a second tone roughens from smooth to noisy and back every beat and a half, starting with each note; the sine stays in the middle and untouched | Tear, Edge, Dark |
| [churning_bass](bass/churning_bass.json) | a dark, held bass for fast drums: two saws a little apart beat against each other while notches roll through them; the lows are one plain sine that does not beat | Churn, Light, Roll, Weight |
| [fm_bass](bass/fm_bass.json) | a woody, percussive bass from a sine bent by a sine; harder notes are brighter | Brightness, Knock, Metal, Grit |
| [booming_bass](bass/booming_bass.json) | a long low drum that is the bass line: each note drops from a knock onto its pitch, starts rough and cools to a plain sine within a second; `slide` on a note glides up or down to it | Boom, Dirt, Knock, Click |
| [dry_sub](bass/dry_sub.json) | a clean, centred sine sub with a short knock; stays under everything, never widened | Warmth, Length, Attack |
| [rolling_bass](bass/rolling_bass.json) | short, dry sixteenths between the kicks with a knuckle in the middle: a plain sine carries the note, and its own harmonics up to 1 kHz snap shut on each one, so the line reads on small speakers; the first sixteenth of every beat is left to the kick | Brightness, Decay, Drive |
| [upright_bass](bass/upright_bass.json) | a double bass plucked with the side of a finger: a soft thud, then a dark string that sinks into the wood; an accent of 1 is a dead note under the left hand | Finger, Sustain, Wood, Room |
| [picked_bass](bass/picked_bass.json) | an electric bass with a pick: a click of the nail, a wiry string over a firm fundamental, a pushed amplifier; an accent of 1 is a palm on the bridge | Tone, Pick, Length, Amp |
| [grinding_bass](bass/grinding_bass.json) | a sine bent by a sine an octave under the note, then clipped: a thick, grinding bass that starts bright and settles in a second; harder notes snarl more | Growl, Push, Fall, Tone |
| [prowling_bass](bass/prowling_bass.json) | a heavy, held bass an octave under its key: a wide stack of slightly detuned tones over a deeper one, whose ringing peak climbs at the start of each note | Light, Grit, Climb, Width |
| [heaving_bass](bass/heaving_bass.json) | a deep mono bass that swells into every note instead of striking it, for the sixteenths between the kicks: a plain sine under a folded tone whose rough edge crawls up and down over three bars; it dips on each beat | Edge, Heave, Crawl, Weight, Dip |
| [smouldering_bass](bass/smouldering_bass.json) | a thick mono bass: two oscillators that never quite agree and a rough one an octave under them, pushed into a ladder filter over a plain low sine; a held note begins to growl after half a second, overlapping notes glide | Light, Growl, Push, Weight |
| [gnashing_bass](bass/gnashing_bass.json) | a mono bass that opens and shuts its jaw twice a beat, starting with each note: sines bend its wave, further the wider it is open, and a plain low sine lies under it; harder notes snarl more | FM, Jaw, Light, Weight |
| [babbling_bass](bass/babbling_bass.json) | a mono bass that says two syllables on each note: a wave bent by a sine goes through two resonances that open and close twice in about a beat, over a plain low sine; harder notes are brighter and much louder | FM, Mouth, Weight |

## Lead

| Preset | About | Macros |
|---|---|---|
| [lead](lead/lead.json) | a singing mono lead with a moving pulse; overlapping notes glide, vibrato comes in late | Brightness, Vibrato, Attack, Thick, Space |
| [peeling_lead](lead/peeling_lead.json) | a mono lead that tears open on every note and heals: over a plain tone, a square wave runs several times faster inside its own cycle and falls back; harder notes tear further, overlapping notes glide, vibrato comes in late | Peel, Heal, Light, Space |
| [vowel_lead](lead/vowel_lead.json) | a mono lead with a mouth: three resonances over a saw, which open at the start of each note and further on a held or a hard one; overlapping notes glide, vibrato comes in late | Vowel, Breadth, Hand, Space |
| [screech](lead/screech.json) | an aggressive mono lead: on every note a singing filter climbs from the note through its overtones and falls half way back, shaken by the octave below and torn after it; `accent` drives it higher, `slide` glides | Pitch of the cry, Squeal, Teeth, Space |
| [whistle_lead](lead/whistle_lead.json) | a whistled mono lead: almost one plain sine with a thread of air tuned to it; overlapping notes glide, vibrato comes in late, `accent` starts a note from below | Air, Vibrato, Onset, Space |
| [chip_lead](lead/chip_lead.json) | an 8-bit pulse lead whose volume, width and chords move in small steps, not smoothly; an `accent` of 0.5 breaks a note into a fast minor chord, 1 into a major one | Width, Length, Vibrato, Echo |
| [diving_saws](lead/diving_saws.json) | distorted saws on two octaves with a slow notch sweeping through: each note starts on its key, dives under it while it is held and falls further when it is let go | Dive, Light, Grit, Swirl |
| [slow_flute](lead/slow_flute.json) | a soft flute in a far hall that answers a moment late; a hard note speaks at once and brighter, a soft one takes its time | Breath, Light, Vibrato, Space |
| [yowling_lead](lead/yowling_lead.json) | a mono lead that howls: every note starts high and nasal and yowls down for a second to a hollow tone, then vibrato grows and echoes answer a beat later | Dive, Throat, Light, Echo |
| [bowed_cello](lead/bowed_cello.json) | a cello under a bow, close in a small room: notes swell in and lean on each other, brighter as they get louder, with a light vibrato that comes in late | Bow, Attack, Hair, Vibrato, Room |
| [gulping_lead](lead/gulping_lead.json) | a squelching mono line on a saw pair and the octave below, the filter gulping down on each new note under a slow hollow sweep; overlapped notes slide on without a new gulp | Open, Bite, Gulp, Grit |
| [faded_lead](lead/faded_lead.json) | a lonely mono lead from a worn tape: a hollow tone over its own octave below, never quite steady in pitch; overlapping notes glide, vibrato comes in late and a dark echo answers | Light, Wear, Vibrato, Echo |
| [hollow_lead](lead/hollow_lead.json) | a mono lead on odd partials only: a round tone opens within a quarter of a second to a reedier one and closes half way while the note is held; vibrato comes in late, an echo and a room lie round it | Open, Light, Vibrato, Space |

## Keys

| Preset | About | Macros |
|---|---|---|
| [electric_piano](keys/electric_piano.json) | a soft tine piano; hard notes bark, soft ones are nearly a sine | Bark, Tine, Sway, Space |
| [waking_keys](keys/waking_keys.json) | a soft tine piano; a held note wakes slowly and starts to pulse in level and colour | Wake, Bark, Tine, Room |
| [hollow_keys](keys/hollow_keys.json) | keys that are full when struck and hollow when held: the even partials fall away and leave a reed; a slow phaser and a small room round it | Hollow, Light, Knock, Turn |
| [rotor_organ](keys/rotor_organ.json) | an organ of three stops through a turning speaker: the bright ones and the low one turn apart, and Rotor runs both from slow to fast | Rotor, Horn, Knock, Tube |
| [melting_bell](keys/melting_bell.json) | bell keys: the octave of the strike melts away while a warm tone at the note's own pitch rises | Melt, Bell, Under, Room |
| [glass](keys/glass.json) | struck glass: a clear, wide, slowly dying ring for sparse high notes | Brightness, Ring, Strange, Space |
| [harpsichord](keys/harpsichord.json) | a quill close to the end of thin wire: bright at every touch, a second set of strings an octave up, and the knock of the jack falling back when the key is let go | Quill, Octave, Ring, Space |
| [vibraphone](keys/vibraphone.json) | tuned aluminium bars under yarn mallets: a motor opens and shuts the tubes below them, so the note itself swells and sinks while its overtones die at once | Motor, Tremolo, Mallet, Ring |
| [tubular_bell](keys/tubular_bell.json) | a long steel tube struck at its top: no partial of it is the note, which the ear makes from three of them; each is a pair that beats slowly, and the low ones outlast the rest | Hammer, Hum, Ring, Space |
| [knocking_organ](keys/knocking_organ.json) | a short organ whose top stop is four slightly parted copies that start as one, so each note opens with a knock; a stop two octaves down carries the bass, and quick echoes cross from side to side | Light, Drift, Depth, Echo |
| [pulse_horns](keys/pulse_horns.json) | bright horns from one pulse wave: a note starts pinched and fills out within a second, and a vibrato comes in late; harder notes are sharper as well as louder | Bright, Body, Swell, Space |
| [silver_pins](keys/silver_pins.json) | a small struck metal comb with a glassy edge: a waver that comes in slowly as each note rings, and faint echoes | Sparkle, Waver, Ring, Space |
| [swaying_keys](keys/swaying_keys.json) | short nasal keys through two resonances that travel from side to side and keep travelling across the notes, for riffs of single notes | Bite, Mouth, Sway, Pace |
| [grand_piano](keys/grand_piano.json) | a concert grand, dark and deep: the overtones change with key and touch, fall fast and then ring on; Weight takes it from clear to crushing | Weight, Light, Hammer, Hold, Space |
| [accordion](keys/accordion.json) | a button accordion with two reeds slightly apart, one beating against the other. The bellows press and relax across the whole chord, and a firmer touch brings the reeds in sooner | Musette, Bellows, Grille, Room |

## Plucked

| Preset | About | Macros |
|---|---|---|
| [kalimba](plucked/kalimba.json) | a small wooden box with metal tongues; warm, short, for motifs | Brightness, Ring, Buzz, Box, Space |
| [string_pluck](plucked/string_pluck.json) | a plucked string, from nylon to steel; it dies by itself | Brightness, Ring, Pick, Space |
| [heavy_pluck](plucked/heavy_pluck.json) | a round plucked string; the harder it is played, the more of the octave below comes with it | Weight, Wire, Length, Space |
| [reopening_pluck](plucked/reopening_pluck.json) | a warm pluck whose filter opens again on a held note, about three quarters of a beat after the strike | Breath, Wire, Length, Space |
| [sequence](plucked/sequence.json) | a short bright note for arpeggios and sequences; every note is a little different by the seed | Brightness, Wave, Decay, Space |
| [steel_guitar](plucked/steel_guitar.json) | a strummed steel-string guitar: two plucks a note, pick and thump, through a wooden body | Brightness, Ring, Pick, Body, Sympathy, Space |
| [muted_riff](plucked/muted_riff.json) | a riff on a string under the palm: plain notes are damped, an accent lifts the hand and lets the note ring and waver; `string`, `slide` and `bend` play it like a hand would | Palm, Tone, Amp, Echo |
| [harp](plucked/harp.json) | a concert harp: the flesh of a finger on long strings that no damper stops, slow to die in the bass and quick at the top; for rolled chords and glissandi | Nail, Ring, Table, Space |
| [bleep](plucked/bleep.json) | a small round tone for a sequence that repeats: a ring in the filter sits on an overtone of each note, and `Overtone` climbs through them, over a plain sine that keeps the pitch | Overtone, Ring, Decay, Space |
| [amber_bar](plucked/amber_bar.json) | a struck bar: a short hit over two panned tones that ring on, for quick patterns and slow melodies | Mallet, Ring, Length, Shimmer |
| [nylon_guitar](plucked/nylon_guitar.json) | a nylon-string guitar picked with the fingers: every note falls fast and then rings on, and no two have quite the same overtones | Touch, Ring, Body, Space |
| [sunny_bowls](plucked/sunny_bowls.json) | a struck tuned pan of metal; round, wavering, with a short clang | Mallet, Shine, Ring, Shimmer |
| [swarming_pluck](plucked/swarming_pluck.json) | a pluck of five saws that rub against each other as they close over a second, softer and duller under a light touch; it comes back faintly on the next beat | Open, Linger, Swarm, Answer |
| [tossed_pluck](plucked/tossed_pluck.json) | a wide, bright pluck that snaps shut to a soft hum; each note lands at another place between the sides, with echoes on the half beats | Light, Shut, Toss, Bounce |
| [clean_guitar](plucked/clean_guitar.json) | a deep, clean electric guitar through a small amplifier: soft pick, ringing strings and a slow chorus | Pick, Tone, Ring, Shimmer |
| [bouzouki](plucked/bouzouki.json) | a bouzouki: pairs of steel strings under a hard plectrum, the low ones in octaves, on a small wooden bowl; short strokes on one string make its tremolo | Plectrum, Pick, Steel, Ring, Room |
| [winding_blip](plucked/winding_blip.json) | a short knock for a pattern that repeats for minutes: a sine bent by a sine whose tuning winds from wood to metal and back over eight bars, while a filter turns over five, so the two only meet again after forty | Metal, Wind, Length, Dark |
| [tunnel_pulse](plucked/tunnel_pulse.json) | a short, dark pulse for running eighths and sixteenths: a hard snap, a filter that shuts at once, and echoes that cross from side to side and lose their light as they go | Light, Snap, Length, Echo |
| [jaw_harp](plucked/jaw_harp.json) | a jaw harp played on one low key. A steel tongue buzzes at a steady pitch while the mouth picks out its overtones. An `accent` opens the mouth further | Mouth, Tongue, Ring, Room |

## Chords

| Preset | About | Macros |
|---|---|---|
| [blooming_saws](chords/blooming_saws.json) | big chords that widen while they are held: one saw in the middle at the strike, six more coming in at its sides over the first second | Bloom, Light, Press, Space |
| [dub_stab](chords/dub_stab.json) | a short minor chord with a band-passed bite; the echoes are its Space macro, at 0 it is dry | Brightness, Decay, Space, Width |
| [sinking_chord](chords/sinking_chord.json) | a chord stab that sinks: the light of the strike closes while a dark layer swells behind it | Sink, Deep, Light, Echo |
| [unfolding_chord](chords/unfolding_chord.json) | a struck chord on one key, for single notes: root, fifth and double octave at once, the third swelling in just after; minor, and major where a note has an accent of 1 | Tones, Unfold, Strike, Room |
| [settling_metal](chords/settling_metal.json) | struck metal for chords: each note clangs in whole harmonics, clears to a plain tone, and its octave comes up after | Settle, Sheen, Strike, Room |
| [dusk_chords](chords/dusk_chords.json) | wide chords of six saws, each at a pitch and a place of its own: bright at the strike, closed to a dark hum after a second, sooner on high notes | Light, Dusk, Swarm, Space |
| [rave_stab](chords/rave_stab.json) | one key plays a whole minor chord, short and bright, for lines of single notes; the top tone of the chord sheds its overtones one after another in the first half second | Light, Peel, Tail, Space |
| [grainy_chord](chords/grainy_chord.json) | one key plays a whole minor chord that snaps shut at once, with a grainy top and uneven echoes; for short syncopated lines | Bite, Length, Grit, Space |
| [flint_stab](chords/flint_stab.json) | a short, rough saw chord an octave under its key, with a dark tail and a fixed stereo hollow, for stabs and lines | Open, Length, Grit, Swarm |
| [clashing_stab](chords/clashing_stab.json) | one key plays a root and the flat ninth over it, both torn by hard sync and folded together: a hard front, a snarl that falls shut, and a short black room behind it | Clash, Tear, Length, Hole |

## Pads

| Preset | About | Macros |
|---|---|---|
| [breathing_pad](pads/breathing_pad.json) | a warm, wide pad with air blown through tuned pipes; the breath and the light rise and fall every bar | Breath, Light, Width |
| [evolving_pad](pads/evolving_pad.json) | a wide soft layer whose colour moves over eight bars; slow in, slow out | Brightness, Movement, Attack, Width, Space |
| [tidal_pad](pads/tidal_pad.json) | a dark pad with the octave below in it; its brightness, distance and width drift slowly, each at its own pace | Tide, Light, Far |
| [string_machine](pads/string_machine.json) | the strings of an electric keyboard: a crowd of wavering copies with one slow turn of a phaser through all of them; the octave above comes in after the note | Octave, Turn, Bow, Light |
| [opening_choir](pads/opening_choir.json) | a small choir in a stone room: each note starts on a closed u and opens towards an a over two beats, and no two singers have a head of the same size | Open, Head, Breath, Far |
| [rubbed_glass](pads/rubbed_glass.json) | a plucked string that loses its upper harmonics while three pure ones swell in its place and waver | Sing, Swell, Pluck, Room |
| [warm_brass_pad](pads/warm_brass_pad.json) | soft synthetic brass for slow chords: two saws whose light opens after the note and settles, a harder touch opens it further; each voice leans into its pitch and wavers late | Bell, Breath, Section, Room |
| [frozen_pad](pads/frozen_pad.json) | a cold pad of glassy waves over a plain sine: each note comes in shivering, its copies apart and its colour moving, and freezes to one still tone while it is held | Frost, Freeze, Attack, Space |
| [warehouse](pads/warehouse.json) | a dark held note for the back of a room: machine hum behind a slow filter that opens and shuts once in four bars, air in a duct over it and a plain low sine under it; it breathes on the beat | Light, Hum, Distance, Pump |
| [trembling_voices](pads/trembling_voices.json) | a machine that sings: banks of sines stand in for vowels that change along the keys, with a quick vibrato from the first moment and a drifting double on each side | Vowel, Tremble, Crowd, Swell |
| [rising_skyline](pads/rising_skyline.json) | a large poly synth for slow chords: every voice sits a little off the pitch in its own way, speaks dark like low brass and keeps opening for about a second | Light, Rise, Unease, Far |
| [aurora](pads/aurora.json) | a wide pad that sways slowly through five waves and back every four bars, brightest near the fourth and dark at both ends | Drift, Light, Swell, Space |

## Drums

| Preset | About | Macros |
|---|---|---|
| [deep_kick](drums/deep_kick.json) | a kick for four to the floor, tuned by its note: a fast drop with a short bend at the end of it, a dry low end, and a small room round the click alone | Punch, Length, Click, Drive |
| [handclap_snare](drums/handclap_snare.json) | a snare with hands in it: soft hits are skin and wires, and the harder it is hit the more a clap of three hands covers them; one tiled room holds both | Skin, Hands, Length, Room |
| [noise_snare](drums/noise_snare.json) | an electronic snare that is one block of noise: it bursts open bright, darkens at once and stops short instead of fading away; a short falling tone gives it a floor | Body, Gate, Colour, Thin |
| [hand_claps](drums/hand_claps.json) | four people clap and none of them quite together: three quick hands, then the one that rings, never twice the same; no drum under it | Crowd, Palm, Air, Room |
| [side_stick](drums/side_stick.json) | a stick laid across a drum and knocked on its rim: a dry, hollow note with a hard edge and a small room behind it | Rim, Snap, Length, Room |
| [closed_hat](drums/closed_hat.json) | a tight hat: six pulse waves that share no pitch, cut down to their top and shut within a blink; a harder hit brings out the tip of the stick | Metal, Length, Light, Tip |
| [open_hat](drums/open_hat.json) | two loose cymbals: the note is how long the foot is up, and when it ends they shut; while they are apart they chatter against each other | Sizzle, Length, Foot, Light |
| [ride_cymbal](drums/ride_cymbal.json) | a large thin cymbal: the stick speaks first, then fifty partials of a round plate that share no pitch ring on, each with a length of its own, under a wash that swells after the stroke | Bell, Stick, Wash, Length |
| [round_tom](drums/round_tom.json) | a tom for the whole kit: every stroke starts above its note and rolls down onto it, and the head dies long before the shell; tuned, from C2 to C3 and beyond | Drop, Head, Stick, Length |
| [shaker](drums/shaker.json) | a handful of beads in a shell: every stroke is a push that swells and falls, and a hard one also lands; the beads fall as they like, so no two strokes are the same | Beads, Stroke, Shell, Land |
| [cowbell](drums/cowbell.json) | a folded sheet of metal under a stick: two hollow tones that do not agree, a hard knock and a tail the hand can stop | Clash, Hand, Edge, Knock |
| [skin_percussion](drums/skin_percussion.json) | hand drums: a tuned skin with a slap; pitch is the drum's size, velocity its force | Slap, Ring, Space |
| [talking_drum](drums/talking_drum.json) | a drum held under the arm: a curved stick taps it and the arm squeezes its cords, so every stroke bends up and sinks back towards its note, a hard one furthest | Bend, Head, Tap, Length |
| [metal_percussion](drums/metal_percussion.json) | ringing metal hits from two bent sines and a ring modulator: from a tick to a clang | Metal, Clash, Decay, Body, Space |
| [hard_kick](drums/hard_kick.json) | a driven kick for fast, hard floors: a falling sine pushed into saturation, so its body keeps its pitch and growls, with an edge that closes as it falls | Distortion, Bite, Punch, Length |
| [rumble_kick](drums/rumble_kick.json) | a four to the floor kick with its own rolling low tail: its echoes a sixteenth apart melt into a small dark room under it, and each kick pushes the tail out of the way | Rumble, Depth, Length, Click |
| [finger_snap](drums/finger_snap.json) | a finger snapped into the palm: a faint rub of skin, then one short pop that takes its pitch from the hollow of the hand; a small room answers | Hollow, Pop, Skin, Room |
| [crash_cymbal](drums/crash_cymbal.json) | a thin crash struck on its edge: a crowd of plate tones up to where they blur, and over it a hiss that takes a moment to burst open and dies first; the end of a note is a hand that grabs the metal | Metal, Burst, Length, Size |
| [tambourine](drums/tambourine.json) | a ring of small brass jingles: each stroke throws them, they strike one another at random and ring on for a moment; an accent lands the frame on the palm | Jingles, Ring, Stroke, Palm |
| [clang](drums/clang.json) | a beam struck in an empty shed: twelve partials that nearly agree on one note are crushed together, so the hit is metal and the ring keeps a pitch; each strike dents down onto its note | Metal, Force, Decay, Shed |

## Textures

| Preset | About | Macros |
|---|---|---|
| [drifting_tones](textures/drifting_tones.json) | a held chord that comes apart: each overtone rises and sinks by itself, so single tones step out of the sound and go back; a large room round it | Drift, Apart, Far |
| [fold_drone](textures/fold_drone.json) | one dark held note whose overtones fold in and out over the bars | Folds, Brightness, Movement, Space |
| [grain_texture](textures/grain_texture.json) | dust and small glassy grains with no beat: a bed behind sparse music | Density, Grain, Strange, Dust, Space |
| [riser](textures/riser.json) | a transition: noise and a gliding tone that open and climb to the end; one long note, its length is the rise | Rise, Chop, Space |
| [downlifter](textures/downlifter.json) | the fall after a drop: noise blown through a tube and a tone at the tube's own pitch sink together from high air to the floor, and their flutter slows down like a wheel left to stop; hold one note for the whole fall | Length, Tone, Spin, Space |
| [reverse_swell](textures/reverse_swell.json) | a chord played backwards: it grows out of nothing, its high partials arriving last, and stops dead at its loudest; it cuts itself off at the end of the swell, or when the note ends | Length, Light, Tail |
| [siren](textures/siren.json) | a slow alarm: one held note that slides between two pitches every two beats, and opens as it goes up; hold a note for as long as the alarm should last | Interval, Horn, Alarm, Space |
| [night_wind](textures/night_wind.json) | wind at night, tuned: air that whistles at the notes, swells in gusts and rises a little in pitch with each one, as wind does round a wire; no oscillator in it | Whistle, Gusts, Dark, Space |
| [looming_drone](textures/looming_drone.json) | one held note that turns into an alarm: a heavy, beating low tone stays where it is while a howl climbs about an octave out of it over eight bars, its breath quickening as it goes | Climb, Breath, Grit, Far |
| [rainstick](textures/rainstick.json) | a rainstick tipped on its side. A rush of fine grain carries larger seeds down a hollow tube and thins to separate drops. An `accent` of 1 reverses the fall across the stereo field | Grain, Fall, Shell, Space |
