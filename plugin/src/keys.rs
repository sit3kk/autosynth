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

    pub fn replay(&self, live: &mut Live) {
        for &(key, velocity, _) in &self.down {
            live.note_on(key, velocity.into());
        }
    }

    pub fn event(&mut self, message: Message<'_>, mut live: Option<&mut Live>) {
        match message {
            Message::NoteOn(n)
                if (12..=119).contains(&n.key) && n.velocity > 0.0 && n.velocity <= 1.0 =>
            {
                self.down.retain(|(key, ..)| *key != n.key);
                self.down.push((n.key, n.velocity, true));
                if let Some(s) = live {
                    s.note_on(n.key, n.velocity.into());
                }
            }
            Message::NoteOn(n) | Message::NoteOff(n) => {
                if self.pedal {
                    if let Some(entry) = self.down.iter_mut().find(|e| e.0 == n.key) {
                        entry.2 = false;
                    }
                } else {
                    self.down.retain(|e| e.0 != n.key);
                    if let Some(s) = live {
                        s.note_off(n.key);
                    }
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
                        if !pressed && let Some(s) = &mut live {
                            s.note_off(key);
                        }
                        pressed
                    });
                }
            }
            Message::ControlChange {
                controller: 120 | 123,
                ..
            } => {
                self.clear();
                if let Some(s) = live {
                    s.all_notes_off();
                }
            }
            _ => {}
        }
    }
}
