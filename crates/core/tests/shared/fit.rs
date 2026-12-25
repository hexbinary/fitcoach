//! Writes small FIT files with invented measurements.

/// Field number and size, then what each moment has in them. All bits set
/// is "not measured".
pub(crate) const FIELDS: [(u8, u8); 9] = [
    (253, 4),
    (3, 1),
    (4, 1),
    (73, 4),
    (7, 2),
    (78, 4),
    (5, 4),
    (84, 2),
    (41, 2),
];

/// One moment: seconds since the start, and values in everyday units.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Moment {
    pub(crate) second: u32,
    pub(crate) hr: u8,
    /// Steps a minute.
    pub(crate) steps: u8,
    /// Millimetres a second.
    pub(crate) speed: u32,
    /// Decimetres above the sea.
    pub(crate) height: u32,
    /// Centimetres since the start.
    pub(crate) distance: u32,
}

/// 2030-01-01 in FIT's own time.
pub(crate) const START: u32 = 1_262_390_400;
/// The same in Unix time.
pub(crate) const START_UNIX: i64 = 1_893_456_000;

pub(crate) fn file(messages: &[u8]) -> Vec<u8> {
    let mut file = vec![14, 0x20, 0, 0];
    file.extend(u32::try_from(messages.len()).unwrap().to_le_bytes());
    file.extend(b".FIT");
    file.extend([0, 0]);
    file.extend(messages);
    file.extend([0, 0]);
    file
}

pub(crate) fn define(kind: u8, message: u16, fields: &[(u8, u8)]) -> Vec<u8> {
    let mut out = vec![0x40 | kind, 0, 0];
    out.extend(message.to_le_bytes());
    out.push(u8::try_from(fields.len()).unwrap());
    for (field, size) in fields {
        out.extend([*field, *size, 0]);
    }
    out
}

pub(crate) fn moment(m: &Moment) -> Vec<u8> {
    let mut out = vec![0];
    out.extend((START + m.second).to_le_bytes());
    out.extend([m.hr, m.steps / 2]);
    out.extend(m.speed.to_le_bytes());
    out.extend(250_u16.to_le_bytes());
    out.extend((m.height / 2 + 2500).to_le_bytes());
    out.extend(m.distance.to_le_bytes());
    out.extend(4900_u16.to_le_bytes());
    out.extend(2500_u16.to_le_bytes());
    out
}

/// The timer stopped (4) or started (0) at a second.
pub(crate) fn timer(second: u32, what: u8) -> Vec<u8> {
    let mut out = vec![1];
    out.extend((START + second).to_le_bytes());
    out.extend([0, what]);
    out
}

/// A recording of these moments, with the timer stopped at `stops`.
pub(crate) fn recording(moments: &[Moment], stops: &[u32]) -> Vec<u8> {
    let mut out = define(0, 20, &FIELDS);
    out.extend(define(1, 21, &[(253, 4), (0, 1), (1, 1)]));
    for stop in stops {
        out.extend(timer(*stop, 4));
    }
    for one in moments {
        out.extend(moment(one));
    }
    file(&out)
}
