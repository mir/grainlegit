//! The packets of PTP/IP: a length and a type, and then what the type says.

use crate::{Error, Result};
use std::io::{Read, Write};

pub const INIT_COMMAND: u32 = 1;
pub const INIT_COMMAND_ACK: u32 = 2;
pub const INIT_EVENT: u32 = 3;
pub const INIT_EVENT_ACK: u32 = 4;
pub const INIT_FAIL: u32 = 5;
pub const REQUEST: u32 = 6;
pub const RESPONSE: u32 = 7;
pub const EVENT: u32 = 8;
pub const START_DATA: u32 = 9;
pub const DATA: u32 = 10;
pub const END_DATA: u32 = 12;
pub const PROBE: u32 = 13;
pub const PROBE_ANSWER: u32 = 14;

/// No packet except for data is anywhere near as long.
const LONGEST: usize = 64 * 1024;

/// Sends a packet in one piece.
pub fn send(stream: &mut impl Write, kind: u32, payload: &[u8]) -> Result<()> {
    let mut packet = Vec::with_capacity(8 + payload.len());
    packet.extend((8 + payload.len() as u32).to_le_bytes());
    packet.extend(kind.to_le_bytes());
    packet.extend(payload);
    stream.write_all(&packet)?;
    Ok(())
}

/// The type of the next packet, and how many bytes follow.
pub fn head(stream: &mut impl Read) -> Result<(u32, usize)> {
    let mut head = [0; 8];
    stream.read_exact(&mut head)?;
    let [length, kind] = [0, 4].map(|at| {
        let bytes = head[at..at + 4].try_into().expect("four bytes");
        u32::from_le_bytes(bytes)
    });
    let rest = (length as usize).checked_sub(8);
    Ok((
        kind,
        rest.ok_or(Error::Nonsense("a packet without a head"))?,
    ))
}

/// The rest of a packet that is not data.
pub fn rest(stream: &mut impl Read, length: usize) -> Result<Vec<u8>> {
    if length > LONGEST {
        return Err(Error::Nonsense("a packet that is too long"));
    }
    let mut payload = vec![0; length];
    stream.read_exact(&mut payload)?;
    Ok(payload)
}

pub fn receive(stream: &mut impl Read) -> Result<(u32, Vec<u8>)> {
    let (kind, length) = head(stream)?;
    Ok((kind, rest(stream, length)?))
}
