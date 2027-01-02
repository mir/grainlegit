//! What a camera and a phone say to each other over Bluetooth LE, without the radio itself.
//!
//! The camera tells the name and password of its own Wi-Fi, and starts it. What is known comes from
//! Tagalong, furble and birdcam, for other cameras.

use crate::{Error, Result};
use blowfish::Blowfish;
use blowfish::cipher::{Block, BlockDecrypt as _, BlockEncrypt as _, KeyInit as _};

/// The service, whose characteristics have the same end.
pub const SERVICE: &str = "0000de00-3dd4-4255-8d62-6dc7b9bd5561";

/// The characteristics, by what their names have in place of `de00`.
pub mod characteristic {
    /// The two sides prove to each other that they know the protocol.
    pub const GREETING: u16 = 0x2000;
    /// How the camera calls this device, in 32 bytes.
    pub const NAME: u16 = 0x2002;
    /// What the camera is called.
    pub const CAMERA: u16 = 0x2003;
    /// The name and password of the camera's Wi-Fi.
    pub const WIFI: u16 = 0x2004;
    /// Starts connections, such as [super::START_WIFI].
    pub const CONNECT: u16 = 0x2005;
    /// Two bytes. The camera asks for something while the last four bits are 1, until they are
    /// cleared.
    pub const CONTROL: u16 = 0x2008;
}

/// What to write to [characteristic::CONNECT] so that the camera starts its Wi-Fi.
pub const START_WIFI: [u8; 1] = [1];

type Eight = [u8; 8];

const KEY: Eight = [0xFF, 0xFF, 0xAA, 0x55, 0x11, 0x22, 0x33, 0x00];
/// The camera chooses one of these.
const SALTS: [u64; 8] = [
    0x7040_66E4_0433_D552,
    0xED4B_8FAC_15F7_E47B,
    0x2447_1F11_8B5E_A1FC,
    0x0596_0C31_2B8C_7F41,
    0xFDA5_88C1_EBA8_B1F3,
    0x9916_6056_1BD3_D550,
    0xCD32_687F_A9E2_8A30,
    0x2A8F_E834_DEC7_EBF4,
];

fn cipher(key: &Eight) -> Blowfish {
    Blowfish::new_from_slice(key).expect("a key of eight bytes")
}

/// Chains blocks, and returns the last.
fn digest(blocks: [Eight; 3]) -> Eight {
    let cipher = cipher(&KEY);
    let mut state = [1, 2, 3, 4, 5, 6, 7, 8];
    for block in blocks {
        for (state, byte) in state.iter_mut().zip(block) {
            *state ^= byte;
        }
        cipher.encrypt_block(Block::<Blowfish>::from_mut_slice(&mut state));
    }
    state
}

/// A camera's own Wi-Fi.
#[derive(Clone, PartialEq)]
pub struct Wifi {
    pub name: String,
    pub password: String,
}

/// This device, as it greets the camera.
pub struct Greeting {
    /// What a camera remembers this device by.
    id: Eight,
    nonce: Eight,
}

impl Greeting {
    /// The nonce has to be random, and another one each time.
    pub fn new(id: Eight, nonce: Eight) -> Self {
        Self { id, nonce }
    }

    /// What to write first.
    pub fn first(&self) -> Vec<u8> {
        [&[1][..], &self.nonce, &self.id].concat()
    }

    /// What to write after the first answer. Fails if that is not from a camera.
    pub fn second(&self, answer: &[u8]) -> Result<(Vec<u8>, Greeted)> {
        let [2, rest @ ..] = answer else {
            return Err(Error::Nonsense("another answer to the greeting"));
        };
        let (Some(theirs), Some(proof)) = (eight(rest, 0), eight(rest, 8)) else {
            return Err(Error::Nonsense("a short answer to the greeting"));
        };
        let salt = SALTS
            .iter()
            .position(|salt| digest([salt.to_be_bytes(), theirs, self.nonce]) == proof)
            .ok_or(Error::Nonsense("a proof that is wrong"))?;
        let ours = digest([SALTS[salt].to_be_bytes(), self.nonce, theirs]);
        let message = [&[3][..], &self.nonce, &ours].concat();
        let mut secret = [0; 8];
        secret[..4].copy_from_slice(&theirs[..4]);
        secret[0] = salt as u8;
        secret[4..].copy_from_slice(&self.nonce[..4]);
        let greeted = Greeted {
            id: self.id,
            secret,
        };
        Ok((message, greeted))
    }
}

/// The camera knows that this speaks its language, but has not accepted this device yet.
pub struct Greeted {
    id: Eight,
    secret: Eight,
}

impl Greeted {
    /// Takes the last answer.
    pub fn accept(self, answer: &[u8]) -> Result<Session> {
        match (answer.first(), eight(answer, 9)) {
            (Some(4), Some(theirs)) => Ok(Session {
                key: digest([theirs, self.id, self.secret]),
            }),
            _ => Err(Error::Nonsense("no acceptance of the greeting")),
        }
    }
}

/// Reads what the camera encrypts for this connection.
pub struct Session {
    key: Eight,
}

impl Session {
    fn decrypt(&self, data: &[u8]) -> String {
        let cipher = cipher(&self.key);
        let mut before = [0; 8];
        let mut plain = Vec::with_capacity(data.len());
        for block in data.chunks_exact(8) {
            let block: Eight = block.try_into().expect("eight bytes");
            let mut open = block;
            cipher.decrypt_block(Block::<Blowfish>::from_mut_slice(&mut open));
            plain.extend(open.iter().zip(before).map(|(a, b)| a ^ b));
            before = block;
        }
        let end = plain.iter().position(|byte| *byte == 0);
        String::from_utf8_lossy(&plain[..end.unwrap_or(plain.len())]).into_owned()
    }

    /// Reads [characteristic::WIFI].
    pub fn wifi(&self, data: &[u8]) -> Result<Wifi> {
        let (Some(name), Some(password)) = (data.get(1..33), data.get(33..97)) else {
            return Err(Error::Nonsense("too little about its Wi-Fi"));
        };
        let wifi = Wifi {
            name: self.decrypt(name),
            password: self.decrypt(password),
        };
        let printable = |text: &str| text.bytes().all(|byte| (b' '..=b'~').contains(&byte));
        if wifi.name.is_empty() || !printable(&wifi.name) || !printable(&wifi.password) {
            return Err(Error::Nonsense("a Wi-Fi that cannot be read"));
        }
        Ok(wifi)
    }
}

fn eight(bytes: &[u8], at: usize) -> Option<Eight> {
    bytes.get(at..at + 8)?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes<const N: usize>(hex: &str) -> [u8; N] {
        std::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
    }

    /// Three sessions of Tagalong with a D780: two nonces and two proofs.
    #[test]
    fn proofs_match_those_of_a_camera() {
        for [ours, theirs, proof, expected] in [
            [
                "4643c23f177fa3a8",
                "38d2a0620445904e",
                "a41f81fd66e88831",
                "dfc233e6b94161b1",
            ],
            [
                "3106c85c6c8914f8",
                "5d4397242d935336",
                "310d3017fd68c98a",
                "e112d3663418610a",
            ],
            [
                "1ecadd8501eb4b28",
                "0ea1018412592306",
                "718b0cfa624eef6f",
                "e23a35884bf18e4c",
            ],
        ] {
            let answer = [&[2][..], &bytes::<8>(theirs), &bytes::<8>(proof)].concat();
            let greeting = Greeting::new([0; 8], bytes(ours));
            let (message, _) = greeting.second(&answer).unwrap();
            assert_eq!(message[9..], bytes::<8>(expected));
        }
    }

    /// Also from Tagalong, with a made-up Wi-Fi.
    #[test]
    fn a_recorded_wifi_can_be_read() {
        let greeted = Greeted {
            id: bytes("0011223344556677"),
            secret: bytes("05b2b3b4a1a2a3a4"),
        };
        let last = [&[4; 9][..], &bytes::<8>("2d39373738363000")].concat();
        let data: [u8; 101] = bytes(concat!(
            "034b5f8fbf34dcf70b478bac8b262e9ab125abb8b459903472d05a07836e861b",
            "58172b286764b03ff0ea84094281f8540d19718cac9635a1e714cc9ee03c3048",
            "a2030d432fc7ab9f34da8547b16d8d31b1c82f26f1d53a1f8d4af4065368c525",
            "0f00000000"
        ));
        let wifi = greeted.accept(&last).unwrap().wifi(&data).unwrap();
        assert_eq!(wifi.name, "EXAMPLE_0000000_Camera");
        assert_eq!(wifi.password, "EXAMPLEPSK");
    }

    /// What a camera does, the other way around.
    #[test]
    fn a_camera_that_proves_itself_tells_its_wifi() {
        let (id, ours, theirs, last) = ([7; 8], [1, 2, 3, 4, 5, 6, 7, 8], [9; 8], [5; 8]);
        let greeting = Greeting::new(id, ours);
        assert_eq!(greeting.first()[..9], [1, 1, 2, 3, 4, 5, 6, 7, 8]);
        let proof = digest([SALTS[3].to_be_bytes(), theirs, ours]);
        let answer = [&[2][..], &theirs, &proof].concat();
        let (message, greeted) = greeting.second(&answer).unwrap();
        assert_eq!(message[9..], digest([SALTS[3].to_be_bytes(), ours, theirs]));
        let session = greeted
            .accept(&[&[4][..], &[0; 8], &last].concat())
            .unwrap();

        let encrypt = |text: &str, length: usize| {
            let mut data = text.as_bytes().to_vec();
            data.resize(length, 0);
            let mut before = [0; 8];
            for block in data.chunks_exact_mut(8) {
                block.iter_mut().zip(before).for_each(|(a, b)| *a ^= b);
                cipher(&session.key).encrypt_block(Block::<Blowfish>::from_mut_slice(block));
                before = (&*block).try_into().unwrap();
            }
            data
        };
        let data = [
            &[0][..],
            &encrypt("ZR_1", 32),
            &encrypt("secret 99", 64),
            &[3],
        ]
        .concat();
        let wifi = session.wifi(&data).unwrap();
        assert_eq!((&*wifi.name, &*wifi.password), ("ZR_1", "secret 99"));
        assert!(session.wifi(&[1; 98]).is_err());
        assert!(greeting.second(&[2; 17]).is_err());
    }
}
