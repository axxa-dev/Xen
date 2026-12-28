//! An input method that composes what it is told to, for `bench/compose.py`, and says what it is told of the field that is
//! written in. Nothing of the engine is in it.
//!
//! It says `field HINT PURPOSE` with the numbers of the protocol once a field is written in, and `none` once none is. It
//! reads one command to a line: `compose TEXT` shows what is being composed, and `settle TEXT` puts that in instead.
use std::{
    io::BufRead,
    sync::atomic::{AtomicU32, Ordering},
};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_registry::{self, WlRegistry},
        wl_seat::WlSeat,
    },
};
use wayland_protocols_misc::zwp_input_method_v2::client::{
    zwp_input_method_manager_v2::ZwpInputMethodManagerV2,
    zwp_input_method_v2::{self, ZwpInputMethodV2},
};

/// How often it was told something whole: what it says answers that.
static TOLD: AtomicU32 = AtomicU32::new(0);

#[derive(Default)]
struct State {
    /// The field, by its hint and its purpose: as it was said last, and as it is with the next word.
    field: Option<(u32, u32)>,
    next: Option<(u32, u32)>,
}

impl Dispatch<ZwpInputMethodV2, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwpInputMethodV2,
        event: zwp_input_method_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_input_method_v2::Event;
        match event {
            Event::Activate => state.next = Some((0, 0)),
            Event::Deactivate => state.next = None,
            Event::ContentType { hint, purpose } => {
                state.next = Some((
                    hint.into_result().map_or(0, |hint| hint.bits()),
                    purpose.into_result().map_or(0, Into::into),
                ));
            }
            Event::Done => {
                TOLD.fetch_add(1, Ordering::Relaxed);
                if state.field != state.next {
                    state.field = state.next;
                    match state.field {
                        Some((hint, purpose)) => println!("field {hint} {purpose}"),
                        None => println!("none"),
                    }
                }
            }
            Event::Unavailable => {
                println!("unavailable");
                std::process::exit(1);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ZwpInputMethodManagerV2);

fn main() {
    let connection = Connection::connect_to_env().unwrap();
    let (globals, mut queue) = registry_queue_init::<State>(&connection).unwrap();
    let handle = queue.handle();
    let seat: WlSeat = globals.bind(&handle, 1..=1, ()).unwrap();
    let manager: ZwpInputMethodManagerV2 = globals.bind(&handle, 1..=1, ()).unwrap();
    let method = manager.get_input_method(&seat, &handle, ());
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            match line.split_once(' ') {
                Some(("compose", text)) => {
                    let end = text.len() as i32;
                    method.set_preedit_string(text.to_owned(), end, end);
                }
                Some(("settle", text)) => method.commit_string(text.to_owned()),
                _ => continue,
            }
            method.commit(TOLD.load(Ordering::Relaxed));
            connection.flush().unwrap();
        }
        std::process::exit(0);
    });
    let mut state = State::default();
    queue.roundtrip(&mut state).unwrap();
    println!("ready");
    while queue.blocking_dispatch(&mut state).is_ok() {}
}
