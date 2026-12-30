//! MIDI rendering for fun analysis outputs.

use anyhow::Result;
use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};

#[derive(Debug, Clone)]
pub struct MidiNote {
    pub key: u8,
    pub velocity: u8,
    pub start: u32,
    pub duration: u32,
    pub channel: u8,
}

pub fn render_midi(notes: &[MidiNote], tempo_bpm: u16) -> Result<Vec<u8>> {
    let ticks_per_quarter = 480u16;
    let mut events: Vec<(u32, TrackEventKind<'static>)> = Vec::new();

    let tempo = 60_000_000u32 / tempo_bpm.max(1) as u32;
    events.push((0, TrackEventKind::Meta(MetaMessage::Tempo(tempo.into()))));

    for note in notes {
        let ch = note.channel.min(15).into();
        events.push((
            note.start,
            TrackEventKind::Midi {
                channel: ch,
                message: MidiMessage::NoteOn {
                    key: note.key.into(),
                    vel: note.velocity.into(),
                },
            },
        ));
        events.push((
            note.start + note.duration,
            TrackEventKind::Midi {
                channel: ch,
                message: MidiMessage::NoteOff {
                    key: note.key.into(),
                    vel: 0.into(),
                },
            },
        ));
    }

    events.sort_by(|a, b| {
        a.0.cmp(&b.0).then_with(|| {
            let rank = |k: &TrackEventKind| -> (u8, u8, u8) {
                match k {
                    TrackEventKind::Meta(_) => (0, 0, 0),
                    TrackEventKind::Midi {
                        channel,
                        message: MidiMessage::NoteOff { key, .. },
                    } => (1, (*channel).into(), (*key).into()),
                    TrackEventKind::Midi {
                        channel,
                        message: MidiMessage::NoteOn { key, .. },
                    } => (2, (*channel).into(), (*key).into()),
                    _ => (3, 0, 0),
                }
            };
            rank(&a.1).cmp(&rank(&b.1))
        })
    });

    let mut track: Vec<TrackEvent> = Vec::new();
    let mut last_time = 0u32;
    for (time, kind) in events {
        let delta = time.saturating_sub(last_time);
        last_time = time;
        track.push(TrackEvent {
            delta: delta.into(),
            kind,
        });
    }

    track.push(TrackEvent {
        delta: 0.into(),
        kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
    });

    let smf = Smf {
        header: Header::new(
            Format::SingleTrack,
            Timing::Metrical(ticks_per_quarter.into()),
        ),
        tracks: vec![track],
    };

    let mut out = Vec::new();
    smf.write_std(&mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context as _;

    #[derive(Debug, PartialEq, Eq)]
    enum NoteEvent {
        On(u32, u8, u8, u8),
        Off(u32, u8, u8),
    }
    use NoteEvent::{Off, On};

    fn note_events(bytes: &[u8]) -> anyhow::Result<Vec<NoteEvent>> {
        let song = Smf::parse(bytes)?;
        assert_eq!(song.header.format, Format::SingleTrack);
        assert_eq!(song.header.timing, Timing::Metrical(480.into()));
        assert_eq!(song.tracks.len(), 1);
        let track = song.tracks.first().context("missing MIDI track")?;
        let [first, events @ .., last] = track.as_slice() else {
            anyhow::bail!("missing MIDI tempo or end event");
        };
        assert_eq!(first.delta.as_int(), 0);
        assert!(matches!(
            first.kind,
            TrackEventKind::Meta(MetaMessage::Tempo(_))
        ));
        assert_eq!(last.delta.as_int(), 0);
        assert!(matches!(
            last.kind,
            TrackEventKind::Meta(MetaMessage::EndOfTrack)
        ));
        let mut tick = 0u32;
        let mut result = Vec::new();
        for event in events {
            tick = tick
                .checked_add(event.delta.as_int())
                .context("tick overflow")?;
            let TrackEventKind::Midi { channel, message } = event.kind else {
                anyhow::bail!("unexpected event at tick {tick}");
            };
            result.push(match message {
                MidiMessage::NoteOn { key, vel } => {
                    On(tick, channel.as_int(), key.as_int(), vel.as_int())
                }
                MidiMessage::NoteOff { key, vel } if vel.as_int() == 0 => {
                    Off(tick, channel.as_int(), key.as_int())
                }
                other => anyhow::bail!("unexpected message at tick {tick}: {other:?}"),
            });
        }
        Ok(result)
    }

    #[test]
    fn render_midi_deterministic_overlap() -> anyhow::Result<()> {
        let notes1 = vec![
            MidiNote {
                key: 60,
                velocity: 100,
                start: 0,
                duration: 480,
                channel: 0,
            },
            MidiNote {
                key: 64,
                velocity: 100,
                start: 0,
                duration: 480,
                channel: 1,
            },
        ];
        let notes2 = vec![
            MidiNote {
                key: 64,
                velocity: 100,
                start: 0,
                duration: 480,
                channel: 1,
            },
            MidiNote {
                key: 60,
                velocity: 100,
                start: 0,
                duration: 480,
                channel: 0,
            },
        ];

        let result1 = render_midi(&notes1, 120)?;
        let result2 = render_midi(&notes2, 120)?;

        assert_eq!(
            result1, result2,
            "Output must be deterministic regardless of input note order"
        );
        assert_eq!(
            note_events(&result1)?,
            [
                On(0, 0, 60, 100),
                On(0, 1, 64, 100),
                Off(480, 0, 60),
                Off(480, 1, 64)
            ]
        );
        Ok(())
    }

    #[test]
    fn render_midi_empty_notes() -> anyhow::Result<()> {
        let result = render_midi(&[], 120)?;
        assert!(!result.is_empty());
        assert!(result.starts_with(b"MThd"));
        assert!(note_events(&result)?.is_empty());
        Ok(())
    }

    #[test]
    fn render_midi_single_note() -> anyhow::Result<()> {
        let notes = vec![MidiNote {
            key: 60,
            velocity: 100,
            start: 0,
            duration: 480,
            channel: 0,
        }];
        let result = render_midi(&notes, 120)?;
        assert!(result.starts_with(b"MThd"));
        assert!(result.len() > 14);
        assert_eq!(note_events(&result)?, [On(0, 0, 60, 100), Off(480, 0, 60)]);
        Ok(())
    }

    #[test]
    fn render_midi_multiple_notes() -> anyhow::Result<()> {
        let notes = vec![
            MidiNote {
                key: 60,
                velocity: 100,
                start: 0,
                duration: 480,
                channel: 0,
            },
            MidiNote {
                key: 64,
                velocity: 80,
                start: 480,
                duration: 480,
                channel: 0,
            },
            MidiNote {
                key: 67,
                velocity: 60,
                start: 960,
                duration: 480,
                channel: 1,
            },
        ];
        let result = render_midi(&notes, 120)?;
        assert!(result.starts_with(b"MThd"));
        assert_eq!(
            note_events(&result)?,
            [
                On(0, 0, 60, 100),
                Off(480, 0, 60),
                On(480, 0, 64, 80),
                Off(960, 0, 64),
                On(960, 1, 67, 60),
                Off(1440, 1, 67)
            ]
        );
        Ok(())
    }

    #[test]
    fn render_midi_channel_clamped_to_15() -> anyhow::Result<()> {
        let notes = vec![MidiNote {
            key: 60,
            velocity: 100,
            start: 0,
            duration: 480,
            channel: 255,
        }];
        let result = render_midi(&notes, 120)?;
        assert!(!result.is_empty());
        assert_eq!(
            note_events(&result)?,
            [On(0, 15, 60, 100), Off(480, 15, 60)]
        );
        Ok(())
    }

    #[test]
    fn render_midi_tempo_min_clamped() -> anyhow::Result<()> {
        let notes = vec![MidiNote {
            key: 60,
            velocity: 100,
            start: 0,
            duration: 480,
            channel: 0,
        }];
        let result = render_midi(&notes, 0)?;
        assert!(!result.is_empty());
        assert_eq!(result, render_midi(&notes, 1)?);
        assert_ne!(result, render_midi(&notes, 120)?);
        assert_eq!(note_events(&result)?, [On(0, 0, 60, 100), Off(480, 0, 60)]);
        Ok(())
    }
}
