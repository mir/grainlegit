//! Finds a camera on the network, with a question of multicast DNS.
//!
//! It goes out from an ordinary port, so the answer comes straight back. On Android, that needs
//! neither Java nor a lock for multicast.

use std::io::{self, ErrorKind};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::os::fd::AsRawFd as _;
use std::time::{Duration, Instant};

const GROUP: (Ipv4Addr, u16) = (Ipv4Addr::new(224, 0, 0, 251), 5353);
/// Wi-Fi loses such packets now and then.
const AGAIN: Duration = Duration::from_millis(500);

/// One question for pointers to `_ptp._tcp.local`, with an answer to this port.
const QUESTION: &[u8] = b"\0\0\0\0\0\x01\0\0\0\0\0\0\x04_ptp\x04_tcp\x05local\0\0\x0c\x80\x01";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub address: SocketAddr,
    /// Whether its network profile has a device that it is paired with. Each has room for one.
    pub paired: bool,
}

/// The first camera that answers in this time.
pub fn find(patience: Duration) -> io::Result<Option<Found>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    let end = Instant::now() + patience;
    let mut packet = [0; 9000];
    while Instant::now() < end {
        ask(&socket)?;
        let again = end.min(Instant::now() + AGAIN);
        loop {
            let left = again.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            socket.set_read_timeout(Some(left))?;
            match socket.recv_from(&mut packet) {
                Ok((length, from)) => {
                    if let Some((port, paired)) = read(&packet[..length]) {
                        let address = SocketAddr::new(from.ip(), port);
                        return Ok(Some(Found { address, paired }));
                    }
                }
                Err(error)
                    if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                {
                    break;
                }
                Err(error) => return Err(error),
            }
        }
    }
    Ok(None)
}

/// Asks on every network. The system would choose one, and not the phone's own hotspot.
fn ask(socket: &UdpSocket) -> io::Result<()> {
    let mut result = Err(io::ErrorKind::NetworkUnreachable.into());
    for address in addresses()? {
        let interface = libc::in_addr {
            s_addr: u32::from(address).to_be(),
        };
        // SAFETY: the option takes an address of this size, and the socket is open.
        let set = unsafe {
            libc::setsockopt(
                socket.as_raw_fd(),
                libc::IPPROTO_IP,
                libc::IP_MULTICAST_IF,
                (&raw const interface).cast(),
                size_of_val(&interface) as libc::socklen_t,
            )
        };
        let sent = match set {
            0 => socket.send_to(QUESTION, GROUP).map(drop),
            _ => Err(io::Error::last_os_error()),
        };
        // One network that works is enough.
        if result.is_err() {
            result = sent;
        }
    }
    result
}

/// The addresses of this device on networks that can ask everybody.
pub fn addresses() -> io::Result<Vec<Ipv4Addr>> {
    let mut first = std::ptr::null_mut();
    // SAFETY: this sets the pointer to a list, which is freed below.
    if unsafe { libc::getifaddrs(&mut first) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut found = Vec::new();
    let mut next = first;
    // SAFETY: the list ends with null, and stays as it is until it is freed.
    while let Some(entry) = unsafe { next.as_ref() } {
        next = entry.ifa_next;
        let flags = entry.ifa_flags as i32;
        let wanted = libc::IFF_UP | libc::IFF_MULTICAST;
        if flags & (wanted | libc::IFF_LOOPBACK) != wanted || entry.ifa_addr.is_null() {
            continue;
        }
        // SAFETY: every address starts with its family, and this family has this type.
        unsafe {
            if i32::from((*entry.ifa_addr).sa_family) == libc::AF_INET {
                let address = entry.ifa_addr.cast::<libc::sockaddr_in>().read_unaligned();
                found.push(u32::from_be(address.sin_addr.s_addr).into());
            }
        }
    }
    // SAFETY: the list is from getifaddrs, and nothing uses it any more.
    unsafe { libc::freeifaddrs(first) };
    Ok(found)
}

/// The port of a camera, and whether it is paired, if that is what answers.
fn read(packet: &[u8]) -> Option<(u16, bool)> {
    const TEXT: u16 = 16;
    const SERVICE: u16 = 33;
    let number = |at: usize| Some(u16::from_be_bytes([*packet.get(at)?, *packet.get(at + 1)?]));
    // Where a name ends. It may end with a pointer to the rest.
    let skip = |mut at: usize| loop {
        match *packet.get(at)? {
            0 => return Some(at + 1),
            0xC0.. => return Some(at + 2),
            length => at += 1 + usize::from(length),
        }
    };
    let mut at = 12;
    for _ in 0..number(4)? {
        at = skip(at)? + 4;
    }
    let (mut port, mut paired) = (None, None);
    for _ in 0..u32::from(number(6)?) + u32::from(number(8)?) + u32::from(number(10)?) {
        at = skip(at)?;
        let kind = number(at)?;
        let length = usize::from(number(at + 8)?);
        let data = packet.get(at + 10..at + 10 + length)?;
        match kind {
            // After its priority and weight.
            SERVICE => port = Some(number(at + 14)?),
            TEXT => paired = paired.or(pairing(data)),
            _ => {}
        }
        at += 10 + length;
    }
    Some((port?, paired?))
}

/// Whether a camera says that it is paired. None for anything but a camera of Nikon.
fn pairing(mut text: &[u8]) -> Option<bool> {
    while let Some((&length, rest)) = text.split_first() {
        let (entry, rest) = rest.split_at_checked(usize::from(length))?;
        if let Some(apps) = entry.strip_prefix(b"apps=") {
            // In its menus for computers and for phones. While it waits, it announces another.
            return Some([&b"$DSC"[..], b"NSCC"].contains(&apps));
        }
        text = rest;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(apps: &str) -> Vec<u8> {
        let mut packet =
            b"\0\0\x84\0\0\x01\0\x01\0\0\0\x02\x04_ptp\x04_tcp\x05local\0\0\x0c\0\x01".to_vec();
        let mut record = |kind: u8, data: &[u8]| {
            packet.extend([0xC0, 12, 0, kind, 0, 1, 0, 0, 0, 10, 0, data.len() as u8]);
            packet.extend(data);
        };
        record(12, b"\x02ZR\xC0\x0C");
        let apps = format!("apps={apps}");
        record(
            16,
            &[&b"\x05ver=1"[..], &[apps.len() as u8], apps.as_bytes()].concat(),
        );
        record(33, b"\0\0\0\0\x3D\x7C\x02ZR\xC0\x0C");
        packet
    }

    #[test]
    fn answers_tell_where_a_camera_is() {
        assert_eq!(read(&answer("NSCC")), Some((crate::PORT, true)));
        assert_eq!(read(&answer("$DSC")), Some((crate::PORT, true)));
        assert_eq!(read(&answer("PAIR")), Some((crate::PORT, false)));
        // Anything may arrive.
        let whole = answer("NSCC");
        for length in 0..whole.len() {
            assert_eq!(read(&whole[..length]), None);
        }
    }
}
