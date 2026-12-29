//! Standard MIDI File → PCM.
//!
//! `tutorial01.html`: LiveNovel acepta WAV, MIDI y OGG. El mapper de Windows no
//! está en este host: el sintetizador es **interpretación livenyan** (onda
//! senoidal + ruido en el canal 10). Sin banco GM ni DLS.

use crate::assets::Pcm;

const RATE: u32 = 44_100;
const MAX_SECONDS: f64 = 600.0;
const RELEASE: f64 = 0.08;
const MAX_VOICES: usize = 64;

/// Puerto de software que expone el host. **interpretación livenyan**.
pub const SOFTWARE_PORT: &str = "livenyan";

struct Event {
    tick: u32,
    kind: Kind,
}

enum Kind {
    Tempo(u32),
    NoteOn { ch: u8, note: u8, vel: u8 },
    NoteOff { ch: u8, note: u8 },
    Volume { ch: u8, value: u8 },
}

struct Voice {
    ch: u8,
    note: u8,
    phase: f64,
    amp: f32,
    releasing: bool,
    release_left: f64,
    noise: u32,
}

/// Decodifica un SMF 0/1 a PCM estéreo 44,1 kHz.
pub fn decode(bytes: &[u8]) -> Result<Pcm, String> {
    let (division, events) = parse(bytes)?;
    if division == 0 {
        return Err("MIDI division is zero".into());
    }
    Ok(render(division, &events))
}

fn parse(bytes: &[u8]) -> Result<(u16, Vec<Event>), String> {
    if bytes.len() < 14 || &bytes[..4] != b"MThd" {
        return Err("not a MIDI file".into());
    }
    let header_len = u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize;
    if header_len < 6 || bytes.len() < 8 + header_len {
        return Err("truncated MIDI header".into());
    }
    let format = u16::from_be_bytes(bytes[8..10].try_into().unwrap());
    let tracks = u16::from_be_bytes(bytes[10..12].try_into().unwrap());
    let division = u16::from_be_bytes(bytes[12..14].try_into().unwrap());
    if format > 1 {
        return Err(format!("unsupported MIDI format {format}"));
    }
    if division & 0x8000 != 0 {
        return Err("SMPTE MIDI division is not supported".into());
    }
    let mut offset = 8 + header_len;
    let mut events = Vec::new();
    for _ in 0..tracks {
        if offset + 8 > bytes.len() || &bytes[offset..offset + 4] != b"MTrk" {
            return Err("missing MIDI track".into());
        }
        let len = u32::from_be_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
        offset += 8;
        let end = offset
            .checked_add(len)
            .filter(|end| *end <= bytes.len())
            .ok_or("truncated MIDI track")?;
        parse_track(&bytes[offset..end], &mut events)?;
        offset = end;
    }
    events.sort_by_key(|event| event.tick);
    Ok((division, events))
}

fn parse_track(track: &[u8], events: &mut Vec<Event>) -> Result<(), String> {
    let mut i = 0;
    let mut tick = 0u32;
    let mut running = 0u8;
    while i < track.len() {
        let (delta, next) = vlq(track, i)?;
        i = next;
        tick = tick.saturating_add(delta);
        if i >= track.len() {
            return Err("truncated MIDI event".into());
        }
        let mut status = track[i];
        if status < 0x80 {
            if running < 0x80 {
                return Err("MIDI running status without previous event".into());
            }
            status = running;
        } else {
            i += 1;
            if status < 0xF0 {
                running = status;
            }
        }
        match status {
            0x80..=0x8F => {
                let (a, b, next) = two(track, i)?;
                i = next;
                events.push(Event {
                    tick,
                    kind: Kind::NoteOff {
                        ch: status & 0x0F,
                        note: a,
                    },
                });
                let _ = b;
            }
            0x90..=0x9F => {
                let (note, vel, next) = two(track, i)?;
                i = next;
                events.push(Event {
                    tick,
                    kind: if vel == 0 {
                        Kind::NoteOff {
                            ch: status & 0x0F,
                            note,
                        }
                    } else {
                        Kind::NoteOn {
                            ch: status & 0x0F,
                            note,
                            vel,
                        }
                    },
                });
            }
            0xA0..=0xAF | 0xE0..=0xEF => {
                let (_, _, next) = two(track, i)?;
                i = next;
            }
            0xB0..=0xBF => {
                let (cc, value, next) = two(track, i)?;
                i = next;
                if cc == 7 {
                    events.push(Event {
                        tick,
                        kind: Kind::Volume {
                            ch: status & 0x0F,
                            value,
                        },
                    });
                }
            }
            0xC0..=0xDF => {
                if i >= track.len() {
                    return Err("truncated MIDI program".into());
                }
                i += 1;
            }
            0xF0 | 0xF7 => {
                let (len, next) = vlq(track, i)?;
                i = next
                    .checked_add(len as usize)
                    .filter(|end| *end <= track.len())
                    .ok_or("truncated MIDI sysex")?;
            }
            0xFF => {
                if i >= track.len() {
                    return Err("truncated MIDI meta".into());
                }
                let meta = track[i];
                i += 1;
                let (len, next) = vlq(track, i)?;
                i = next;
                let end = i
                    .checked_add(len as usize)
                    .filter(|end| *end <= track.len())
                    .ok_or("truncated MIDI meta payload")?;
                if meta == 0x51 && len == 3 {
                    let tempo = u32::from_be_bytes([0, track[i], track[i + 1], track[i + 2]]);
                    if tempo > 0 {
                        events.push(Event {
                            tick,
                            kind: Kind::Tempo(tempo),
                        });
                    }
                }
                i = end;
                if meta == 0x2F {
                    break;
                }
            }
            _ => return Err(format!("unknown MIDI status {status:#04x}")),
        }
    }
    Ok(())
}

fn vlq(data: &[u8], mut i: usize) -> Result<(u32, usize), String> {
    let mut value = 0u32;
    for _ in 0..4 {
        let byte = *data.get(i).ok_or("truncated MIDI delta")?;
        i += 1;
        value = (value << 7) | u32::from(byte & 0x7F);
        if byte & 0x80 == 0 {
            return Ok((value, i));
        }
    }
    Err("MIDI delta too long".into())
}

fn two(data: &[u8], i: usize) -> Result<(u8, u8, usize), String> {
    let a = *data.get(i).ok_or("truncated MIDI data")?;
    let b = *data.get(i + 1).ok_or("truncated MIDI data")?;
    Ok((a, b, i + 2))
}

fn render(division: u16, events: &[Event]) -> Pcm {
    let mut tempo = 500_000u32;
    let mut tick = 0u32;
    let mut seconds = 0.0f64;
    let mut timed: Vec<(f64, &Kind)> = Vec::with_capacity(events.len());
    for event in events {
        let dt = event.tick.saturating_sub(tick) as f64;
        seconds += dt * f64::from(tempo) / (f64::from(division) * 1_000_000.0);
        tick = event.tick;
        if let Kind::Tempo(next) = event.kind {
            tempo = next;
        }
        timed.push((seconds, &event.kind));
    }
    let duration = (seconds + RELEASE).min(MAX_SECONDS);
    let frames = ((duration * f64::from(RATE)).ceil() as usize).max(1);
    let mut samples = vec![0i16; frames * 2];
    let mut voices: Vec<Voice> = Vec::new();
    let mut volume = [1.0f32; 16];
    let mut event_i = 0;
    for frame in 0..frames {
        let now = frame as f64 / f64::from(RATE);
        while event_i < timed.len() && timed[event_i].0 <= now {
            match *timed[event_i].1 {
                Kind::NoteOn { ch, note, vel } => {
                    voices.retain(|voice| !(voice.ch == ch && voice.note == note));
                    if voices.len() >= MAX_VOICES {
                        voices.remove(0);
                    }
                    voices.push(Voice {
                        ch,
                        note,
                        phase: 0.0,
                        amp: f32::from(vel) / 127.0,
                        releasing: false,
                        release_left: RELEASE,
                        noise: 0xA341_316C ^ u32::from(note) << 8,
                    });
                }
                Kind::NoteOff { ch, note } => {
                    for voice in &mut voices {
                        if voice.ch == ch && voice.note == note && !voice.releasing {
                            voice.releasing = true;
                            voice.release_left = RELEASE;
                        }
                    }
                }
                Kind::Volume { ch, value } => {
                    volume[ch as usize] = f32::from(value) / 127.0;
                }
                Kind::Tempo(_) => {}
            }
            event_i += 1;
        }
        let mut mix = 0.0f32;
        voices.retain_mut(|voice| {
            let sample = if voice.ch == 9 {
                voice.noise = voice
                    .noise
                    .wrapping_mul(1_664_525)
                    .wrapping_add(1_013_904_223);
                ((voice.noise >> 16) as i16 as f32) / 32768.0
            } else {
                let freq = 440.0 * (2.0f64).powf((f64::from(voice.note) - 69.0) / 12.0);
                voice.phase = (voice.phase + freq / f64::from(RATE)).fract();
                (voice.phase * std::f64::consts::TAU).sin() as f32
            };
            let env = if voice.releasing {
                voice.release_left = (voice.release_left - 1.0 / f64::from(RATE)).max(0.0);
                (voice.release_left / RELEASE) as f32
            } else {
                1.0
            };
            mix += sample * voice.amp * env * volume[voice.ch as usize] * 0.2;
            !voice.releasing || voice.release_left > 0.0
        });
        let pcm = (mix.clamp(-1.0, 1.0) * 32767.0) as i16;
        samples[frame * 2] = pcm;
        samples[frame * 2 + 1] = pcm;
    }
    Pcm {
        rate: RATE,
        channels: 2,
        samples,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_note() -> Vec<u8> {
        let mut track = Vec::new();
        // delta 0, note on C4 vel 100; delta 480, note off; end
        track.extend_from_slice(&[0x00, 0x90, 60, 100]);
        track.extend_from_slice(&[0x83, 0x60, 0x80, 60, 0]);
        track.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);
        let mut out = b"MThd".to_vec();
        out.extend_from_slice(&6u32.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&480u16.to_be_bytes());
        out.extend_from_slice(b"MTrk");
        out.extend_from_slice(&(track.len() as u32).to_be_bytes());
        out.extend_from_slice(&track);
        out
    }

    #[test]
    fn synthesizes_a_format0_note_to_audible_pcm() {
        let pcm = decode(&one_note()).unwrap();
        assert_eq!((pcm.rate, pcm.channels), (44_100, 2));
        assert!(pcm.samples.iter().any(|sample| sample.abs() > 100));
        // 480 ticks a 120 bpm = 0,5 s, más la cola de release.
        let frames = pcm.samples.len() / 2;
        assert!(frames > 20_000 && frames < 30_000);
    }

    #[test]
    fn rejects_truncated_midi() {
        assert!(decode(b"MThd").is_err());
        assert!(decode(b"RIFF").is_err());
    }
}
