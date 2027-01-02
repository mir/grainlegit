//! A connection to a camera.

use crate::data::{DeviceInfo, Fields, ObjectInfo, pairing_code, utf16};
use crate::packet::{self, head, receive, send};
use crate::{Error, Result, operation as op, response};
use std::io::{self, Read as _};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// Some of Nikon's cameras are said to drop a connection that sends anything right after it is made.
/// A ZR does not, so this is only for another try.
const SETTLE: Duration = Duration::from_millis(350);
/// A connection that fails later than this fails for another reason.
const AT_ONCE: Duration = Duration::from_secs(1);
const CONNECT: Duration = Duration::from_secs(5);
const ANSWER: Duration = Duration::from_secs(20);
/// Somebody may have to press a button on the camera first.
const CONFIRM: Duration = Duration::from_secs(90);
const GOODBYE: Duration = Duration::from_secs(2);

const PIECE: usize = 256 * 1024;
/// Lists and thumbnails are much shorter.
const LONGEST_ANSWER: usize = 32 * 1024 * 1024;

const DEVICE_CHANGED: u16 = 0x4008;
/// Parameters of [op::PAIRING_MODE].
const START: u32 = 9;
const STOP: u32 = 13;

/// The id of every phone: in its menu for phones, a camera refuses others.
pub const PHONE: [u8; 16] = [
    0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF,
];

/// Who connects. In its menu for computers, a camera knows those it paired with by the id, so it has to stay the same.
#[derive(Clone, Debug)]
pub struct Identity {
    pub id: [u8; 16],
    pub name: String,
}

/// A pairing that waits for somebody to compare the code with the one on the camera.
#[derive(Clone, Debug, PartialEq)]
pub struct Pairing {
    pub code: String,
    /// Whether the camera is in its menu for phones, and not in the one for computers.
    pub phone: bool,
}

/// Formats to list.
pub const ANY: u32 = 0;
pub const JPEG: u32 = 0x3801;

pub struct Camera {
    commands: TcpStream,
    events: TcpStream,
    /// The codes of events. Ends with the connection.
    heard: Receiver<u16>,
    /// The number of the next operation.
    number: u32,
    /// Whether the camera has a session to close.
    open: bool,
    buffer: Vec<u8>,
    /// The camera's own id.
    pub id: [u8; 16],
}

fn connect(address: SocketAddr, settle: Duration) -> Result<TcpStream> {
    let stream = TcpStream::connect_timeout(&address, CONNECT)?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(ANSWER))?;
    stream.set_write_timeout(Some(ANSWER))?;
    std::thread::sleep(settle);
    Ok(stream)
}

/// Reads events for as long as the connection lasts: a camera stalls if nobody does.
fn listen(mut stream: TcpStream, tell: &Sender<u16>) -> Result<()> {
    loop {
        match receive(&mut stream)? {
            (packet::EVENT, payload) => {
                // Nobody has to care about events.
                let _ = tell.send(Fields(&payload).u16()?);
            }
            (packet::PROBE, _) => send(&mut stream, packet::PROBE_ANSWER, &[])?,
            _ => {}
        }
    }
}

impl Camera {
    /// Connects and opens a session.
    pub fn connect(address: SocketAddr, identity: &Identity) -> Result<Self> {
        let start = Instant::now();
        match Self::greet(address, identity, Duration::ZERO) {
            Err(Error::Lost(_)) if start.elapsed() < AT_ONCE => {
                Self::greet(address, identity, SETTLE)
            }
            result => result,
        }
    }

    fn greet(address: SocketAddr, identity: &Identity, settle: Duration) -> Result<Self> {
        let mut commands = connect(address, settle)?;
        let mut hello = identity.id.to_vec();
        let name = identity.name.encode_utf16().chain([0]);
        hello.extend(name.flat_map(u16::to_le_bytes));
        hello.extend(0x0001_0000u32.to_le_bytes());
        send(&mut commands, packet::INIT_COMMAND, &hello)?;
        let (kind, answer) = receive(&mut commands)?;
        let mut answer = Fields(&answer);
        match kind {
            packet::INIT_COMMAND_ACK => {}
            packet::INIT_FAIL => return Err(Error::Refused(answer.u32()?)),
            _ => return Err(Error::Nonsense("no answer to the greeting")),
        }
        let connection = answer.u32()?;
        let id = answer.take(16)?.try_into().expect("sixteen bytes");

        let mut events = connect(address, settle)?;
        send(&mut events, packet::INIT_EVENT, &connection.to_le_bytes())?;
        if receive(&mut events)?.0 != packet::INIT_EVENT_ACK {
            return Err(Error::Nonsense("no answer for events"));
        }
        // Events may be hours apart.
        events.set_read_timeout(None)?;
        let (tell, heard) = channel();
        let stream = events.try_clone()?;
        let listen = move || {
            let _ = listen(stream, &tell);
        };
        let thread = std::thread::Builder::new().name("camera events".into());
        thread.spawn(listen)?;

        let mut camera = Self {
            commands,
            events,
            heard,
            number: 0,
            open: false,
            buffer: vec![0; PIECE],
            id,
        };
        match camera.ask(op::OPEN_SESSION, &[1]) {
            Ok(_)
            | Err(Error::Response {
                code: response::SESSION_ALREADY_OPEN,
                ..
            }) => camera.open = true,
            Err(error) => return Err(error),
        }
        Ok(camera)
    }

    /// Runs an operation. Hands over its data as it comes, and returns how much there was.
    ///
    /// If that cannot be written, this still reads the rest, as the connection is of no use
    /// otherwise.
    fn run(
        &mut self,
        operation: u16,
        parameters: &[u32],
        write: &mut dyn FnMut(&[u8]) -> io::Result<()>,
    ) -> Result<u64> {
        let result = self.exchange(operation, parameters, write);
        if matches!(result, Err(Error::Lost(_) | Error::Nonsense(_))) {
            // Whatever comes next may belong to this operation still.
            self.open = false;
            self.hang_up();
        }
        result
    }

    fn exchange(
        &mut self,
        operation: u16,
        parameters: &[u32],
        write: &mut dyn FnMut(&[u8]) -> io::Result<()>,
    ) -> Result<u64> {
        let number = self.number;
        self.number += 1;
        // That no data goes to the camera.
        let mut request = 1u32.to_le_bytes().to_vec();
        request.extend(operation.to_le_bytes());
        request.extend(number.to_le_bytes());
        request.extend(parameters.iter().copied().flat_map(u32::to_le_bytes));
        send(&mut self.commands, packet::REQUEST, &request)?;

        let mut total = 0;
        let mut unwritten = None;
        loop {
            let (kind, length) = head(&mut self.commands)?;
            match kind {
                packet::DATA | packet::END_DATA => {
                    let mut left = length
                        .checked_sub(4)
                        .ok_or(Error::Nonsense("data without a number"))?;
                    self.check(number)?;
                    while left > 0 {
                        let piece = left.min(PIECE);
                        let piece = &mut self.buffer[..piece];
                        self.commands.read_exact(piece)?;
                        left -= piece.len();
                        total += piece.len() as u64;
                        if unwritten.is_none() {
                            unwritten = write(piece).err();
                        }
                    }
                }
                packet::RESPONSE => {
                    let payload = packet::rest(&mut self.commands, length)?;
                    let mut fields = Fields(&payload);
                    let code = fields.u16()?;
                    if fields.u32()? != number {
                        return Err(Error::Nonsense("an answer to something else"));
                    }
                    if code != response::OK {
                        return Err(Error::Response { operation, code });
                    }
                    return match unwritten {
                        Some(error) => Err(Error::Write(error)),
                        None => Ok(total),
                    };
                }
                // The start of data says how much there is, but not all cameras know.
                _ => drop(packet::rest(&mut self.commands, length)?),
            }
        }
    }

    /// Reads the number of the operation that data belongs to.
    fn check(&mut self, number: u32) -> Result<()> {
        let mut bytes = [0; 4];
        self.commands.read_exact(&mut bytes)?;
        if u32::from_le_bytes(bytes) != number {
            return Err(Error::Nonsense("data for something else"));
        }
        Ok(())
    }

    /// Runs an operation that answers with little data.
    pub fn ask(&mut self, operation: u16, parameters: &[u32]) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        self.run(operation, parameters, &mut |piece| {
            if data.len() + piece.len() > LONGEST_ANSWER {
                return Err(io::Error::other("an answer that is too long"));
            }
            data.extend_from_slice(piece);
            Ok(())
        })?;
        Ok(data)
    }

    /// Asks for a code, which the camera shows too. Has to come before anything else. A camera in its
    /// menu for phones wants to hear first that this is a pairing.
    pub fn start_pairing(&mut self, phone: bool) -> Result<Pairing> {
        if phone {
            self.ask(op::PAIRING_MODE, &[START])?;
        }
        let code = pairing_code(&self.ask(op::GET_PAIRING_CODE, &[])?)?;
        Ok(Pairing { code, phone })
    }

    /// Accepts the code, and waits until somebody does so on the camera.
    ///
    /// The camera may then start its Wi-Fi again, so this takes a while to [Camera::connect] to.
    pub fn finish_pairing(mut self, pairing: &Pairing) -> Result<()> {
        self.commands.set_read_timeout(Some(CONFIRM))?;
        // The camera gets a response too, for once.
        self.ask(op::CONFIRM_PAIRING, &[response::OK.into()])?;
        if pairing.phone {
            self.commands.set_read_timeout(Some(ANSWER))?;
            // By now it is paired, whatever the answer.
            let _ = self.ask(op::PAIRING_MODE, &[STOP]);
            return Ok(());
        }
        // The camera ends the connection by itself, and does not expect a goodbye.
        self.open = false;
        let end = Instant::now() + CONFIRM;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.heard.recv_timeout(left) {
                Ok(DEVICE_CHANGED) => return Ok(()),
                Ok(_) => {}
                // The camera may hang up before the event gets here. Connecting again will tell.
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => return Err(Error::Unconfirmed),
            }
        }
    }

    pub fn device(&mut self) -> Result<DeviceInfo> {
        DeviceInfo::parse(&self.ask(op::GET_DEVICE_INFO, &[])?)
    }

    pub fn cards(&mut self) -> Result<Vec<u32>> {
        let cards = match self.ask(op::GET_CARD_IDS, &[]) {
            Err(Error::Response { .. }) => self.ask(op::GET_STORAGE_IDS, &[])?,
            cards => cards?,
        };
        Fields(&cards).u32s()
    }

    /// Everything on a card of a format, or also folders with [ANY].
    pub fn handles(&mut self, card: u32, format: u32) -> Result<Vec<u32>> {
        let handles = self.ask(op::GET_OBJECT_HANDLES, &[card, format, 0])?;
        Fields(&handles).u32s()
    }

    /// As [Camera::handles], but on all cards. Fails only if there is no card at all.
    pub fn all_handles(&mut self, format: u32) -> Result<Vec<u32>> {
        let mut all = Vec::new();
        let mut missing = None;
        let mut found = false;
        for card in self.cards()? {
            match self.handles(card, format) {
                Ok(handles) => {
                    all.extend(handles);
                    found = true;
                }
                Err(
                    error @ Error::Response {
                        code: response::NO_CARD,
                        ..
                    },
                ) => missing = Some(error),
                Err(error) => return Err(error),
            }
        }
        match missing {
            Some(error) if !found => Err(error),
            _ => Ok(all),
        }
    }

    pub fn info(&mut self, handle: u32) -> Result<ObjectInfo> {
        ObjectInfo::parse(handle, &self.ask(op::GET_OBJECT_INFO, &[handle])?)
    }

    /// A small JPEG.
    pub fn thumb(&mut self, handle: u32) -> Result<Vec<u8>> {
        self.ask(op::GET_THUMB, &[handle])
    }

    /// A larger JPEG than [Camera::thumb], from cameras that have one.
    pub fn large_thumb(&mut self, handle: u32) -> Result<Vec<u8>> {
        self.ask(op::GET_LARGE_THUMB, &[handle])
    }

    /// How long a file is.
    pub fn length(&mut self, handle: u32) -> Result<u64> {
        let length = self.ask(op::GET_LENGTH, &[handle])?;
        let mut fields = Fields(&length);
        Ok(u64::from(fields.u32()?) | u64::from(fields.u32()?) << 32)
    }

    /// Reads a part of a file, and returns how long it is. It may be shorter than asked for.
    pub fn read(
        &mut self,
        handle: u32,
        from: u64,
        length: u32,
        write: &mut dyn FnMut(&[u8]) -> io::Result<()>,
    ) -> Result<u64> {
        // Both as their low and high halves.
        let parameters = [handle, from as u32, (from >> 32) as u32, length, 0];
        self.run(op::GET_PART, &parameters, write)
    }

    /// Reads a whole file at once. Nothing can stop it on the way.
    pub fn read_all(
        &mut self,
        handle: u32,
        write: &mut dyn FnMut(&[u8]) -> io::Result<()>,
    ) -> Result<u64> {
        self.run(op::GET_OBJECT, &[handle], write)
    }

    fn hang_up(&self) {
        // They may be gone already.
        let _ = self.commands.shutdown(Shutdown::Both);
        let _ = self.events.shutdown(Shutdown::Both);
    }
}

/// A camera has room for one session, and may hold on to one that nobody closed.
impl Drop for Camera {
    fn drop(&mut self) {
        if self.open && self.commands.set_read_timeout(Some(GOODBYE)).is_ok() {
            let _ = self.ask(op::CLOSE_SESSION, &[]);
        }
        self.hang_up();
    }
}

/// The name in a greeting, for [crate::fake].
pub(crate) fn greeting(payload: &[u8]) -> Result<([u8; 16], String)> {
    let mut fields = Fields(payload);
    let id = fields.take(16)?.try_into().expect("sixteen bytes");
    Ok((id, utf16(fields.0)))
}
