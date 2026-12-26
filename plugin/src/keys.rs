use autosynth::Live;
use plugframe::Message;

// All channels share a keyboard. Remember the order for mono instruments.
pub struct Keys {
    down: Vec<(u8, f32, bool)>,
    pedal: bool,
}

impl Keys {
    pub fn new() -> Self {
        Self {
            down: Vec::with_capacity(128),
            pedal: false,
        }
    }

    pub fn clear(&mut self) {
        self.down.clear();
        self.pedal = false;
    }

    pub fn any(&self) -> bool {
        !self.down.is_empty()
    }

    pub fn replay(&self, live: &mut Live) {
        for &(key, velocity, _) in &self.down {
            live.note_on(key, velocity.into());
        }
    }

    pub fn event(&mut self, message: Message<'_>, live: &mut Live) {
        match message {
            Message::NoteOn(n)
                if (12..=119).contains(&n.key) && n.velocity > 0.0 && n.velocity <= 1.0 =>
            {
                self.down.retain(|(key, ..)| *key != n.key);
                self.down.push((n.key, n.velocity, true));
                live.note_on(n.key, n.velocity.into());
            }
            Message::NoteOn(n) | Message::NoteOff(n) => {
                if self.pedal {
                    if let Some(entry) = self.down.iter_mut().find(|e| e.0 == n.key) {
                        entry.2 = false;
                    }
                } else {
                    self.down.retain(|e| e.0 != n.key);
                    live.note_off(n.key);
                }
            }
            Message::ControlChange {
                controller: 64,
                value,
                ..
            } => {
                self.pedal = value >= 0.5;
                if !self.pedal {
                    self.down.retain(|&(key, _, pressed)| {
                        // Oldest first, so mono never returns to another
                        // pedal-only key on the way to a pressed one.
                        if !pressed {
                            live.note_off(key);
                        }
                        pressed
                    });
                }
            }
            Message::ControlChange {
                controller: 123, ..
            } => {
                self.clear();
                live.all_notes_off();
            }
            _ => {}
        }
    }
}
