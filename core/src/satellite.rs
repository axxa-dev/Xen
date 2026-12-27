//! Windows that stand against the application's window (D-0044): what a frame names, for the host to show.
use crate::{Radii, Rect, Scene};

/// A window of its own that stands against the application's window and moves with it, as one frame names it with
/// [`Scene::satellite`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Satellite<A> {
    /// Which one it is. Keep it stable across frames; equal values denote the same satellite.
    pub id: A,
    /// Where it stands and its own size, in the logical coordinates of the window's scene: beside the window it
    /// lies outside the window's bounds, and above or to the left of it the coordinates are negative.
    pub bounds: Rect,
    /// How its corners are cut, in logical units.
    pub radii: Radii,
}

impl<A: Copy + Eq> Scene<A> {
    /// Show a window of its own at `bounds`, against this one or over it, for as long as frames name it. What it
    /// shows is composed apart from this scene, by the application's hook for it. Later ones lie over earlier
    /// ones; naming one again in the same frame replaces it.
    ///
    /// `bounds` is in the coordinates of this scene and is not clipped by it. A satellite has to touch the
    /// window's content, along a side or by lying over it: one that does not is not shown. What is behind it shows
    /// outside its `radii`, so a corner against the window is best left square.
    ///
    /// One whose own scene registers no target lets the pointer through to what lies under it, as paint does within
    /// a scene. One whose scene paints nothing is not seen, and takes the pointer all the same if it registers a
    /// target.
    ///
    /// A host that cannot show satellites, and a scene that is itself a satellite's, ignore it.
    pub fn satellite(&mut self, id: A, bounds: Rect, radii: impl Into<Radii>) {
        let bounds = self.transform.rect(bounds);
        let finite = [bounds.x, bounds.y, bounds.w, bounds.h]
            .into_iter()
            .all(f32::is_finite);
        if !finite || bounds.w <= 0. || bounds.h <= 0. {
            return;
        }
        let scale = self.transform.scale;
        let radii = Radii(radii.into().0.map(|radius| {
            let radius = radius * scale;
            if radius.is_finite() {
                radius.max(0.)
            } else {
                0.
            }
        }));
        self.satellites.retain(|known| known.id != id);
        self.satellites.push(Satellite { id, bounds, radii });
    }
}

impl<A> Scene<A> {
    /// The satellites this frame named, in the order they lie over one another.
    pub fn satellites(&self) -> &[Satellite<A>] {
        &self.satellites
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Transform;

    const AT: Rect = Rect::new(100., 10., 40., 20.);

    fn scene() -> Scene<u8> {
        let mut scene = Scene::default();
        scene.reset(Rect::new(0., 0., 100., 50.));
        scene
    }

    fn ids(scene: &Scene<u8>) -> Vec<u8> {
        scene.satellites().iter().map(|one| one.id).collect()
    }

    #[test]
    fn a_frame_names_them_in_order_and_the_next_starts_with_none() {
        let mut scene = scene();
        scene.satellite(1, AT, 0.);
        scene.satellite(2, AT, 0.);
        assert_eq!(ids(&scene), [1, 2]);
        // Named again, the first lies over the second and stands where it was named last.
        let again = Rect::new(-40., 0., 40., 20.);
        scene.satellite(1, again, 6.);
        assert_eq!(ids(&scene), [2, 1]);
        assert_eq!(
            (scene.satellites()[1].bounds, scene.satellites()[1].radii),
            (again, Radii([6.; 4]))
        );
        scene.reset(Rect::new(0., 0., 100., 50.));
        assert!(scene.satellites().is_empty());
    }

    #[test]
    fn a_clip_does_not_reach_them_and_a_group_maps_them() {
        let mut scene = scene();
        scene.clip(Rect::new(0., 0., 10., 10.), |s| s.satellite(1, AT, 0.));
        assert_eq!(scene.satellites()[0].bounds, AT);
        let doubled = Transform {
            scale: 2.,
            ..Transform::default()
        };
        scene.transform(doubled, |s| s.satellite(1, AT, 4.));
        assert_eq!(
            (scene.satellites()[0].bounds, scene.satellites()[0].radii),
            (Rect::new(200., 20., 80., 40.), Radii([8.; 4]))
        );
    }

    #[test]
    fn what_has_no_size_or_no_place_is_none() {
        let mut scene = scene();
        for bounds in [
            Rect::new(100., 0., 0., 20.),
            Rect::new(100., 0., 20., -1.),
            Rect::new(f32::NAN, 0., 20., 20.),
            Rect::new(100., 0., f32::INFINITY, 20.),
        ] {
            scene.satellite(1, bounds, 0.);
        }
        assert!(scene.satellites().is_empty());
        scene.satellite(1, AT, [f32::NAN, -3., f32::INFINITY, 5.]);
        assert_eq!(scene.satellites()[0].radii, Radii([0., 0., 0., 5.]));
    }
}
