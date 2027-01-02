//! Everything that a camera and this may say to each other, with a fake one.

use grainlegit_camera::fake::{CODE, Fake, Menu, State};
use grainlegit_camera::{ANY, Camera, Error, Identity, Kind, PHONE, safe_name};
use std::io;

fn identity(id: u8) -> Identity {
    Identity {
        id: [id; 16],
        name: "Grainlegit".into(),
    }
}

/// Bytes that are different everywhere.
fn photo(length: usize) -> Vec<u8> {
    let mut value = 1u32;
    let next = || {
        value = value.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (value >> 24) as u8
    };
    std::iter::repeat_with(next).take(length).collect()
}

/// A camera that is paired with 1.
fn paired(files: Vec<(String, Vec<u8>)>) -> Fake {
    Fake::start(State {
        paired: Some([1; 16]),
        files,
        ..State::default()
    })
}

fn pair(menu: Menu, identity: &Identity) {
    let fake = Fake::start(State {
        menu,
        files: vec![("DSC_0001.JPG".into(), photo(10))],
        ..State::default()
    });
    let mut camera = Camera::connect(fake.address, identity).unwrap();
    let pairing = camera.start_pairing(menu == Menu::Phone).unwrap();
    assert_eq!(pairing.code, CODE);
    camera.finish_pairing(&pairing).unwrap();

    let mut camera = Camera::connect(fake.address, identity).unwrap();
    // The other slot is empty.
    assert_eq!(camera.cards().unwrap().len(), 2);
    assert_eq!(camera.all_handles(ANY).unwrap(), [1]);
}

#[test]
fn pairs_in_the_menu_for_computers() {
    pair(Menu::Computer, &identity(1));
}

#[test]
fn pairs_in_the_menu_for_phones() {
    let phone = Identity {
        id: PHONE,
        name: "Grainlegit".into(),
    };
    pair(Menu::Phone, &phone);
}

#[test]
fn another_device_is_refused() {
    let fake = paired(Vec::new());
    let camera = Camera::connect(fake.address, &identity(2));
    assert!(matches!(camera, Err(Error::Refused(1))));
}

#[test]
fn a_photo_arrives_whole() {
    let file = photo(700_001);
    let fake = paired(vec![("DSC_0001.JPG".into(), file.clone())]);
    let mut camera = Camera::connect(fake.address, &identity(1)).unwrap();
    assert_eq!(camera.device().unwrap().model, "Fake ZR");
    let info = camera.info(1).unwrap();
    assert_eq!((info.kind, info.length), (Kind::Jpeg, Some(700_001)));
    assert_eq!(info.size, [6048, 4032]);
    assert_eq!(camera.length(1).unwrap(), 700_001);
    assert_eq!(
        (&*info.name, &*info.taken),
        ("DSC_0001.JPG", "20270102T153000")
    );

    let mut whole = Vec::new();
    let mut add = |piece: &[u8]| {
        whole.extend_from_slice(piece);
        Ok(())
    };
    camera.read_all(1, &mut add).unwrap();
    assert!(whole == file);

    let mut parts = Vec::new();
    while parts.len() < file.len() {
        let from = parts.len() as u64;
        let mut add = |piece: &[u8]| {
            parts.extend_from_slice(piece);
            Ok(())
        };
        camera.read(1, from, 300_000, &mut add).unwrap();
    }
    assert!(parts == file);
}

#[test]
fn a_cut_download_goes_on() {
    let file = photo(500_000);
    let fake = paired(vec![("DSC_0001.JPG".into(), file.clone())]);
    fake.state.lock().unwrap().cut = Some(200_000);
    let mut got = Vec::new();
    let mut camera = Camera::connect(fake.address, &identity(1)).unwrap();
    let mut add = |piece: &[u8]| {
        got.extend_from_slice(piece);
        Ok(())
    };
    let result = camera.read(1, 0, 500_000, &mut add);
    assert!(matches!(result, Err(Error::Lost(_))));
    assert!(!got.is_empty() && got.len() < file.len());

    let mut camera = Camera::connect(fake.address, &identity(1)).unwrap();
    let from = got.len() as u64;
    let mut add = |piece: &[u8]| {
        got.extend_from_slice(piece);
        Ok(())
    };
    camera.read(1, from, 500_000, &mut add).unwrap();
    assert!(got == file);
}

#[test]
fn errors_leave_the_connection_usable() {
    let fake = paired(vec![("DSC_0001.JPG".into(), photo(500_000))]);
    let mut camera = Camera::connect(fake.address, &identity(1)).unwrap();
    let full = camera.read_all(1, &mut |_| Err(io::Error::other("full")));
    assert!(matches!(full, Err(Error::Write(_))));
    assert!(matches!(camera.info(9), Err(Error::Response { .. })));
    assert_eq!(camera.thumb(1).unwrap(), [0xFF, 0xD8]);
}

#[test]
fn a_session_is_closed() {
    let fake = paired(Vec::new());
    drop(Camera::connect(fake.address, &identity(1)).unwrap());
    assert_eq!(fake.state.lock().unwrap().goodbyes, 1);
}

#[test]
fn only_plain_names_are_safe() {
    assert_eq!(safe_name("DSC_0001.JPG"), Some("DSC_0001.JPG"));
    for name in ["", ".hidden", "../up.jpg", "a/b.jpg", "a\\b.jpg", "a\n.jpg"] {
        assert_eq!(safe_name(name), None);
    }
}
