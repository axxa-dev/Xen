//! Which of the borrower's scales the next picture can be made for, and how large the view was seen there.
use xen::OutletView;

/// How many scales are told apart. A view that grows has another one with every frame.
const APART: usize = 64;

/// The pixels of a view that is seen like this. It is composed in whole ones, and its edges may fall between two.
pub(crate) fn pixels(view: OutletView) -> f64 {
    let physical = |length: f32| (f64::from(length) * f64::from(view.scale)).ceil();
    physical(view.size.0) * physical(view.size.1)
}

/// The scale the lender was told last when the last picture came, and those it was told since. With each of them the
/// pixels of the largest place the view had at it: a picture that says it is larger counts for no more.
///
/// A view changes its scale and its size while pictures of it are on their way, and more than once: a window goes from
/// one screen to the next, or something grows. The next picture is asked for after the last one came, and the lender
/// hears in order: so it is for one of these. Nothing else is taken, or a lender could choose how what it sends is
/// counted.
#[derive(Debug, Default)]
pub(crate) struct Scales {
    /// Each of them once, or the least and the most if there were too many.
    told: Vec<(f32, f64)>,
    many: bool,
    last: Option<(f32, f64)>,
}

impl Scales {
    /// Becomes the same as another, in the memory it has.
    pub fn follow(&mut self, other: &Self) {
        self.told.clone_from(&other.told);
        (self.many, self.last) = (other.many, other.last);
    }

    /// Notes that the lender is told that the view is seen like this.
    pub fn tell(&mut self, view: OutletView) {
        let (scale, place) = (view.scale, pixels(view));
        self.last = Some((scale, place));
        if let Some((_, most)) = self.told.iter_mut().find(|(told, _)| *told == scale) {
            *most = most.max(place);
        } else {
            self.told.push((scale, place));
        }
        if self.many || self.told.len() > APART {
            // A lender that is silent for long does not end for it, and gains nothing: no scale between the two has
            // more room for what it asks than one of them.
            let told = || self.told.iter().copied();
            let least = told().map(|(told, _)| told).fold(scale, f32::min);
            let most = told().map(|(told, _)| told).fold(scale, f32::max);
            let place = told().map(|(_, place)| place).fold(place, f64::max);
            self.told.clear();
            self.told.extend([(least, place), (most, place)]);
            self.many = true;
        }
    }

    /// The pixels of the largest place the next picture can be for, if it can be for this scale at all. Until the
    /// lender is told of any, that is one, and there is no place.
    pub fn largest(&self, scale: f32) -> Option<f64> {
        match self.told[..] {
            [] => (scale == 1.).then_some(0.),
            [(least, place), (most, _)] if self.many => {
                (least..=most).contains(&scale).then_some(place)
            }
            _ => {
                let mut told = self.told.iter();
                told.find(|(told, _)| *told == scale).map(|one| one.1)
            }
        }
    }

    /// A picture came. Whatever is asked for from now on is asked for after all that was told until now.
    pub fn made(&mut self) {
        if let Some(last) = self.last {
            self.told.clear();
            self.told.push(last);
            self.many = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(width: f32, scale: f32) -> OutletView {
        OutletView {
            size: (width, 10.),
            scale,
        }
    }

    impl Scales {
        fn has(&self, scale: f32) -> bool {
            self.largest(scale).is_some()
        }
        fn at(&mut self, scale: f32) {
            self.tell(seen(100., scale));
        }
    }

    #[test]
    fn a_picture_is_for_what_was_told_last_when_the_one_before_it_came_or_since() {
        let mut scales = Scales::default();
        assert!(scales.has(1.) && !scales.has(2.));
        scales.made();
        assert!(scales.has(1.), "nothing was told");
        scales.at(2.);
        assert!(scales.has(2.) && !scales.has(1.));
        for scale in [1., 1.5, 1.5, 1.] {
            scales.at(scale);
        }
        assert!([2., 1., 1.5].iter().all(|scale| scales.has(*scale)));
        assert!(!scales.has(1.25), "nobody was told of that");
        // It may have been for any of them. The next one is for the last, or for what is told from here on.
        scales.made();
        assert!(scales.has(1.) && !scales.has(2.) && !scales.has(1.5));
        scales.at(3.);
        assert!(scales.has(1.) && scales.has(3.));
        scales.made();
        scales.made();
        assert!(scales.has(3.) && !scales.has(1.));
    }

    #[test]
    fn a_picture_is_as_large_as_the_largest_place_it_can_be_for() {
        let mut scales = Scales::default();
        assert_eq!(scales.largest(1.), Some(0.), "it has none yet");
        for view in [seen(100., 1.), seen(30., 1.), seen(20.1, 2.), seen(50., 1.)] {
            scales.tell(view);
        }
        // Each at its own scale, in whole pixels.
        assert_eq!(scales.largest(1.), Some(1000.));
        assert_eq!(scales.largest(2.), Some(41. * 20.));
        // The next can only be for the last place there was, or for one that is told from here on.
        scales.made();
        assert_eq!((scales.largest(1.), scales.largest(2.)), (Some(500.), None));
        scales.tell(seen(60., 1.));
        scales.tell(seen(10., 1.));
        assert_eq!(scales.largest(1.), Some(600.));
        scales.made();
        assert_eq!(scales.largest(1.), Some(100.));
    }

    #[test]
    fn what_is_noted_elsewhere_is_taken_over_in_the_memory_there_is() {
        let (mut here, mut there) = (Scales::default(), Scales::default());
        [1., 2., 1.5].into_iter().for_each(|scale| there.at(scale));
        here.follow(&there);
        let memory = here.told.as_ptr();
        there.made();
        there.at(3.);
        here.follow(&there);
        assert!(here.has(1.5) && here.has(3.) && !here.has(1.));
        assert_eq!(
            here.told.as_ptr(),
            memory,
            "a picture comes with every frame"
        );
    }

    #[test]
    fn a_lender_that_is_silent_for_long_costs_nothing_and_does_not_end_for_it() {
        let mut scales = Scales::default();
        let told: Vec<_> = (0..100_000)
            .map(|at| seen((at % 777) as f32, 1. + (at % 9_999) as f32 / 1e4))
            .collect();
        for view in &told {
            scales.tell(*view);
            assert!(scales.told.len() <= APART);
        }
        for view in &told {
            assert!(
                scales.largest(view.scale) >= Some(pixels(*view)),
                "{view:?}"
            );
        }
        assert!(!scales.has(0.999) && !scales.has(2.));
        scales.made();
        let last = told[told.len() - 1];
        assert_eq!(scales.largest(last.scale), Some(pixels(last)));
        assert!(!scales.has(1.));
    }
}
