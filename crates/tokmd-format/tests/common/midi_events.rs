//! Decode one renderer track in wire order. Each tuple contains the
//! absolute tick, channel and event. Keep equal-tick events in order.

use anyhow::{Context, Result, bail, ensure};
use midly::{MetaMessage, MidiMessage, Smf, TrackEventKind};

#[derive(Debug, Eq, PartialEq)]
pub enum Note {
    On(u8, u8),
    Off(u8),
}

pub fn note_events(smf: &Smf<'_>) -> Result<Vec<(u32, u8, Note)>> {
    let [track] = smf.tracks.as_slice() else {
        bail!("expected one MIDI track");
    };
    let [first, events @ .., last] = track.as_slice() else {
        bail!("missing tempo or end-of-track event");
    };
    ensure!(
        first.delta.as_int() == 0
            && matches!(first.kind, TrackEventKind::Meta(MetaMessage::Tempo(_))),
        "expected tempo at tick zero"
    );
    ensure!(
        last.delta.as_int() == 0
            && matches!(last.kind, TrackEventKind::Meta(MetaMessage::EndOfTrack)),
        "expected end of track at the last event"
    );

    let mut tick = 0u32;
    let mut notes = Vec::with_capacity(events.len());
    for event in events {
        tick = tick
            .checked_add(event.delta.as_int())
            .context("tick overflow")?;
        let TrackEventKind::Midi { channel, message } = event.kind else {
            bail!("unexpected event at tick {tick}");
        };
        let note = match message {
            MidiMessage::NoteOn { key, vel } => Note::On(key.as_int(), vel.as_int()),
            MidiMessage::NoteOff { key, vel } => {
                ensure!(
                    vel.as_int() == 0,
                    "nonzero note-off velocity at tick {tick}"
                );
                Note::Off(key.as_int())
            }
            _ => bail!("unexpected MIDI message at tick {tick}"),
        };
        notes.push((tick, channel.as_int(), note));
    }
    Ok(notes)
}
