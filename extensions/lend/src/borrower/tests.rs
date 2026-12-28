//! A borrower against a lender that says what it likes, when it likes: what the package's own never does.
use super::*;
use crate::{
    InMemory, Name, Standing,
    channel::tests::lines,
    picture::{Frame, Lent, Next},
};
use xen::{Cursor, Painting, Primitive, Rect, Render, Scene};

const SOON: Duration = Duration::from_secs(5);
/// The place the view has.
const PLACE: Rect = Rect::new(0., 0., 600., 600.);

/// A view that is lent by somebody who means harm: the thread that talks for it, and the other end of its line.
struct Lied {
    view: View<u8>,
    loan: Arc<Borrowing>,
    there: Line,
    ear: Ear,
    /// How many texts to paste it was given, empty ones too.
    answers: usize,
    scene: Scene<u8>,
}

impl Lied {
    /// It is asked for, seen at one pixel to a unit, and granted.
    fn new(limits: Limits) -> Self {
        let own = Introduction {
            id: Id::new("org.example.guest").unwrap(),
            name: Name::new("Guest").unwrap(),
        };
        let friends = Friends::open(own.clone(), InMemory::default()).unwrap();
        let friend = Friend {
            key: friends.key(),
            id: own.id,
            name: own.name,
            program: None,
            rights: Vec::new(),
            offers: Vec::new(),
        };
        let desk = Borrower::new(friends).limits(limits).desk;
        let loan = Arc::new(Borrowing::default());
        let (here, there, _) = lines();
        let view = View::new(desk.clone(), loan.clone(), None, Topic::Nothing, 0);
        // As `borrow` leaves it: the view was asked for, and a picture of it.
        loan.now().asked = true;
        assert!(loan.line.set(here).is_ok());
        let talks = loan.clone();
        thread::spawn(move || {
            let line = talks.line.get().unwrap();
            let late = Instant::now() + SOON;
            let why = converse(&desk, &talks, line, &Peer::default(), &friend, late);
            over(&talks, why);
        });
        let mut lied = Self {
            view,
            loan,
            there,
            ear: Ear::new(1 << 26),
            answers: 0,
            scene: Scene::default(),
        };
        lied.says(&ToBorrower::Hello {
            version: wire::VERSION,
            faces: Faces::new().digests(),
            limits: Limits::default(),
        });
        lied.says(&ToBorrower::Answer(Answer::Granted {
            may_use: true,
            may_paste: false,
        }));
        lied.until(|lied| *lied.view.standing() == Standing::Shows);
        lied.paints(1.);
        lied
    }

    fn says(&self, message: &ToBorrower<'_>) {
        let mut said = Vec::new();
        message.write(&Limits::default(), &mut said).unwrap();
        self.there.say(&said).unwrap();
    }

    /// Listens to what there is to hear, and returns how many texts it was given until now.
    fn answers(&mut self) -> usize {
        while let Ok(Heard::Message) = self.there.listen(&mut self.ear, Some(Instant::now())) {
            let heard = ToLender::read(&self.ear.message, &Limits::default()).unwrap();
            if let ToLender::Pasted(text) = heard {
                assert_eq!(text, "");
                self.answers += 1;
            }
        }
        self.answers
    }

    /// Sends a picture of this paint that says these numbers of itself.
    fn sends(&self, painting: &Painting, (number, base): (u32, u32), scale: f32) {
        let faces = Faces::new();
        // Whoever means harm keeps to no limit of its own.
        let without = Limits {
            cover: usize::MAX,
            masks: usize::MAX,
            ..Limits::default()
        };
        let mut lent = Lent::new(without, &faces, &faces.digests()).unwrap();
        let size = (PLACE.w, PLACE.h);
        lent.look(OutletView::new(size, scale));
        let frame = Frame {
            have: 0,
            answered: 0,
            caret: None,
            cursor: Cursor::Default,
            fallbacks: &[],
            provider: None,
        };
        let next = lent.next(&mut painting.clone(), &frame, &mut |parts| {
            self.there.say(&parts.concat()).unwrap();
        });
        let Ok(Next::Picture(message)) = next else {
            panic!("{next:?}");
        };
        // What stands before the steps is in no sum.
        let mut message = message.to_vec();
        message[1..5].copy_from_slice(&number.to_le_bytes());
        message[5..9].copy_from_slice(&base.to_le_bytes());
        self.there.say(&message).unwrap();
    }

    /// Paints the view in a frame of a screen with so many pixels to a unit, and returns how many texts it has there.
    fn paints(&mut self, scale: f32) -> usize {
        self.scene.reset(PLACE);
        self.scene.system_scale = scale;
        self.view.render(&mut self.scene, PLACE);
        let pieces = self.scene.primitives.iter();
        pieces
            .filter(|one| matches!(one, Primitive::Text { .. }))
            .count()
    }

    #[track_caller]
    fn until(&mut self, mut it_is: impl FnMut(&mut Self) -> bool) {
        let late = Instant::now() + SOON;
        loop {
            self.view.news();
            if it_is(self) {
                return;
            }
            assert!(Instant::now() < late, "it never came: {:?}", self.view);
            thread::sleep(Duration::from_micros(200));
        }
    }

    /// Waits until the picture with this number came, before any frame shows it.
    #[track_caller]
    fn comes(&mut self, number: u32) {
        self.until(|lied| {
            let now = lied.loan.now();
            now.shown.as_ref().is_some_and(|one| one.number == number)
        });
    }
}

/// So many letters as large as the view, each in a size of its own.
fn letters(count: usize) -> Painting {
    let letter = |at: usize| Primitive::Text {
        x: 0.,
        y: 0.,
        size: 400. + at as f32,
        bold: false,
        typeface: None,
        ligatures: true,
        weight: 400,
        slant: 0.,
        range: 0..1,
        color: 0,
        clip: PLACE,
    };
    Painting {
        size: (PLACE.w, PLACE.h),
        zoom: 1.,
        primitives: (0..count).map(letter).collect(),
        text: "a".into(),
        ..Painting::default()
    }
}

#[test]
fn a_picture_that_has_the_number_of_another_is_looked_at_for_itself() {
    // As many as there is room for at one pixel to a unit. At two each has a mask four times as large.
    const MOST: usize = 25;
    let mut lied = Lied::new(Limits::default());
    lied.sends(&letters(1), (7, 0), 1.);
    lied.comes(7);
    assert_eq!(lied.paints(1.), 1);
    // The view goes to a finer screen. The one there is may be drawn there.
    assert_eq!(lied.paints(2.), 1);
    // A difference from nothing there is: a whole one is asked for, which may have any number but this. No frame shows
    // it, and the view is made ready for a coarse screen and again for the fine one.
    lied.sends(&letters(1), (99, 5), 1.);
    lied.sends(&letters(1), (8, 0), 1.);
    lied.comes(8);
    for scale in [1., 2.] {
        lied.view.prepare((PLACE.w, PLACE.h), scale);
    }
    // So the next can be for either of them, and has the number of the one that was looked at.
    lied.sends(&letters(1), (99, 5), 1.);
    lied.sends(&letters(MOST), (7, 0), 1.);
    lied.comes(7);
    assert_eq!(lied.paints(2.), 0, "it was looked at for another picture");
    assert_eq!(lied.paints(1.), MOST);
}

#[test]
fn a_lender_is_answered_once_for_each_text_it_asks_for_and_no_more_than_it_may() {
    let mut lied = Lied::new(Limits::default());
    let asks = |lied: &Lied, count: usize| {
        for at in 0..count {
            lied.says(&ToBorrower::Asks(match at % 2 {
                0 => WindowCommand::Paste,
                _ => WindowCommand::PastePrimary,
            }));
        }
    };
    // It has no right to any, and hears so as often as it asked.
    asks(&lied, PASTES);
    lied.until(|lied| lied.answers() == PASTES);
    asks(&lied, PASTES);
    lied.until(|lied| lied.answers() == 2 * PASTES);
    // More at a time than it may, while the application is at something else.
    asks(&lied, PASTES + 1);
    let broken = Standing::Ended(Ended::Over(Reason::Broken));
    let late = Instant::now() + SOON;
    while !matches!(lied.loan.now().stage, Stage::Ended(_)) {
        assert!(Instant::now() < late);
        thread::sleep(Duration::from_micros(200));
    }
    lied.until(|lied| *lied.view.standing() == broken);
}

#[test]
fn a_lender_that_sends_the_number_there_is_again_ends_the_loan() {
    let mut lied = Lied::new(Limits::default());
    lied.sends(&letters(1), (7, 0), 1.);
    lied.comes(7);
    lied.paints(1.);
    // It was asked for, and is whole.
    lied.sends(&letters(2), (7, 0), 1.);
    let broken = Standing::Ended(Ended::Over(Reason::Broken));
    lied.until(|lied| *lied.view.standing() == broken);
}
