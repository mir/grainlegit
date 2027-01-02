//! A camera to test with, on this computer.

use crate::client::{PHONE, greeting};
use crate::packet::{self, receive, send};
use crate::{Result, operation as op, response};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

pub const CODE: &str = "1652";
const CARD: u32 = 0x0001_0001;
const EMPTY_SLOT: u32 = 0x0002_0001;

/// Which menu the camera is in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Menu {
    #[default]
    Computer,
    Phone,
}

#[derive(Default)]
pub struct State {
    pub menu: Menu,
    /// The id of the device it is paired with.
    pub paired: Option<[u8; 16]>,
    /// Names and contents.
    pub files: Vec<(String, Vec<u8>)>,
    /// Hangs up, once, after this much of a file.
    pub cut: Option<usize>,
    /// How often a session was closed as it should be.
    pub goodbyes: usize,
}

pub struct Fake {
    pub address: SocketAddr,
    pub state: Arc<Mutex<State>>,
}

impl Fake {
    /// Runs until the program ends.
    pub fn start(state: State) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let address = listener.local_addr().expect("an address");
        let state = Arc::new(Mutex::new(state));
        let shared = state.clone();
        std::thread::spawn(move || {
            loop {
                // Like the camera, it serves one device at a time, and does not mind a lost one.
                let _ = serve(&listener, &shared);
            }
        });
        Self { address, state }
    }
}

fn text(data: &mut Vec<u8>, text: &str) {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    data.push(units.len() as u8);
    data.extend(units.into_iter().flat_map(u16::to_le_bytes));
}

fn list(values: impl ExactSizeIterator<Item = u32>) -> Vec<u8> {
    let count = values.len() as u32;
    [count]
        .into_iter()
        .chain(values)
        .flat_map(u32::to_le_bytes)
        .collect()
}

fn device() -> Vec<u8> {
    let mut data = vec![0; 8];
    text(&mut data, "");
    data.extend([0; 2]);
    data.extend(1u32.to_le_bytes());
    data.extend(op::GET_DEVICE_INFO.to_le_bytes());
    data.extend([0; 16]);
    for part in ["Nikon Corporation", "Fake ZR", "V1.00", "0000000"] {
        text(&mut data, part);
    }
    data
}

fn info(name: &str, length: usize) -> Vec<u8> {
    let mut data = CARD.to_le_bytes().to_vec();
    data.extend(0x3801u16.to_le_bytes());
    data.extend([0; 2]);
    data.extend((length as u32).to_le_bytes());
    data.extend([0; 14]);
    data.extend([6048u32, 4032].into_iter().flat_map(u32::to_le_bytes));
    data.extend([0; 18]);
    text(&mut data, name);
    text(&mut data, "20270102T153000");
    text(&mut data, "");
    text(&mut data, "");
    data
}

fn serve(listener: &TcpListener, state: &Mutex<State>) -> Result<()> {
    let (mut commands, _) = listener.accept()?;
    let (id, _) = greeting(&receive(&mut commands)?.1)?;
    let paired = state.lock().expect("the state").paired;
    let phones = state.lock().expect("the state").menu == Menu::Phone;
    if paired.is_some_and(|paired| paired != id) || (phones && id != PHONE) {
        return send(&mut commands, packet::INIT_FAIL, &1u32.to_le_bytes());
    }
    let mut hello = 7u32.to_le_bytes().to_vec();
    hello.extend([0xCA; 16]);
    hello.extend("ZR\0".encode_utf16().flat_map(u16::to_le_bytes));
    send(&mut commands, packet::INIT_COMMAND_ACK, &hello)?;
    let (mut events, _) = listener.accept()?;
    receive(&mut events)?;
    send(&mut events, packet::INIT_EVENT_ACK, &[])?;
    send(&mut events, packet::PROBE, &[])?;

    let mut pairing = false;
    loop {
        let (_, request) = receive(&mut commands)?;
        let word = |at: usize| {
            let bytes = request.get(at..at + 4);
            bytes.map_or(0, |b| u32::from_le_bytes(b.try_into().expect("four bytes")))
        };
        let operation = word(4) as u16;
        let number = word(6);
        let [first, second, high, length] = [10, 14, 18, 22].map(word);
        let mut state = state.lock().expect("the state");
        let file = (first as usize)
            .checked_sub(1)
            .and_then(|at| state.files.get(at));
        let ready = state.paired == Some(id);
        let answer = match operation {
            op::OPEN_SESSION => Ok(Vec::new()),
            op::CLOSE_SESSION => {
                state.goodbyes += 1;
                Ok(Vec::new())
            }
            op::GET_DEVICE_INFO => Ok(device()),
            op::PAIRING_MODE if state.menu == Menu::Phone => {
                pairing = first == 9;
                Ok(Vec::new())
            }
            op::GET_PAIRING_CODE if state.menu == Menu::Computer || pairing => {
                let mut data = (CODE.len() as u32).to_le_bytes().to_vec();
                data.extend(CODE.bytes().map(|digit| digit - b'0'));
                Ok(data)
            }
            op::CONFIRM_PAIRING => {
                state.paired = Some(id);
                Ok(Vec::new())
            }
            _ if !ready => Err(response::ACCESS_DENIED),
            op::GET_CARD_IDS => Ok(list([EMPTY_SLOT, CARD].into_iter())),
            op::GET_OBJECT_HANDLES if first == EMPTY_SLOT => Err(response::NO_CARD),
            op::GET_OBJECT_HANDLES => Ok(list(
                (1..=state.files.len() as u32)
                    .collect::<Vec<_>>()
                    .into_iter(),
            )),
            op::GET_OBJECT_INFO => {
                let info = file.map(|(name, file)| info(name, file.len()));
                info.ok_or(response::BAD_HANDLE)
            }
            op::GET_THUMB => file.map(|_| vec![0xFF, 0xD8]).ok_or(response::BAD_HANDLE),
            op::GET_OBJECT => file
                .map(|(_, file)| file.clone())
                .ok_or(response::BAD_HANDLE),
            op::GET_LENGTH => {
                let length = file.map(|(_, file)| (file.len() as u64).to_le_bytes().to_vec());
                length.ok_or(response::BAD_HANDLE)
            }
            op::GET_PART => file
                .map(|(_, file)| {
                    let from = u64::from(second) | u64::from(high) << 32;
                    let from = (from as usize).min(file.len());
                    let to = (from + length as usize).min(file.len());
                    file[from..to].to_vec()
                })
                .ok_or(response::BAD_HANDLE),
            _ => Err(response::NOT_SUPPORTED),
        };
        let reads = [op::GET_OBJECT, op::GET_PART].contains(&operation);
        let cut = if reads { state.cut.take() } else { None };
        let menu = state.menu;
        drop(state);
        let code = match answer {
            Ok(data) => {
                if !data.is_empty() {
                    data_phase(&mut commands, number, &data, cut)?;
                }
                if cut.is_some() {
                    return Ok(());
                }
                response::OK
            }
            Err(code) => code,
        };
        let mut reply = code.to_le_bytes().to_vec();
        reply.extend(number.to_le_bytes());
        send(&mut commands, packet::RESPONSE, &reply)?;
        if operation == op::CONFIRM_PAIRING && menu == Menu::Computer {
            // The camera starts its Wi-Fi again.
            return send(&mut events, packet::EVENT, &[0x08, 0x40, 0, 0, 0, 0]);
        }
        if operation == op::CLOSE_SESSION {
            return Ok(());
        }
    }
}

fn data_phase(stream: &mut TcpStream, number: u32, data: &[u8], cut: Option<usize>) -> Result<()> {
    let number = number.to_le_bytes();
    let mut start = number.to_vec();
    start.extend((data.len() as u64).to_le_bytes());
    send(stream, packet::START_DATA, &start)?;
    let (data, whole) = match cut {
        Some(cut) => (&data[..cut.min(data.len())], false),
        None => (data, true),
    };
    let mut pieces = data.chunks(60_000).peekable();
    while let Some(piece) = pieces.next() {
        let last = whole && pieces.peek().is_none();
        let kind = if last { packet::END_DATA } else { packet::DATA };
        send(stream, kind, &[&number, piece].concat())?;
    }
    Ok(())
}
