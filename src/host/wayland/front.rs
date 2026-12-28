//! Who may come to the front: the compositor's tokens (`xdg-activation`, D-0061).
use super::{
    Key, Native, State,
    seat::{Deed, find},
};
use crate::{Handover, handover::Wish};
use std::sync::{Arc, Mutex, PoisonError};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop, protocol::wl_surface::WlSurface,
};
use wayland_protocols::xdg::activation::v1::client::{
    xdg_activation_token_v1::{self, XdgActivationTokenV1},
    xdg_activation_v1::XdgActivationV1,
};

/// Whom a token is for.
pub(super) enum For {
    /// A window of this run.
    Window(Key),
    /// Another program.
    Program(Mutex<Option<Wish>>),
}

/// A token that was asked for, and the window that what it follows from was done in. Whether that one has the keyboard some
/// compositors ask when the token is used, so it goes no sooner, also if the application has closed it.
pub(super) type Awaited = (XdgActivationTokenV1, Arc<Native>);

impl State {
    /// Asks the compositor to bring the window forward, by what another program was given for it, or by what the person
    /// did last in this one. It decides.
    pub(super) fn come_forward(&mut self, window: &Native, by: Option<Handover>) {
        match (&self.services.activation, by) {
            (Some(activation), Some(by)) => activation.activate(by.as_str().into(), window.wl()),
            _ => self.ask_token(
                For::Window(Key(window.key)),
                self.latest().as_ref(),
                window.wl(),
            ),
        }
    }

    /// Asks the compositor to mark the window as one that wants to be looked at: a token that follows nothing does
    /// that, and no more.
    pub(super) fn mark(&mut self, window: &Native) {
        self.ask_token(For::Window(Key(window.key)), None, window.wl());
    }

    /// Lets another program come forward, by what the person did last in this one.
    pub(super) fn let_forward(&mut self, wish: Wish) {
        if let Some(deed) = self.latest()
            && let Some(place) = self.place_of(&deed)
        {
            let program = For::Program(Mutex::new(Some(wish)));
            self.ask_token(program, Some(&deed), &place);
        }
    }

    /// Asks for a token that follows from `deed`. Whoever asks is where that was done, and else the window at `here`: most
    /// compositors take what was done for a reason only from there.
    fn ask_token(&mut self, whose: For, deed: Option<&Deed>, here: &WlSurface) {
        let Some(activation) = &self.services.activation else {
            return;
        };
        let token = activation.get_activation_token(&self.services.queue, whose);
        if let Some(deed) = deed {
            token.set_serial(deed.serial, &deed.seat);
        }
        let from = deed.and_then(|deed| self.place_of(deed));
        token.set_surface(from.as_ref().unwrap_or(here));
        token.commit();
        if let Some(on) = deed.and_then(|deed| deed.on)
            && let Some(own) = find(&self.windows, on.window)
        {
            self.awaited.push((token, own.window.clone()));
        }
    }
}

impl Dispatch<XdgActivationTokenV1, For> for State {
    fn event(
        state: &mut Self,
        token: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        whose: &For,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let xdg_activation_token_v1::Event::Done { token: granted } = event else {
            return;
        };
        match whose {
            For::Window(key) => {
                if let Some((own, services, _)) = state.window(key.0)
                    && let Some(activation) = &services.activation
                {
                    activation.activate(granted, own.window.wl());
                }
            }
            For::Program(wish) => {
                let wish = wish.lock().unwrap_or_else(PoisonError::into_inner).take();
                if let Some(wish) = wish {
                    wish.settle(Handover::from_text(&granted));
                }
            }
        }
        token.destroy();
        state.awaited.retain(|(one, _)| one != token);
    }
}

delegate_noop!(State: XdgActivationV1);
