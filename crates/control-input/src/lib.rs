//! Transport-neutral MIDI input reserved for P1.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message {
    Note {
        channel: u8,
        number: u8,
        velocity: u8,
    },
    ControlChange {
        channel: u8,
        number: u8,
        value: u8,
    },
}

pub enum Event {
    Message(Message),
    Disconnected,
}

pub trait MidiInput {
    type Error;

    fn open(&mut self, device_id: &str) -> Result<(), Self::Error>;
    fn poll(&mut self) -> Result<Option<Event>, Self::Error>;
    fn close(&mut self);
}
