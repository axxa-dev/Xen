//! What was sent once keeps its bytes, and what cannot be used is refused where it is read.
use std::path::Path;
use xen::{
    Act, Around, Cursor, Did, GesturePhase, KeyCode, Modifiers, NamedKey, OwnedKey, Pointer,
    PointerButton, Rect, ResizeEdge, WindowCommand, WindowLevel,
};
use xen_lend::{
    Bound, Digest, Limits, Name, Offer,
    wire::{
        About, Answer, Error, OLDEST, Picture, Reason, ToBorrower, ToLender, VERSION, Whom, agree,
        clean,
    },
};

const DIGEST: Digest = Digest([7; 32]);

/// Two paths, and what a message has of them. One without a drive is none on Windows.
#[cfg(not(windows))]
macro_rules! a {
    () => {
        "/a"
    };
    (bytes) => {
        "02000000 2f61"
    };
}
#[cfg(windows)]
macro_rules! a {
    () => {
        "C:/a"
    };
    (bytes) => {
        "04000000 433a2f61"
    };
}
#[cfg(not(windows))]
macro_rules! b {
    () => {
        "/b"
    };
    (bytes) => {
        "02000000 2f62"
    };
}
#[cfg(windows)]
macro_rules! b {
    () => {
        "C:/b"
    };
    (bytes) => {
        "04000000 433a2f62"
    };
}

/// Every limit as a Hello says it with the value it came into the messages with: how many, and the number and the value
/// of each. They are also what somebody means who does not name them, and that is part of the format. If this does not
/// fit any more, two applications of different days take each other for something else: another `Limits::default` changes
/// nothing here.
macro_rules! first {
    () => {
        "1a 01 0000000200000000 02 0001000000000000 03 0001000000000000 04 0004000000000000 05 0010000000000000 \
         06 0001000000000000 07 0010000000000000 08 0000400000000000 09 0000020000000000 0a 0000100000000000 \
         0b 0c00000000000000 0c 0010000000000000 0D 0010000000000000 0e 0000040000000000 0f 0040000000000000 \
         10 0000400000000000 11 0000000100000000 12 0008000000000000 13 0000080000000000 14 0080000000000000 \
         15 0000000400000000 16 00ca9a3b00000000 17 1027000000000000 18 0000400000000000 19 a000000000000000 \
         1a 4000000000000000"
    };
}
/// The same ones.
fn first() -> Limits {
    Limits {
        message: 33_554_432,
        faces: 256,
        name: 256,
        label: 1024,
        path: 4096,
        files: 256,
        text: 4096,
        paste: 4_194_304,
        pieces: 131_072,
        letters: 1_048_576,
        groups: 12,
        stops: 4096,
        bodies: 4096,
        runs: 262_144,
        regions: 16_384,
        picture: 4_194_304,
        pictures: 16_777_216,
        images: 2048,
        shared: 524_288,
        side: 32_768.,
        area: 67_108_864.,
        far: 1e9,
        stretch: 1e4,
        masks: 4_194_304,
        cover: 160,
        offers: 64,
    }
}

/// Bytes as they are written here: two digits each, spaces where they help, `d` for the digest above.
fn bytes(hex: &str) -> Vec<u8> {
    let hex = hex.replace('d', &"07".repeat(32)).replace(' ', "");
    let pairs = hex.as_bytes().chunks(2);
    pairs
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn to_lender() -> Vec<(&'static str, ToLender<'static>)> {
    let ask = |about| ToLender::Ask {
        view: "term",
        about,
    };
    let did = |did| ToLender::Did {
        number: 9,
        act: Act { frame: 0x102, did },
    };
    let key = |key, text: Option<&str>, code, repeat, pressed| {
        did(Did::Key {
            key,
            text: text.map(str::to_owned),
            code,
            repeat,
            pressed,
        })
    };
    let files = vec![Path::new(a!()), Path::new(b!())];
    let (point, mouse) = ((1., -2.), Pointer::Mouse);
    let button = |pointer, button| {
        did(Did::Button {
            pointer,
            button,
            pressed: true,
            point,
        })
    };
    vec![
        (
            concat!("01 0100 0300 01000000 d ", first!(), " 0000"),
            ToLender::Hello {
                from: 1,
                to: 3,
                faces: vec![DIGEST],
                limits: first(),
            },
        ),
        ("02 04000000 7465726D 01", ask(About::Nothing)),
        (
            concat!("02 04000000 7465726D 02 ", a!(bytes)),
            ask(About::Folder(Path::new(a!()))),
        ),
        (
            concat!(
                "02 04000000 7465726D 03 02000000 ",
                a!(bytes),
                " ",
                b!(bytes)
            ),
            ask(About::Files(files)),
        ),
        (
            "02 04000000 7465726D 04 02000000 c3a9",
            ask(About::Text("é")),
        ),
        (
            "03 00004844 00201644 0000c03f 01",
            ToLender::Look {
                size: (800., 600.5),
                scale: 1.5,
                seen: true,
            },
        ),
        ("04 07000000", ToLender::Want { have: 7 }),
        (
            "05 09000000 0201000000000000 01 01",
            did(Did::Focused(true)),
        ),
        (
            "05 09000000 0201000000000000 02 05",
            did(Did::Modifiers(Modifiers::SHIFT | Modifiers::ALT)),
        ),
        (
            "05 09000000 0201000000000000 02 0a",
            did(Did::Modifiers(Modifiers::CONTROL | Modifiers::META)),
        ),
        (
            "05 09000000 0201000000000000 03 01 0000803f 000000c0",
            did(Did::Moved {
                pointer: mouse,
                point,
            }),
        ),
        (
            "05 09000000 0201000000000000 03 02 0300000000000000 0000803f 000000c0",
            did(Did::Moved {
                pointer: Pointer::Touch(3),
                point,
            }),
        ),
        (
            "05 09000000 0201000000000000 04 03",
            did(Did::Left {
                pointer: Pointer::Pen,
            }),
        ),
        (
            "05 09000000 0201000000000000 05 01 01 01 0000803f 000000c0",
            button(mouse, PointerButton::Primary),
        ),
        (
            "05 09000000 0201000000000000 05 01 02 01 0000803f 000000c0",
            button(mouse, PointerButton::Secondary),
        ),
        (
            "05 09000000 0201000000000000 05 01 03 01 0000803f 000000c0",
            button(mouse, PointerButton::Middle),
        ),
        (
            "05 09000000 0201000000000000 05 01 04 01 0000803f 000000c0",
            button(mouse, PointerButton::Back),
        ),
        (
            "05 09000000 0201000000000000 05 03 05 01 0000803f 000000c0",
            button(Pointer::Pen, PointerButton::Forward),
        ),
        (
            "05 09000000 0201000000000000 05 01 06 2c01 01 0000803f 000000c0",
            button(mouse, PointerButton::Other(300)),
        ),
        (
            "05 09000000 0201000000000000 06 0000803f 000000c0 00000000 000040c0 00",
            did(Did::Wheel {
                point,
                delta: (0., -3.),
                precise: false,
            }),
        ),
        (
            "05 09000000 0201000000000000 07 0000803e 01",
            did(Did::Pinched(0.25, GesturePhase::Start)),
        ),
        (
            "05 09000000 0201000000000000 07 0000803e 02",
            did(Did::Pinched(0.25, GesturePhase::Update)),
        ),
        (
            "05 09000000 0201000000000000 08 000000bf 03",
            did(Did::Turned(-0.5, GesturePhase::End)),
        ),
        (
            "05 09000000 0201000000000000 08 000000bf 04",
            did(Did::Turned(-0.5, GesturePhase::Cancel)),
        ),
        // A name and a place have the numbers that `wire/keys.rs` gave them.
        (
            "05 09000000 0201000000000000 09 01 0100 01 01000000 0a 1400 00 01",
            key(
                OwnedKey::Named(NamedKey::Alt),
                Some("\n"),
                Some(KeyCode::KeyA),
                false,
                true,
            ),
        ),
        (
            "05 09000000 0201000000000000 09 02 02000000 c3a4 00 0000 01 01",
            key(OwnedKey::Character("ä".into()), None, None, true, true),
        ),
        (
            "05 09000000 0201000000000000 09 03 00 0000 00 00",
            key(OwnedKey::Dead(None), None, None, false, false),
        ),
        (
            "05 09000000 0201000000000000 09 04 b4000000 00 0000 00 01",
            key(OwnedKey::Dead(Some('´')), None, None, false, true),
        ),
        (
            "05 09000000 0201000000000000 09 05 01 00000000 0000 00 01",
            key(OwnedKey::Unidentified, Some(""), None, false, true),
        ),
        (
            "05 09000000 0201000000000000 0a 03000000 e3818b",
            did(Did::Composing("か".into())),
        ),
        (
            "05 09000000 0201000000000000 0b 00000000",
            did(Did::Composed(String::new())),
        ),
        (
            "05 09000000 0201000000000000 0c 01 0000803f 000000c0",
            did(Did::FilesHeld(Some(point))),
        ),
        (
            "05 09000000 0201000000000000 0c 00",
            did(Did::FilesHeld(None)),
        ),
        (
            concat!(
                "05 09000000 0201000000000000 0D 02000000 ",
                a!(bytes),
                " ",
                b!(bytes),
                " 0000803f 000000c0"
            ),
            did(Did::FilesDropped {
                paths: vec![a!().into(), b!().into()],
                point,
            }),
        ),
        (
            "05 09000000 0201000000000000 0e 02000000 6869",
            did(Did::Pasted {
                text: "hi".into(),
                asked: None,
            }),
        ),
        ("07 01", ToLender::End(Reason::Done)),
        ("07 02", ToLender::End(Reason::Gone)),
        ("07 03", ToLender::End(Reason::Withdrawn)),
        ("07 04", ToLender::End(Reason::Quit)),
        ("07 05", ToLender::End(Reason::Version)),
        ("07 06", ToLender::End(Reason::Broken)),
        ("07 07", ToLender::End(Reason::TooMuch)),
        ("07 08", ToLender::End(Reason::Silent)),
        ("08 00", ToLender::Around(None)),
        (
            "08 01 56341200 ffffff00 01000000",
            ToLender::Around(Some(Around {
                ground: 0x12_3456,
                ink: 0xff_ffff,
                accent: 1,
            })),
        ),
        ("09 01", ToLender::Turn(About::Nothing)),
        (
            concat!("09 02 ", a!(bytes)),
            ToLender::Turn(About::Folder(Path::new(a!()))),
        ),
        ("0a 02000000 6869", ToLender::Front("hi")),
        ("0a 00000000", ToLender::Front("")),
        ("0b 02000000 6869", ToLender::Pasted("hi")),
        ("0b 00000000", ToLender::Pasted("")),
    ]
}

fn to_borrower() -> Vec<(&'static str, ToBorrower<'static>)> {
    let picture = |caret, cursor| {
        ToBorrower::Picture(Picture {
            number: 5,
            base: 4,
            answered: 3,
            size: (10., 20.),
            zoom: 1.5,
            scale: 2.,
            caret,
            cursor,
            operations: &[1, 2, 3],
            count: 6,
            sum: 0x0807_0605_0403_0201,
        })
    };
    let board = Offer::new("board")
        .titled(Name::new("Bé").unwrap())
        .about_a_folder()
        .about_a_text();
    let shell = Offer::new("sh").about_files().runs_commands();
    let edge = |edge| ToBorrower::Asks(WindowCommand::Resize(edge));
    vec![
        (
            concat!("41 0200 01000000 d ", first!(), " 0000"),
            ToBorrower::Hello {
                version: 2,
                faces: vec![DIGEST],
                limits: first(),
            },
        ),
        ("42 01", ToBorrower::Answer(Answer::Asking)),
        (
            "42 02 01 00",
            ToBorrower::Answer(Answer::Granted {
                may_use: true,
                may_paste: false,
            }),
        ),
        ("42 03", ToBorrower::Answer(Answer::Refused)),
        ("42 04", ToBorrower::Answer(Answer::Unknown)),
        (
            "43 05000000 04000000 03000000 00002041 0000a041 0000c03f 00000040 00 01 \
             03000000 010203 06000000 0102030405060708",
            picture(None, Cursor::Default),
        ),
        (
            "43 05000000 04000000 03000000 00002041 0000a041 0000c03f 00000040 \
             01 0000803f 000000c0 00000000 0000a041 01 \
             03000000 010203 06000000 0102030405060708",
            picture(Some(Rect::new(1., -2., 0., 20.)), Cursor::Default),
        ),
        (
            "44 02000000 03000000 0102030405060708",
            ToBorrower::Same {
                number: 2,
                answered: 3,
                sum: 0x0807_0605_0403_0201,
            },
        ),
        (
            "45 d 02000000 01000000 01 0102030405060708",
            ToBorrower::Image {
                digest: DIGEST,
                width: 2,
                height: 1,
                multiplied: true,
                pixels: &[1, 2, 3, 4, 5, 6, 7, 8],
            },
        ),
        ("46 d", ToBorrower::Forget(DIGEST)),
        ("47 01", ToBorrower::Covered(true)),
        ("48 02000000 0a09", ToBorrower::Copied("\n\t")),
        ("49 02000000 c3a9", ToBorrower::Title("é")),
        (
            "4a 00 01",
            ToBorrower::Rights {
                may_use: false,
                may_paste: true,
            },
        ),
        ("4b 01", ToBorrower::End(Reason::Done)),
        ("4b 08", ToBorrower::End(Reason::Silent)),
        ("4c 00000000", ToBorrower::Offers(Vec::new())),
        (
            "4c 02000000 05000000 626f617264 03000000 42c3a9 05 02000000 7368 00000000 0a",
            ToBorrower::Offers(vec![board, shell]),
        ),
        ("4D 01", ToBorrower::Asks(WindowCommand::Focus)),
        ("4D 02", ToBorrower::Asks(WindowCommand::Attention)),
        ("4D 03", ToBorrower::Asks(WindowCommand::Leave)),
        ("4D 04", ToBorrower::Asks(WindowCommand::Paste)),
        ("4D 05", ToBorrower::Asks(WindowCommand::PastePrimary)),
        (
            "4D 06 2c010000 c8000000",
            ToBorrower::Asks(WindowCommand::Size(300, 200)),
        ),
        ("4D 07", ToBorrower::Asks(WindowCommand::Drag)),
        ("4D 08 01", edge(ResizeEdge::North)),
        ("4D 08 02", edge(ResizeEdge::NorthEast)),
        ("4D 08 03", edge(ResizeEdge::East)),
        ("4D 08 04", edge(ResizeEdge::SouthEast)),
        ("4D 08 05", edge(ResizeEdge::South)),
        ("4D 08 06", edge(ResizeEdge::SouthWest)),
        ("4D 08 07", edge(ResizeEdge::West)),
        ("4D 08 08", edge(ResizeEdge::NorthWest)),
        ("4D 09", ToBorrower::Asks(WindowCommand::Minimize)),
        ("4D 0a", ToBorrower::Asks(WindowCommand::ToggleMaximize)),
        ("4D 0b 01", ToBorrower::Asks(WindowCommand::Maximize(true))),
        (
            "4D 0c 00",
            ToBorrower::Asks(WindowCommand::Fullscreen(false)),
        ),
        (
            concat!("4e 02 ", a!(bytes)),
            ToBorrower::About(About::Folder(Path::new(a!()))),
        ),
        ("4f 04 02000000 c3a9", ToBorrower::Chose(About::Text("é"))),
        ("50 02000000 0a09", ToBorrower::Selected("\n\t")),
        ("51 07000000", ToBorrower::Field(7)),
        ("52 01", ToBorrower::Takes(true)),
        ("53 01", ToBorrower::Front(Whom::Lender)),
        ("53 02", ToBorrower::Front(Whom::Started)),
        ("53 03 2a000000", ToBorrower::Front(Whom::Process(42))),
        ("54 07000000", ToBorrower::Secret(7)),
    ]
}

#[test]
fn every_message_keeps_its_bytes() {
    let limits = Limits::default();
    let mut out = vec![99];
    for (hex, message) in to_lender() {
        let bytes = bytes(hex);
        assert_eq!(
            ToLender::read(&bytes, &limits),
            Ok(message.clone()),
            "{hex}"
        );
        out.truncate(1);
        message.write(&limits, &mut out).unwrap();
        assert_eq!(out[1..], bytes, "{message:?}");
    }
    for (hex, message) in to_borrower() {
        let bytes = bytes(hex);
        assert_eq!(
            ToBorrower::read(&bytes, &limits),
            Ok(message.clone()),
            "{hex}"
        );
        out.truncate(1);
        message.write(&limits, &mut out).unwrap();
        assert_eq!(out[1..], bytes, "{message:?}");
    }
    assert_eq!(out[0], 99, "what was there before is left alone");
}

#[test]
fn a_message_that_went_the_wrong_way_is_an_unknown_one() {
    let limits = Limits::default();
    for (hex, _) in to_lender() {
        let bytes = bytes(hex);
        let unknown = Err(Error::Unknown(bytes[0].into()));
        assert_eq!(ToBorrower::read(&bytes, &limits), unknown);
    }
    for (hex, _) in to_borrower() {
        let bytes = bytes(hex);
        let unknown = Err(Error::Unknown(bytes[0].into()));
        assert_eq!(ToLender::read(&bytes, &limits), unknown);
    }
    // And so is one that a later version may have, or that an earlier one had.
    for first in 0..=255 {
        let message = [first, 0, 0, 0, 0];
        let unknown = Error::Unknown(first.into());
        assert_eq!(
            [
                ToLender::read(&message, &limits) == Err(unknown),
                ToBorrower::read(&message, &limits) == Err(unknown)
            ],
            [
                !matches!(first, 1..=5 | 7..=11),
                !(65..=84).contains(&first)
            ],
            "{first}"
        );
    }
}

#[test]
fn a_message_is_whole_and_nothing_else() {
    let limits = Limits::default();
    let all = (to_lender().into_iter().map(|one| (one.0, true)))
        .chain(to_borrower().into_iter().map(|one| (one.0, false)));
    for (hex, lender) in all {
        let read = |bytes: &[u8]| match lender {
            true => ToLender::read(bytes, &limits).map(|_| ()),
            false => ToBorrower::read(bytes, &limits).map(|_| ()),
        };
        let mut bytes = bytes(hex);
        for end in 0..bytes.len() {
            assert_eq!(read(&bytes[..end]), Err(Error::Short), "{hex} up to {end}");
        }
        bytes.push(0);
        assert_eq!(read(&bytes), Err(Error::Long), "{hex} and one more");
    }
}

/// The limits both Hellos say that end with these bytes, and nothing else in them.
fn heard(end: &str) -> Result<Limits, Error> {
    let limits = Limits::default();
    let (lender, borrower) = (
        bytes(&format!("01 0100 0100 00000000 {end}")),
        bytes(&format!("41 0100 00000000 {end}")),
    );
    let lender = ToLender::read(&lender, &limits).map(|message| match message {
        ToLender::Hello { limits, .. } => limits,
        other => panic!("{other:?}"),
    });
    let borrower = ToBorrower::read(&borrower, &limits).map(|message| match message {
        ToBorrower::Hello { limits, .. } => limits,
        other => panic!("{other:?}"),
    });
    assert_eq!(lender, borrower, "both say them the same way");
    lender
}

#[test]
fn a_limit_that_is_not_named_is_what_it_was_at_first_and_one_nobody_knows_is_skipped() {
    let none = heard("00 0000").unwrap();
    assert_eq!(none, first());
    // Every one has its own number.
    let each = (1..=26).map(|number: u8| format!("{number:02X} {number:02X}10000000000000"));
    let each = each.collect::<String>();
    let expected = Limits {
        message: 4097,
        faces: 4098,
        name: 4099,
        label: 4100,
        path: 4101,
        files: 4102,
        text: 4103,
        paste: 4104,
        pieces: 4105,
        letters: 4106,
        groups: 4107,
        stops: 4108,
        bodies: 4109,
        runs: 4110,
        regions: 4111,
        picture: 4112,
        pictures: 4113,
        images: 4114,
        shared: 4115,
        side: 4116.,
        area: 4117.,
        far: 4118.,
        stretch: 4119.,
        masks: 4120,
        cover: 4121,
        offers: 4122,
    };
    assert_eq!(heard(&format!("1a {each} 0000")), Ok(expected));
    // Two that a later version may have stand around one that is known.
    let some = "03 1b 0100000000000000 03 0500000000000000 ff ffffffffffffffff 0000";
    let expected = Limits { name: 5, ..first() };
    assert_eq!(heard(some), Ok(expected));
    // As many as can be said, all of the same: the last counts.
    let many = "0b 0700000000000000".repeat(254);
    let expected = Limits {
        groups: 3,
        ..first()
    };
    assert_eq!(
        heard(&format!("ff {many} 0b 0300000000000000 0000")),
        Ok(expected)
    );
    // A count of more than there are.
    assert_eq!(heard("02 01 0000000000000000 0000"), Err(Error::Short));
}

#[test]
fn a_limit_is_never_heard_as_more_than_was_said() {
    // Between two numbers there are for a length. The one below is meant.
    let some = "03 16 01ca9a3b00000000 14 0100000100000000 17 3f00000400000000 0000";
    let heard_as = heard(some).unwrap();
    assert_eq!(heard_as.far, 1e9);
    assert_eq!(heard_as.side, 16_777_216.);
    assert_eq!(heard_as.stretch, 67_108_920.);
    let most = "ff".repeat(8);
    let all = heard(&format!("03 01 {most} 15 {most} 16 {most} 0000")).unwrap();
    assert_eq!(all.message, usize::MAX);
    assert!(all.area >= 1.8e19 && all.far >= 1.8e19);
    // What an application allows by halves is said as less.
    let hello = ToBorrower::Hello {
        version: 1,
        faces: Vec::new(),
        limits: Limits {
            side: 99.9,
            area: 0.5,
            far: f32::NAN,
            stretch: -1.,
            ..first()
        },
    };
    let mut out = Vec::new();
    hello.write(&Limits::default(), &mut out).unwrap();
    let Ok(ToBorrower::Hello { limits, .. }) = ToBorrower::read(&out, &Limits::default()) else {
        panic!("it was one");
    };
    assert_eq!(
        (limits.side, limits.area, limits.far, limits.stretch),
        (99., 0., 0., 0.)
    );
}

#[test]
fn what_a_later_version_says_in_a_hello_is_skipped() {
    assert_eq!(heard("00 0300 010203"), Ok(first()));
    let long = format!("00 ffff {}", "00".repeat(65_535));
    assert_eq!(heard(&long), Ok(first()));
    // It is bounded like everything else, and nothing comes after it.
    assert_eq!(heard("00 0300 0102"), Err(Error::Short));
    assert_eq!(heard("00 ffff 0102"), Err(Error::Short));
    assert_eq!(heard("00 0300 01020304"), Err(Error::Long));
    let few = Limits {
        message: 1000,
        ..Limits::default()
    };
    let long = bytes(&format!("01 0100 0100 00000000 {long}"));
    let much = Err(Error::TooMuch(Bound::Message));
    assert_eq!(ToLender::read(&long, &few), much);
}

#[test]
fn a_lender_looks_at_as_many_faces_as_it_allows_and_refuses_nobody_for_more() {
    let limits = Limits {
        faces: 2,
        ..Limits::default()
    };
    for (count, looked) in [(0, 0), (1, 1), (2, 2), (3, 2), (1000, 2)] {
        let all: String = (0..count)
            .map(|at| format!("{:02X}", at % 256).repeat(32))
            .collect();
        let hello = format!(
            "01 0100 0100 {:02X}{:02X}0000 {all} 00 0000",
            count % 256,
            count / 256
        );
        let Ok(ToLender::Hello { faces, .. }) = ToLender::read(&bytes(&hello), &limits) else {
            panic!("{count} of them");
        };
        let first: Vec<_> = (0..looked).map(|at| Digest([at; 32])).collect();
        assert_eq!(faces, first);
    }
}

#[test]
fn a_place_larger_than_is_allowed_is_cut_where_it_is_read() {
    let limits = Limits {
        side: 1000.,
        area: 250_000.,
        ..Limits::default()
    };
    let read = |size: (f32, f32), scale: f32| {
        let mut look = vec![3];
        for v in [size.0, size.1, scale] {
            look.extend_from_slice(&v.to_le_bytes());
        }
        look.push(1);
        match ToLender::read(&look, &limits) {
            Ok(ToLender::Look { size, .. }) => size,
            other => panic!("{size:?} at {scale}: {other:?}"),
        }
    };
    // One that fits is left alone.
    for (size, scale) in [
        ((500., 500.), 1.),
        ((0., 0.), 16.),
        ((250.5, 40.25), 2.),
        ((999., 1.), 1.),
    ] {
        assert_eq!(read(size, scale), size);
    }
    // A pixel is left for whoever rounds, and a view that has too many of them is as wide as it was for its height.
    assert_eq!(read((1000., 10.), 1.), (999., 10.));
    assert_eq!(read((f32::MAX, 10.), 0.5), (998., 10.));
    assert_eq!(read((900., 900.), 1.), (499., 499.));
    assert_eq!(read((800., 400.), 1.), (707., 353.));
    for (width, height) in [
        (1e30, 1e30),
        (1e9, 3.),
        (731.3, 977.1),
        (640., 480.),
        (1e-30, 1e30),
    ] {
        for scale in [1. / 16., 0.3, 1., 1.25, 3., 16.] {
            let size = read((width, height), scale);
            let pixels = [size.0, size.1].map(|v| f64::from(v) * f64::from(scale));
            assert!(pixels[0] * pixels[1] <= limits.area, "{size:?} at {scale}");
            let look = ToLender::Look {
                size,
                scale,
                seen: true,
            };
            look.write(&limits, &mut Vec::new()).unwrap();
            assert_eq!(read(size, scale), size, "it is cut once");
        }
    }
    // Whoever asks keeps to its own limits.
    for size in [(1001., 1.), (900., 900.)] {
        let look = ToLender::Look {
            size,
            scale: 1.,
            seen: true,
        };
        assert!(look.write(&limits, &mut Vec::new()).is_err());
    }
}

/// Bounds so low that a test reaches them.
fn few() -> Limits {
    Limits {
        message: 400,
        faces: 2,
        name: 5,
        path: 4,
        files: 2,
        text: 6,
        paste: 8,
        picture: 6,
        side: 100.,
        offers: 2,
        ..Limits::default()
    }
}

#[test]
fn as_much_as_is_allowed_is_taken_and_no_more() {
    let limits = few();
    let mut out = Vec::new();
    let mut lender = |message: ToLender<'_>| message.write(&limits, &mut out);
    let much = |bound| Err(Error::TooMuch(bound));
    let hello = |count| ToLender::Hello {
        from: 1,
        to: 1,
        faces: vec![DIGEST; count],
        limits: first(),
    };
    assert_eq!(lender(hello(2)), Ok(()));
    assert_eq!(lender(hello(3)), much(Bound::Faces));
    let ask = |view, about| ToLender::Ask { view, about };
    assert_eq!(lender(ask("12345", About::Nothing)), Ok(()));
    assert_eq!(lender(ask("123456", About::Nothing)), much(Bound::Name));
    let (fits, long) = if cfg!(windows) {
        (Path::new("C:/1"), Path::new("C:/12"))
    } else {
        (Path::new("/123"), Path::new("/1234"))
    };
    assert_eq!(lender(ask("a", About::Folder(fits))), Ok(()));
    assert_eq!(lender(ask("a", About::Folder(long))), much(Bound::Path));
    assert_eq!(lender(ask("a", About::Files(vec![fits; 2]))), Ok(()));
    assert_eq!(
        lender(ask("a", About::Files(vec![fits; 3]))),
        much(Bound::Files)
    );
    assert_eq!(
        lender(ask("a", About::Files(vec![fits, long]))),
        much(Bound::Path)
    );
    assert_eq!(lender(ask("a", About::Text("123456"))), Ok(()));
    assert_eq!(lender(ask("a", About::Text("1234567"))), much(Bound::Text));
    let did = |did| ToLender::Did {
        number: 1,
        act: Act { frame: 0, did },
    };
    let key = |key, text: Option<&str>| {
        did(Did::Key {
            key,
            text: text.map(str::to_owned),
            code: None,
            repeat: false,
            pressed: true,
        })
    };
    for text in ["123456", "1234567"] {
        let expected = if text.len() == 6 {
            Ok(())
        } else {
            much(Bound::Text)
        };
        assert_eq!(lender(did(Did::Composing(text.into()))), expected);
        assert_eq!(lender(did(Did::Composed(text.into()))), expected);
        assert_eq!(
            lender(key(OwnedKey::Character(text.into()), None)),
            expected
        );
        assert_eq!(lender(key(OwnedKey::Unidentified, Some(text))), expected);
    }
    let pasted = |text: &str| {
        did(Did::Pasted {
            text: text.into(),
            asked: None,
        })
    };
    assert_eq!(lender(pasted("12345678")), Ok(()));
    assert_eq!(lender(pasted("123456789")), much(Bound::Paste));
    let dropped = |path: &Path, count| {
        did(Did::FilesDropped {
            paths: vec![path.to_owned(); count],
            point: (0., 0.),
        })
    };
    assert_eq!(lender(dropped(fits, 2)), Ok(()));
    assert_eq!(lender(dropped(fits, 3)), much(Bound::Files));
    assert_eq!(lender(dropped(long, 1)), much(Bound::Path));
    assert_eq!(lender(ToLender::Turn(About::Folder(fits))), Ok(()));
    assert_eq!(
        lender(ToLender::Turn(About::Folder(long))),
        much(Bound::Path)
    );
    assert_eq!(lender(ToLender::Front("123456")), Ok(()));
    assert_eq!(lender(ToLender::Front("1234567")), much(Bound::Text));

    let mut out = Vec::new();
    let mut borrower = |message: ToBorrower<'_>| message.write(&limits, &mut out);
    let hello = |count| ToBorrower::Hello {
        version: 1,
        faces: vec![DIGEST; count],
        limits: first(),
    };
    assert_eq!(borrower(hello(2)), Ok(()));
    assert_eq!(borrower(hello(3)), much(Bound::Faces));
    assert_eq!(borrower(ToBorrower::Copied("12345678")), Ok(()));
    assert_eq!(
        borrower(ToBorrower::Copied("123456789")),
        much(Bound::Paste)
    );
    assert_eq!(borrower(ToBorrower::Selected("12345678")), Ok(()));
    assert_eq!(
        borrower(ToBorrower::Selected("123456789")),
        much(Bound::Paste)
    );
    for says in [ToBorrower::About, ToBorrower::Chose] {
        assert_eq!(borrower(says(About::Folder(fits))), Ok(()));
        assert_eq!(borrower(says(About::Folder(long))), much(Bound::Path));
        assert_eq!(borrower(says(About::Text("1234567"))), much(Bound::Text));
    }
    let offers = |count| ToBorrower::Offers(vec![Offer::new("a-view-with-a-name"); count]);
    assert_eq!(borrower(offers(2)), Ok(()));
    assert_eq!(borrower(offers(3)), much(Bound::Offers));
    let size = |side| ToBorrower::Asks(WindowCommand::Size(side, 1));
    assert_eq!(borrower(size(100)), Ok(()));
    assert_eq!(borrower(size(101)), Err(Error::Number));
    assert_eq!(borrower(ToBorrower::Title("12345")), Ok(()));
    assert_eq!(borrower(ToBorrower::Title("123456")), much(Bound::Name));
    let image = |width, height, pixels| ToBorrower::Image {
        digest: DIGEST,
        width,
        height,
        multiplied: false,
        pixels,
    };
    assert_eq!(borrower(image(2, 3, &[1; 24])), Ok(()));
    assert_eq!(borrower(image(7, 1, &[1; 28])), much(Bound::Picture));
    let picture = |operations| {
        ToBorrower::Picture(Picture {
            number: 1,
            base: 0,
            answered: 0,
            size: (100., 100.),
            zoom: 1.,
            scale: 1.,
            caret: None,
            cursor: Cursor::Default,
            operations,
            count: 0,
            sum: 0,
        })
    };
    assert_eq!(borrower(picture(&[16; 400 - 47])), Ok(()));
    assert_eq!(borrower(picture(&[16; 400 - 46])), much(Bound::Message));
    // What was refused is not in it.
    assert_eq!(
        ToBorrower::read(&out[out.len() - 400..], &limits),
        Ok(picture(&[16; 353]))
    );
}

#[test]
fn a_length_is_looked_at_before_what_it_is_the_length_of() {
    let limits = Limits::default();
    // As many as may be, and one more; there are none of them.
    for (hex, bound) in [
        ("01 0100 0100 00010000", None),
        ("01 0100 0100 ffffffff", None),
        ("02 01000000 61 03 00010000", None),
        ("02 01000000 61 03 01010000", Some(Bound::Files)),
        ("02 ffffffff", Some(Bound::Name)),
        ("05 01000000 0000000000000000 0e 00004000", None),
        (
            "05 01000000 0000000000000000 0e 01004000",
            Some(Bound::Paste),
        ),
        (
            "05 01000000 0000000000000000 0D 01010000",
            Some(Bound::Files),
        ),
        ("0a 01100000", Some(Bound::Text)),
    ] {
        let error = bound.map_or(Error::Short, Error::TooMuch);
        assert_eq!(ToLender::read(&bytes(hex), &limits), Err(error), "{hex}");
    }
    for (hex, bound) in [
        ("41 0100 00010000", None),
        ("41 0100 01010000", Some(Bound::Faces)),
        ("41 0100 ffffffff", Some(Bound::Faces)),
        ("45 d 00080000 00080000", None),
        ("45 d 01080000 00080000", Some(Bound::Picture)),
        ("45 d 00800000 00800000", Some(Bound::Picture)),
        ("48 ffffffff", Some(Bound::Paste)),
        ("4c 40000000", None),
        ("4c 41000000", Some(Bound::Offers)),
        ("50 01004000", Some(Bound::Paste)),
    ] {
        let error = bound.map_or(Error::Short, Error::TooMuch);
        assert_eq!(ToBorrower::read(&bytes(hex), &limits), Err(error), "{hex}");
    }
}

#[test]
fn what_cannot_be_used_is_refused_where_it_is_read() {
    let limits = few();
    for (hex, error) in [
        // Versions from none, and from a later one to an earlier.
        ("01 0000 0100 00000000", Error::Number),
        ("01 0200 0100 00000000", Error::Number),
        // Names: none, one that is no text, one with a line end, one that turns what follows around.
        ("02 00000000 01", Error::Name),
        ("02 02000000 c328 01", Error::Text),
        ("02 02000000 610a 01", Error::Name),
        ("02 04000000 61e280ae 01", Error::Name),
        ("02 01000000 61 05", Error::Unknown(5)),
        // Paths: relative, none, with a zero.
        ("02 01000000 61 02 01000000 61", Error::Path),
        ("02 01000000 61 02 00000000", Error::Path),
        ("02 01000000 61 02 03000000 2f0061", Error::Path),
        ("02 01000000 61 04 01000000 ff", Error::Text),
        // Sizes below nothing, infinite and none at all.
        ("03 000080bf 00000000 0000803f 01", Error::Number),
        ("03 0000807f 00000000 0000803f 01", Error::Number),
        ("03 00000000 0000c07f 0000803f 01", Error::Number),
        ("03 00000000 00000000 00000000 01", Error::Number),
        ("03 00000000 00000000 00008841 01", Error::Number),
        ("03 00000000 00000000 0000803f 02", Error::Unknown(2)),
        ("05 00000000 0000000000000000 01 01", Error::Number),
        ("05 01000000 0000000000000000 00", Error::Unknown(0)),
        ("05 01000000 0000000000000000 0f", Error::Unknown(15)),
        (
            "05 01000000 0000000000000000 0c 01 0000c07f 00000000",
            Error::Number,
        ),
        // Nothing is let go that is not named from the root.
        (
            "05 01000000 0000000000000000 0D 01000000 01000000 61 00000000 00000000",
            Error::Path,
        ),
        ("05 01000000 0000000000000000 01 02", Error::Unknown(2)),
        ("05 01000000 0000000000000000 02 10", Error::Unknown(16)),
        ("05 01000000 0000000000000000 03 04", Error::Unknown(4)),
        (
            "05 01000000 0000000000000000 03 01 0000c07f 00000000",
            Error::Number,
        ),
        (
            "05 01000000 0000000000000000 03 01 00000000 000080ff",
            Error::Number,
        ),
        ("05 01000000 0000000000000000 05 01 07", Error::Unknown(7)),
        (
            "05 01000000 0000000000000000 06 00000000 00000000 0000c07f 00000000 00",
            Error::Number,
        ),
        ("05 01000000 0000000000000000 07 0000807f 01", Error::Number),
        (
            "05 01000000 0000000000000000 07 00000000 05",
            Error::Unknown(5),
        ),
        ("05 01000000 0000000000000000 09 06", Error::Unknown(6)),
        // Half of a pair is no letter.
        ("05 01000000 0000000000000000 09 04 00d80000", Error::Text),
        ("05 01000000 0000000000000000 0a 01000000 80", Error::Text),
        ("05 01000000 0000000000000000 0e 01000000 ff", Error::Text),
        ("06 01000000 61", Error::Unknown(6)),
        ("07 00", Error::Unknown(0)),
        ("07 09", Error::Unknown(9)),
        // No colour has more than three parts.
        ("08 01 00000001 00000000 00000000", Error::Number),
        ("08 01 00000000 00000000 000000ff", Error::Number),
        ("08 02", Error::Unknown(2)),
        ("09 05", Error::Unknown(5)),
        ("0a 01000000 ff", Error::Text),
    ] {
        assert_eq!(ToLender::read(&bytes(hex), &limits), Err(error), "{hex}");
    }
    for (hex, error) in [
        ("41 0000 00000000", Error::Number),
        ("42 05", Error::Unknown(5)),
        ("42 02 02 00", Error::Unknown(2)),
        // Pictures: number none, from itself, a view as large as nothing is, a zoom and a scale of none, a caret below
        // nothing.
        ("43 00000000 00000000", Error::Number),
        ("43 01000000 01000000", Error::Number),
        (
            "43 01000000 00000000 00000000 0000c07f 00000000 0000803f",
            Error::Number,
        ),
        (
            "43 01000000 00000000 00000000 0000c842 00000000 00000040",
            Error::Number,
        ),
        (
            "43 01000000 00000000 00000000 00000000 00000000 00000000",
            Error::Number,
        ),
        (
            "43 01000000 00000000 00000000 00000000 00000000 0000803f 00000000",
            Error::Number,
        ),
        (
            "43 01000000 00000000 00000000 00000000 00000000 0000803f 00008841",
            Error::Number,
        ),
        (
            "43 01000000 00000000 00000000 00000000 00000000 0000803f 0000803f \
             01 00000000 00000000 000080bf 00000000",
            Error::Number,
        ),
        (
            "43 01000000 00000000 00000000 00000000 00000000 0000803f 0000803f 02",
            Error::Unknown(2),
        ),
        ("44 00000000", Error::Number),
        ("45 d 00000000 01000000", Error::Number),
        ("45 d 65000000 01000000", Error::Number),
        ("47 02", Error::Unknown(2)),
        ("48 01000000 ff", Error::Text),
        ("49 00000000", Error::Name),
        ("49 01000000 07", Error::Name),
        ("4a 01 03", Error::Unknown(3)),
        ("4b 00", Error::Unknown(0)),
        // What is offered: a name that is none, one that hides something, and what a later version may have.
        ("4c 01000000 00000000 00000000 00", Error::Name),
        ("4c 01000000 01000000 41 00000000 00", Error::Name),
        ("4c 01000000 01000000 61 04000000 61e280ae 00", Error::Name),
        ("4c 01000000 01000000 61 00000000 10", Error::Name),
        ("4D 00", Error::Unknown(0)),
        ("4D 06 00000000 01000000", Error::Number),
        ("4D 08 00", Error::Unknown(0)),
        ("4D 08 09", Error::Unknown(9)),
        ("4D 0D", Error::Unknown(13)),
        ("4e 02 01000000 61", Error::Path),
        ("50 01000000 ff", Error::Text),
        ("53 00", Error::Unknown(0)),
        ("53 03 00000000", Error::Number),
        ("53 04", Error::Unknown(4)),
    ] {
        assert_eq!(ToBorrower::read(&bytes(hex), &limits), Err(error), "{hex}");
    }
}

#[test]
fn what_would_be_refused_is_not_written() {
    let limits = few();
    let mut out = vec![1, 2, 3];
    let look = |size, scale| ToLender::Look {
        size,
        scale,
        seen: true,
    };
    for (message, error) in [
        (look((f32::NAN, 0.), 1.), Error::Number),
        (look((0., 0.), 0.), Error::Number),
        (
            ToLender::Did {
                number: 0,
                act: Act {
                    frame: 0,
                    did: Did::Focused(true),
                },
            },
            Error::Number,
        ),
        (
            ToLender::Ask {
                view: "a",
                about: About::Folder(Path::new("a")),
            },
            Error::Path,
        ),
    ] {
        assert_eq!(message.write(&limits, &mut out), Err(error), "{message:?}");
    }
    let image = ToBorrower::Image {
        digest: DIGEST,
        width: 2,
        height: 2,
        multiplied: false,
        pixels: &[0; 15],
    };
    for (message, error) in [
        (ToBorrower::Title("a\nb"), Error::Name),
        (image, Error::Short),
    ] {
        assert_eq!(message.write(&limits, &mut out), Err(error), "{message:?}");
    }
    // A guest has no say in where the window of its host is, what it lies over, whether it is seen or that it closes.
    for command in [
        WindowCommand::Close,
        WindowCommand::Visible(false),
        WindowCommand::Position(1, 2),
        WindowCommand::Level(WindowLevel::AlwaysOnTop),
    ] {
        let asks = ToBorrower::Asks(command);
        let unknown = Err(Error::Unknown(0));
        assert_eq!(asks.write(&limits, &mut out), unknown, "{command:?}");
    }
    assert_eq!(out, [1, 2, 3]);
}

#[test]
fn a_number_a_later_engine_gives_a_name_is_what_has_none() {
    let limits = Limits::default();
    let key = bytes("05 01000000 0000000000000000 09 01 ff7f 00 ff7f 00 01");
    let ToLender::Did { act, .. } = ToLender::read(&key, &limits).unwrap() else {
        panic!("it is an act");
    };
    let none = Did::Key {
        key: OwnedKey::Unidentified,
        text: None,
        code: None,
        repeat: false,
        pressed: true,
    };
    assert_eq!(act.did, none);
    let picture = "43 01000000 00000000 00000000 00000000 00000000 0000803f 0000803f 00 fe \
                   00000000 00000000 0000000000000000";
    let picture = bytes(picture);
    let ToBorrower::Picture(picture) = ToBorrower::read(&picture, &limits).unwrap() else {
        panic!("it is a picture");
    };
    assert_eq!(picture.cursor, Cursor::Default);
}

#[test]
fn both_use_the_newest_version_the_two_speak() {
    assert_eq!(agree(OLDEST, VERSION), Some(VERSION));
    // One that was built before the newest.
    assert_eq!(agree(2, 2), Some(2));
    // The first one had a paste that nobody asked for, and is not spoken any more.
    assert_eq!(agree(1, 1), None);
    assert_eq!(agree(1, u16::MAX), Some(VERSION));
    assert_eq!(agree(VERSION + 1, u16::MAX), None);
    assert_eq!(agree(0, 0), None);
}

#[test]
fn a_title_from_anywhere_is_made_a_name() {
    assert!(matches!(
        clean("Ein Titel", 20),
        std::borrow::Cow::Borrowed("Ein Titel")
    ));
    let hostile = "\u{1b}]0;rm\u{7} \u{202e}gnp.exe\u{200b}\n";
    assert_eq!(clean(hostile, 100), "]0;rm gnp.exe");
    // Cut between two letters, never within one.
    assert_eq!(clean("aéé", 4), "aé");
    assert_eq!(clean("\n\n", 9), "");
    let limits = Limits::default();
    for title in ["é".repeat(400), format!("{hostile}{}", "字".repeat(300))] {
        let title = clean(&title, limits.name);
        ToBorrower::Title(&title)
            .write(&limits, &mut Vec::new())
            .unwrap();
    }
}
