//! Reads the few messages fitcoach uses from a FIT file, Garmin's format for
//! recordings (ADR-0014). A file is a list of messages; before the first of
//! each kind comes a definition with the size of its fields.

use std::collections::BTreeMap;

/// FIT counts seconds from the last moment of 1989, in UTC.
const EPOCH: i64 = 631_065_600;
const EVENT: u16 = 21;
const RECORD: u16 = 20;
/// The time field, the same in every message.
const TIME: u8 = 253;

/// One message: its unsigned whole numbers, by field number.
pub(crate) type Fields = BTreeMap<u8, u32>;

/// What a recording holds, in the file's order.
#[derive(Default)]
pub(crate) struct Fit {
    /// Measurements, by the second they were made (Unix time).
    pub(crate) records: Vec<(i64, Fields)>,
    /// When the timer was stopped, by the athlete or by itself.
    pub(crate) stops: Vec<i64>,
}

struct Definition {
    message: u16,
    big_endian: bool,
    /// Field number and size.
    fields: Vec<(u8, usize)>,
    /// The size of the fields other makers added.
    extra: usize,
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], &'static str> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or("it ends too early")?;
        self.0 = rest;
        Ok(taken)
    }

    fn byte(&mut self) -> Result<u8, &'static str> {
        Ok(self.take(1)?.first().copied().unwrap_or_default())
    }
}

/// A whole number of up to four bytes. All bits set means "not measured".
fn number(bytes: &[u8], big_endian: bool) -> Option<u32> {
    if bytes.is_empty() || bytes.len() > 4 || bytes.iter().all(|b| *b == 0xff) {
        return None;
    }
    let add = |sum: u32, byte: &u8| (sum << 8) | u32::from(*byte);
    Some(if big_endian {
        bytes.iter().fold(0, add)
    } else {
        bytes.iter().rev().fold(0, add)
    })
}

/// Reads a file, which can be several joined together.
pub(crate) fn read(file: &[u8]) -> Result<Fit, &'static str> {
    let mut fit = Fit::default();
    let mut file = Bytes(file);
    while !file.0.is_empty() {
        let header_size = usize::from(file.byte()?);
        let header = file.take(header_size.checked_sub(1).ok_or("not a FIT file")?)?;
        if header.get(7..11) != Some(b".FIT") {
            return Err("not a FIT file");
        }
        let size = header.get(3..7).and_then(|b| number(b, false));
        let size = usize::try_from(size.ok_or("not a FIT file")?).map_err(|_| "it is too long")?;
        messages(Bytes(file.take(size)?), &mut fit)?;
        // Its checksum: the raw store has already checked its own.
        file.take(2)?;
    }
    Ok(fit)
}

fn messages(mut data: Bytes<'_>, fit: &mut Fit) -> Result<(), &'static str> {
    let mut definitions: BTreeMap<u8, Definition> = BTreeMap::new();
    let mut last = 0_u32;
    while !data.0.is_empty() {
        let head = data.byte()?;
        // A short header with the last five bits of the time in it.
        let short = head & 0x80 != 0;
        let kind = if short { (head >> 5) & 3 } else { head & 0x0f };
        if !short && head & 0x40 != 0 {
            let defined = definition(&mut data, head & 0x20 != 0)?;
            definitions.insert(kind, defined);
            continue;
        }
        let defined = definitions
            .get(&kind)
            .ok_or("a message without a definition")?;
        let mut fields = Fields::new();
        for (field, size) in &defined.fields {
            let value = number(data.take(*size)?, defined.big_endian);
            fields.extend(value.map(|value| (*field, value)));
        }
        data.take(defined.extra)?;
        if short {
            let offset = u32::from(head & 0x1f);
            last = last.wrapping_add(offset.wrapping_sub(last) & 0x1f);
        } else if let Some(time) = fields.get(&TIME) {
            last = *time;
        }
        let at = i64::from(last) + EPOCH;
        match defined.message {
            RECORD => fit.records.push((at, fields)),
            // Event 0 is the timer, and these are its ways to stop.
            EVENT if fields.get(&0) == Some(&0) => {
                if matches!(fields.get(&1), Some(1 | 4 | 8 | 9)) {
                    fit.stops.push(at);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn definition(data: &mut Bytes<'_>, extra: bool) -> Result<Definition, &'static str> {
    data.byte()?;
    let big_endian = data.byte()? == 1;
    let message = number(data.take(2)?, big_endian).and_then(|n| u16::try_from(n).ok());
    let sizes = |data: &mut Bytes<'_>| -> Result<Vec<(u8, usize)>, &'static str> {
        let count = data.byte()?;
        (0..count)
            .map(|_| {
                let field = data.take(3)?;
                let at = |place: usize| field.get(place).copied().unwrap_or_default();
                Ok((at(0), usize::from(at(1))))
            })
            .collect()
    };
    let fields = sizes(data)?;
    let extra = if extra { sizes(data)? } else { Vec::new() };
    Ok(Definition {
        message: message.unwrap_or(u16::MAX),
        big_endian,
        fields,
        extra: extra.iter().map(|(_, size)| size).sum(),
    })
}
