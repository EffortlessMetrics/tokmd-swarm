#![cfg(feature = "fun")]
//! MIDI rendering edge cases and structural invariants – wave 59.
//!
//! Covers: zero notes, max key/velocity, channel boundary, overlapping notes,
//! very long sequences, backwards time, MIDI header structure, EndOfTrack
//! placement, delta timing correctness, and parseback validation.

#[path = "common/midi_events.rs"]
mod midi_events;

use anyhow::Context as _;
use midi_events::{
    Note::{Off, On},
    note_events,
};
use tokmd_format::fun::{MidiNote, render_midi};

// ── helpers ─────────────────────────────────────────────────────────────

fn mk_note(key: u8, vel: u8, start: u32, dur: u32, ch: u8) -> MidiNote {
    MidiNote {
        key,
        velocity: vel,
        start,
        duration: dur,
        channel: ch,
    }
}

fn parse_midi(data: &[u8]) -> anyhow::Result<midly::Smf<'_>> {
    midly::Smf::parse(data).context("MIDI output must be parseable")
}

// =========================================================================
// Header invariants
// =========================================================================

#[test]
fn midi_header_magic_bytes() -> anyhow::Result<()> {
    let data = render_midi(&[], 120)?;
    assert_eq!(&data[..4], b"MThd");
    Ok(())
}

#[test]
fn midi_always_single_track_format() -> anyhow::Result<()> {
    let data = render_midi(&[mk_note(60, 100, 0, 480, 0)], 120)?;
    let smf = parse_midi(&data)?;
    assert_eq!(smf.tracks.len(), 1);
    assert!(matches!(smf.header.format, midly::Format::SingleTrack));
    Ok(())
}

#[test]
fn midi_timing_is_480_ticks_per_quarter() -> anyhow::Result<()> {
    let data = render_midi(&[], 120)?;
    let smf = parse_midi(&data)?;
    if let midly::Timing::Metrical(tpq) = smf.header.timing {
        assert_eq!(tpq.as_int(), 480);
    } else {
        anyhow::bail!("expected metrical timing");
    }
    Ok(())
}

// =========================================================================
// EndOfTrack invariant
// =========================================================================

#[test]
fn midi_end_of_track_present_with_notes() -> anyhow::Result<()> {
    let data = render_midi(&[mk_note(60, 100, 0, 480, 0)], 120)?;
    let smf = parse_midi(&data)?;
    let last = smf
        .tracks
        .first()
        .context("missing MIDI track")?
        .last()
        .context("missing final event")?;
    assert!(matches!(
        last.kind,
        midly::TrackEventKind::Meta(midly::MetaMessage::EndOfTrack)
    ));
    Ok(())
}

#[test]
fn midi_end_of_track_present_empty() -> anyhow::Result<()> {
    let data = render_midi(&[], 120)?;
    let smf = parse_midi(&data)?;
    let last = smf
        .tracks
        .first()
        .context("missing MIDI track")?
        .last()
        .context("missing final event")?;
    assert!(matches!(
        last.kind,
        midly::TrackEventKind::Meta(midly::MetaMessage::EndOfTrack)
    ));
    Ok(())
}

// =========================================================================
// Tempo computation
// =========================================================================

#[test]
fn midi_tempo_at_60bpm() -> anyhow::Result<()> {
    let data = render_midi(&[mk_note(60, 100, 0, 480, 0)], 60)?;
    let smf = parse_midi(&data)?;
    for ev in smf.tracks.first().context("missing MIDI track")? {
        if let midly::TrackEventKind::Meta(midly::MetaMessage::Tempo(t)) = ev.kind {
            // 60_000_000 / 60 = 1_000_000
            assert_eq!(t.as_int(), 1_000_000);
            return Ok(());
        }
    }
    anyhow::bail!("no tempo event found")
}

#[test]
fn midi_tempo_at_1bpm() -> anyhow::Result<()> {
    let data = render_midi(&[mk_note(60, 100, 0, 480, 0)], 1)?;
    let smf = parse_midi(&data)?;
    for ev in smf.tracks.first().context("missing MIDI track")? {
        if let midly::TrackEventKind::Meta(midly::MetaMessage::Tempo(t)) = ev.kind {
            // 60_000_000 / 1 = 60_000_000, but Tempo is 24-bit (max 16_777_215),
            // so it wraps: 60_000_000 & 0xFF_FFFF = 9_668_352
            assert_eq!(t.as_int(), 60_000_000u32 & 0xFF_FFFF);
            return Ok(());
        }
    }
    anyhow::bail!("no tempo event found")
}

#[test]
fn midi_tempo_zero_clamped_to_1() -> anyhow::Result<()> {
    // tempo_bpm=0 → max(1) → 60_000_000 / 1, but Tempo is 24-bit
    let data = render_midi(&[mk_note(60, 100, 0, 480, 0)], 0)?;
    let smf = parse_midi(&data)?;
    for ev in smf.tracks.first().context("missing MIDI track")? {
        if let midly::TrackEventKind::Meta(midly::MetaMessage::Tempo(t)) = ev.kind {
            assert_eq!(t.as_int(), 60_000_000u32 & 0xFF_FFFF);
            return Ok(());
        }
    }
    anyhow::bail!("no tempo event found")
}

#[test]
fn midi_tempo_max_u16() -> anyhow::Result<()> {
    let data = render_midi(&[mk_note(60, 100, 0, 480, 0)], u16::MAX)?;
    let smf = parse_midi(&data)?;
    for ev in smf.tracks.first().context("missing MIDI track")? {
        if let midly::TrackEventKind::Meta(midly::MetaMessage::Tempo(t)) = ev.kind {
            let expected = 60_000_000u32 / u16::MAX as u32;
            assert_eq!(t.as_int(), expected);
            return Ok(());
        }
    }
    anyhow::bail!("no tempo event found")
}

// =========================================================================
// Channel clamping
// =========================================================================

#[test]
fn midi_channel_15_accepted() -> anyhow::Result<()> {
    let data = render_midi(&[mk_note(60, 100, 0, 480, 15)], 120)?;
    let smf = parse_midi(&data)?;
    assert_eq!(
        note_events(&smf)?,
        [(0, 15, On(60, 100)), (480, 15, Off(60))]
    );
    Ok(())
}

#[test]
fn midi_channel_16_clamped_to_15() -> anyhow::Result<()> {
    let data = render_midi(&[mk_note(60, 100, 0, 480, 16)], 120)?;
    let smf = parse_midi(&data)?;
    assert_eq!(
        note_events(&smf)?,
        [(0, 15, On(60, 100)), (480, 15, Off(60))]
    );
    Ok(())
}

#[test]
fn midi_channel_255_clamped_to_15() -> anyhow::Result<()> {
    let data = render_midi(&[mk_note(60, 100, 0, 480, 255)], 120)?;
    let smf = parse_midi(&data)?;
    assert_eq!(
        note_events(&smf)?,
        [(0, 15, On(60, 100)), (480, 15, Off(60))]
    );
    Ok(())
}

// =========================================================================
// Key / velocity extremes
// =========================================================================

#[test]
fn midi_key_zero() -> anyhow::Result<()> {
    let data = render_midi(&[mk_note(0, 100, 0, 480, 0)], 120)?;
    let smf = parse_midi(&data)?;
    for ev in smf.tracks.first().context("missing MIDI track")? {
        if let midly::TrackEventKind::Midi {
            message: midly::MidiMessage::NoteOn { key, .. },
            ..
        } = ev.kind
        {
            assert_eq!(key.as_int(), 0);
            return Ok(());
        }
    }
    anyhow::bail!("no NoteOn found")
}

#[test]
fn midi_key_127() -> anyhow::Result<()> {
    let data = render_midi(&[mk_note(127, 100, 0, 480, 0)], 120)?;
    let smf = parse_midi(&data)?;
    for ev in smf.tracks.first().context("missing MIDI track")? {
        if let midly::TrackEventKind::Midi {
            message: midly::MidiMessage::NoteOn { key, .. },
            ..
        } = ev.kind
        {
            assert_eq!(key.as_int(), 127);
            return Ok(());
        }
    }
    anyhow::bail!("no NoteOn found")
}

#[test]
fn midi_velocity_zero_still_emits_note_on() -> anyhow::Result<()> {
    let data = render_midi(&[mk_note(60, 0, 0, 480, 0)], 120)?;
    let smf = parse_midi(&data)?;
    let has_note_on = smf
        .tracks
        .first()
        .context("missing MIDI track")?
        .iter()
        .any(|ev| {
            matches!(
                ev.kind,
                midly::TrackEventKind::Midi {
                    message: midly::MidiMessage::NoteOn { .. },
                    ..
                }
            )
        });
    assert!(has_note_on, "velocity=0 note should still produce NoteOn");
    Ok(())
}

#[test]
fn midi_velocity_127() -> anyhow::Result<()> {
    let data = render_midi(&[mk_note(60, 127, 0, 480, 0)], 120)?;
    let smf = parse_midi(&data)?;
    for ev in smf.tracks.first().context("missing MIDI track")? {
        if let midly::TrackEventKind::Midi {
            message: midly::MidiMessage::NoteOn { vel, .. },
            ..
        } = ev.kind
        {
            assert_eq!(vel.as_int(), 127);
            return Ok(());
        }
    }
    anyhow::bail!("no NoteOn found")
}

// =========================================================================
// Overlapping / simultaneous notes
// =========================================================================

#[test]
fn midi_overlapping_notes_same_key_valid() -> anyhow::Result<()> {
    let notes = vec![
        mk_note(60, 100, 0, 960, 0),
        mk_note(60, 80, 480, 960, 0), // overlaps first
    ];
    let data = render_midi(&notes, 120)?;
    let smf = parse_midi(&data)?;
    let note_ons = smf
        .tracks
        .first()
        .context("missing MIDI track")?
        .iter()
        .filter(|ev| {
            matches!(
                ev.kind,
                midly::TrackEventKind::Midi {
                    message: midly::MidiMessage::NoteOn { .. },
                    ..
                }
            )
        })
        .count();
    assert_eq!(note_ons, 2, "both note-ons should be present");
    Ok(())
}

#[test]
fn midi_chord_all_at_tick_zero() -> anyhow::Result<()> {
    let notes = vec![
        mk_note(60, 100, 0, 480, 0),
        mk_note(64, 100, 0, 480, 0),
        mk_note(67, 100, 0, 480, 0),
    ];
    let data = render_midi(&notes, 120)?;
    let smf = parse_midi(&data)?;
    // All three NoteOn events should exist
    let note_ons = smf
        .tracks
        .first()
        .context("missing MIDI track")?
        .iter()
        .filter(|ev| {
            matches!(
                ev.kind,
                midly::TrackEventKind::Midi {
                    message: midly::MidiMessage::NoteOn { .. },
                    ..
                }
            )
        })
        .count();
    assert_eq!(note_ons, 3);
    Ok(())
}

// =========================================================================
// Delta timing correctness
// =========================================================================

#[test]
fn midi_events_sorted_by_absolute_time() -> anyhow::Result<()> {
    // Provide notes out of order
    let notes = vec![
        mk_note(72, 100, 960, 480, 0),
        mk_note(60, 100, 0, 480, 0),
        mk_note(64, 100, 480, 480, 0),
    ];
    let data = render_midi(&notes, 120)?;
    let smf = parse_midi(&data)?;

    // Verify monotonically increasing absolute time
    assert_eq!(
        note_events(&smf)?,
        [
            (0, 0, On(60, 100)),
            (480, 0, Off(60)),
            (480, 0, On(64, 100)),
            (960, 0, Off(64)),
            (960, 0, On(72, 100)),
            (1440, 0, Off(72))
        ]
    );
    Ok(())
}

#[test]
fn midi_zero_duration_note_on_off_same_tick() -> anyhow::Result<()> {
    let data = render_midi(&[mk_note(60, 100, 100, 0, 0)], 120)?;
    let smf = parse_midi(&data)?;

    assert_eq!(
        note_events(&smf)?,
        [(100, 0, Off(60)), (100, 0, On(60, 100))]
    );
    Ok(())
}

// =========================================================================
// Event counts
// =========================================================================

#[test]
fn midi_event_count_for_n_notes() -> anyhow::Result<()> {
    for n in [1, 5, 10, 20] {
        let notes: Vec<MidiNote> = (0..n)
            .map(|i| mk_note(60 + (i % 12) as u8, 100, i as u32 * 480, 480, 0))
            .collect();
        let data = render_midi(&notes, 120)?;
        let smf = parse_midi(&data)?;
        // Events = 1 tempo + n NoteOn + n NoteOff + 1 EndOfTrack
        let expected = 1 + 2 * n + 1;
        assert_eq!(
            smf.tracks[0].len(),
            expected,
            "n={n}: expected {expected} events"
        );
    }
    Ok(())
}

// =========================================================================
// Large start offset / saturating_sub
// =========================================================================

#[test]
fn midi_large_start_offset_no_overflow() -> anyhow::Result<()> {
    let note = mk_note(60, 100, u32::MAX - 100, 50, 0);
    let data = render_midi(std::slice::from_ref(&note), 120)?;
    let smf = parse_midi(&data)?;
    // Must parse without error
    assert!(smf.tracks[0].len() >= 3); // tempo + note_on + note_off + eot
    Ok(())
}

#[test]
fn midi_max_start_with_zero_duration_no_overflow() -> anyhow::Result<()> {
    // start + duration = u32::MAX + 0 — no overflow
    let note = mk_note(60, 100, u32::MAX, 0, 0);
    let data = render_midi(std::slice::from_ref(&note), 120)?;
    assert_eq!(&data[..4], b"MThd");
    Ok(())
}

// =========================================================================
// Determinism
// =========================================================================

#[test]
fn midi_deterministic_across_10_runs() -> anyhow::Result<()> {
    let notes = vec![
        mk_note(60, 100, 0, 480, 0),
        mk_note(64, 80, 480, 480, 1),
        mk_note(67, 60, 960, 480, 2),
    ];
    let first = render_midi(&notes, 120)?;
    for _ in 0..10 {
        assert_eq!(
            render_midi(&notes, 120)?,
            first,
            "MIDI must be deterministic"
        );
    }
    Ok(())
}

#[test]
fn midi_different_key_produces_different_output() -> anyhow::Result<()> {
    let a = render_midi(&[mk_note(60, 100, 0, 480, 0)], 120)?;
    let b = render_midi(&[mk_note(72, 100, 0, 480, 0)], 120)?;
    assert_ne!(a, b);
    Ok(())
}

#[test]
fn midi_different_velocity_produces_different_output() -> anyhow::Result<()> {
    let a = render_midi(&[mk_note(60, 50, 0, 480, 0)], 120)?;
    let b = render_midi(&[mk_note(60, 127, 0, 480, 0)], 120)?;
    assert_ne!(a, b);
    Ok(())
}

#[test]
fn midi_different_channel_produces_different_output() -> anyhow::Result<()> {
    let a = render_midi(&[mk_note(60, 100, 0, 480, 0)], 120)?;
    let b = render_midi(&[mk_note(60, 100, 0, 480, 5)], 120)?;
    assert_ne!(a, b);
    Ok(())
}
