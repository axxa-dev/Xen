//! The devices behind the pointer on X11: which is a mouse, a touch surface or a pen, and which of their axes
//! scroll.
//!
//! The server reports a wheel and a stroked surface alike as an axis that only ever grows or shrinks, with the
//! distance one notch covers. Travel is the difference between two reports, so where each axis stood is kept
//! here, and read again whenever the pointer comes back from scrolling something else.

use crate::input::{PointerKind, Tool, Wheel};
use x11rb::{
    connection::Connection,
    protocol::xinput::{
        ConnectionExt as _, DeviceClassData, DeviceType, Fp3232, ScrollType, XIDeviceInfo,
    },
};

/// Every device, where the server is asked about one.
pub(super) const ALL: u16 = 0;
/// Every pointer and keyboard a person has, whichever devices move them: the ones a window hears.
pub(super) const MASTERS: u16 = 1;

/// A number the server sends as a whole part and a fraction of 2³².
pub(super) fn fixed(value: Fp3232) -> f64 {
    f64::from(value.integral) + f64::from(value.frac) / 4_294_967_296.
}

/// What a device is to the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Mouse,
    /// A surface touched directly, whose contacts arrive as touches.
    Touch,
    Pen,
    Eraser,
}

impl Kind {
    /// The pointer this device moves; `None` for a touch surface, which moves none.
    pub(super) fn pointer(self) -> Option<PointerKind> {
        match self {
            Kind::Mouse => Some(PointerKind::Mouse),
            Kind::Pen => Some(PointerKind::Pen(Tool::Pen)),
            Kind::Eraser => Some(PointerKind::Pen(Tool::Eraser)),
            Kind::Touch => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Axis {
    number: u16,
    /// How far the axis moves for one notch.
    increment: f64,
    horizontal: bool,
    /// Where the axis stood at its last report.
    position: f64,
}

#[derive(Debug, PartialEq)]
struct Device {
    id: u16,
    /// The pointer or keyboard this device moves.
    attachment: u16,
    kind: Kind,
    axes: Vec<Axis>,
}

impl Device {
    /// `stylus` holds the server's names for the axes only a pen has: pressure and the two tilts.
    fn new(info: &XIDeviceInfo, stylus: [u32; 3]) -> Self {
        let name = String::from_utf8_lossy(&info.name).to_lowercase();
        let mut kind = None;
        let mut axes = Vec::new();
        for class in &info.classes {
            match &class.data {
                DeviceClassData::Scroll(scroll) => {
                    let increment = fixed(scroll.increment);
                    if increment != 0. {
                        axes.push(Axis {
                            number: scroll.number,
                            increment,
                            horizontal: scroll.scroll_type == ScrollType::HORIZONTAL,
                            position: 0.,
                        });
                    }
                }
                DeviceClassData::Touch(_) => kind = Some(Kind::Touch),
                // Absolute axes alone are no pen: the pointer of a virtual machine has them too.
                DeviceClassData::Valuator(axis)
                    if kind.is_none() && stylus.contains(&axis.label) =>
                {
                    kind = Some(if name.contains("eraser") {
                        Kind::Eraser
                    } else {
                        Kind::Pen
                    });
                }
                _ => {}
            }
        }
        let mut device = Self {
            id: info.deviceid,
            attachment: info.attachment,
            kind: kind.unwrap_or(Kind::Mouse),
            axes,
        };
        device.rest(info);
        device
    }

    /// Takes where the scrolling axes stand now.
    fn rest(&mut self, info: &XIDeviceInfo) {
        for class in &info.classes {
            if let DeviceClassData::Valuator(valuator) = &class.data
                && let Some(axis) = self
                    .axes
                    .iter_mut()
                    .find(|axis| axis.number == valuator.number)
            {
                axis.position = fixed(valuator.value);
            }
        }
    }
}

/// A device a person holds, rather than the pointer or keyboard it moves.
fn physical(info: &XIDeviceInfo) -> bool {
    matches!(
        info.type_,
        DeviceType::SLAVE_POINTER | DeviceType::SLAVE_KEYBOARD | DeviceType::FLOATING_SLAVE
    )
}

/// The devices of the server, as last read.
#[derive(Debug, Default)]
pub(super) struct Devices {
    list: Vec<Device>,
}

impl Devices {
    fn told(conn: &impl Connection) -> Vec<XIDeviceInfo> {
        conn.xinput_xi_query_device(ALL)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map_or_else(Vec::new, |reply| reply.infos)
    }

    /// Reads every device again: at the start, and when one came or went.
    pub(super) fn read(&mut self, conn: &impl Connection, stylus: [u32; 3]) {
        self.list = Self::told(conn)
            .iter()
            .filter(|info| physical(info))
            .map(|info| Device::new(info, stylus))
            .collect();
    }

    /// Takes where the scrolling axes behind `source` stand now: while the pointer was elsewhere they may have
    /// scrolled something else. Some window managers name the pointer itself as the source, so the devices that
    /// move it are taken as well.
    pub(super) fn rest(&mut self, conn: &impl Connection, source: u16) {
        for info in Self::told(conn) {
            if (info.deviceid == source || info.attachment == source)
                && let Some(device) = self
                    .list
                    .iter_mut()
                    .find(|device| device.id == info.deviceid)
            {
                device.rest(&info);
            }
        }
    }

    /// What the device a report came from is. One this host has not read yet moves the pointer as a mouse does.
    pub(super) fn kind(&self, source: u16) -> Kind {
        self.list
            .iter()
            .find(|device| device.id == source)
            .map_or(Kind::Mouse, |device| device.kind)
    }

    /// The travel the axes of one report add up to, in notches; `None` when no axis that scrolls moved. `mask`
    /// says which axes the report carries, and `values` holds those, in order.
    pub(super) fn scrolled(
        &mut self,
        source: u16,
        mask: &[u32],
        values: &[Fp3232],
    ) -> Option<Wheel> {
        let device = self.list.iter_mut().find(|device| device.id == source)?;
        let (mut x, mut y) = (0., 0.);
        let mut values = values.iter();
        for number in 0..mask.len() * 32 {
            if mask[number / 32] & (1 << (number % 32)) == 0 {
                continue;
            }
            let value = fixed(*values.next()?);
            let Some(axis) = device
                .axes
                .iter_mut()
                .find(|axis| usize::from(axis.number) == number)
            else {
                continue;
            };
            let notches = (value - axis.position) / axis.increment;
            axis.position = value;
            // The server counts an axis down and to the right; a wheel turned away is positive.
            if axis.horizontal {
                x -= notches;
            } else {
                y -= notches;
            }
        }
        (x != 0. || y != 0.).then_some(Wheel::Lines(x as f32, y as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(value: i32) -> Fp3232 {
        Fp3232 {
            integral: value,
            frac: 0,
        }
    }

    /// A wheel on axis 3 that moves 15 for a notch, and a surface that scrolls sideways on axis 2.
    fn devices() -> Devices {
        Devices {
            list: vec![Device {
                id: 9,
                attachment: 2,
                kind: Kind::Mouse,
                axes: vec![
                    Axis {
                        number: 3,
                        increment: 15.,
                        horizontal: false,
                        position: 30.,
                    },
                    Axis {
                        number: 2,
                        increment: 120.,
                        horizontal: true,
                        position: 0.,
                    },
                ],
            }],
        }
    }

    #[test]
    fn a_number_is_its_whole_part_and_its_fraction() {
        assert_eq!(fixed(whole(-3)), -3.);
        assert_eq!(
            fixed(Fp3232 {
                integral: 2,
                frac: 1 << 31
            }),
            2.5
        );
        // The fraction always counts upwards, also below zero.
        assert_eq!(
            fixed(Fp3232 {
                integral: -1,
                frac: 1 << 30
            }),
            -0.75
        );
    }

    #[test]
    fn travel_is_the_difference_from_where_the_axis_stood() {
        let mut devices = devices();
        // Axes 0, 1 and 3 are in the report: the wheel moved one notch towards the person.
        let report = [whole(400), whole(300), whole(45)];
        assert_eq!(
            devices.scrolled(9, &[0b1011], &report),
            Some(Wheel::Lines(0., -1.))
        );
        // The same place again is no travel.
        assert_eq!(devices.scrolled(9, &[0b1011], &report), None);
        // Half a notch back, and a quarter sideways in the same report.
        let report = [
            whole(-30),
            Fp3232 {
                integral: 37,
                frac: 1 << 31,
            },
        ];
        assert_eq!(
            devices.scrolled(9, &[0b1100], &report),
            Some(Wheel::Lines(0.25, 0.5))
        );
    }

    #[test]
    fn a_report_that_carries_no_scrolling_axis_is_no_wheel() {
        let mut devices = devices();
        assert_eq!(devices.scrolled(9, &[0b11], &[whole(5), whole(6)]), None);
        assert_eq!(
            devices.scrolled(4, &[0b1000], &[whole(90)]),
            None,
            "a device never read"
        );
        // A report shorter than its mask says is read as far as it goes.
        assert_eq!(devices.scrolled(9, &[0b1011], &[whole(1)]), None);
    }

    #[test]
    fn a_device_not_read_yet_is_a_mouse_and_a_touch_surface_moves_no_pointer() {
        let devices = devices();
        assert_eq!(devices.kind(9), Kind::Mouse);
        assert_eq!(devices.kind(77), Kind::Mouse);
        assert_eq!(Kind::Touch.pointer(), None);
        assert_eq!(Kind::Eraser.pointer(), Some(PointerKind::Pen(Tool::Eraser)));
    }
}
