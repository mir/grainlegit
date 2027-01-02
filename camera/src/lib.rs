//! Gets photos from a Nikon camera over its Wi-Fi. Knows nothing of Android or the app.
//!
//! The camera speaks PTP/IP (CIPA DC-005), with pairing of Nikon's own. What is known about that
//! comes from libgphoto2's issue 1314 and from the notes of OpenZCine and Z50II-Connect.

pub mod bluetooth;
mod client;
mod data;
pub mod fake;
mod find;
mod packet;

pub use client::{ANY, Camera, Identity, JPEG, PHONE, Pairing};
pub use data::{DeviceInfo, Kind, ObjectInfo, safe_name};
pub use find::{Found, addresses, find};

use std::fmt;
use std::io;

/// Where cameras listen.
pub const PORT: u16 = 15740;

/// Codes of operations.
pub mod operation {
    pub const GET_DEVICE_INFO: u16 = 0x1001;
    pub const OPEN_SESSION: u16 = 0x1002;
    pub const CLOSE_SESSION: u16 = 0x1003;
    pub const GET_STORAGE_IDS: u16 = 0x1004;
    pub const GET_STORAGE_INFO: u16 = 0x1005;
    pub const GET_OBJECT_HANDLES: u16 = 0x1007;
    pub const GET_OBJECT_INFO: u16 = 0x1008;
    pub const GET_OBJECT: u16 = 0x1009;
    pub const GET_THUMB: u16 = 0x100A;
    /// The rest are Nikon's.
    pub const GET_LARGE_THUMB: u16 = 0x90C4;
    /// Only the cards that are there. The standard one also names empty slots.
    pub const GET_CARD_IDS: u16 = 0x9209;
    pub const GET_LENGTH: u16 = 0x9421;
    /// The standard one has no room for 4 GiB, and is denied while the camera's connection type is
    /// Picture transfer.
    pub const GET_PART: u16 = 0x9431;
    pub const CONFIRM_PAIRING: u16 = 0x935A;
    pub const APPLICATION_MODE: u16 = 0x9435;
    pub const PAIRING_MODE: u16 = 0x9439;
    pub const GET_PAIRING_CODE: u16 = 0x952B;
}

/// Codes of responses.
pub mod response {
    pub const OK: u16 = 0x2001;
    pub const NOT_SUPPORTED: u16 = 0x2005;
    pub const BAD_HANDLE: u16 = 0x2009;
    pub const ACCESS_DENIED: u16 = 0x200F;
    /// Such as for an empty slot.
    pub const NO_CARD: u16 = 0x2013;
    pub const SESSION_ALREADY_OPEN: u16 = 0x201E;
}

#[derive(Debug)]
pub enum Error {
    /// The connection failed, and cannot be used any more.
    Lost(io::Error),
    /// The camera does not want this phone or computer. With reason 1 it is paired with another, or
    /// in its menu for phones and wants [PHONE].
    Refused(u32),
    /// The camera answered an operation with something other than OK.
    Response { operation: u16, code: u16 },
    /// The camera sent something that makes no sense.
    Nonsense(&'static str),
    /// Nobody confirmed the pairing on the camera in time.
    Unconfirmed,
    /// What came from the camera could not be written.
    Write(io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Lost(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Lost(error) => write!(f, "The connection to the camera failed: {error}"),
            Self::Refused(1) => write!(f, "The camera is paired with another device"),
            Self::Refused(reason) => write!(f, "The camera refused to connect: reason {reason}"),
            Self::Response { operation, code } => {
                write!(f, "The camera answered {operation:#06x} with {code:#06x}")
            }
            Self::Nonsense(what) => write!(f, "The camera sent {what}"),
            Self::Unconfirmed => write!(f, "The pairing was not confirmed on the camera"),
            Self::Write(error) => write!(f, "Could not save the photo: {error}"),
        }
    }
}

impl std::error::Error for Error {}
