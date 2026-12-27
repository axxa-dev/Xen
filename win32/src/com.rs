//! Objects for COM, written out by hand: a table of functions, and a count of who holds the object.

use std::{
    ffi::c_void,
    ptr::null_mut,
    sync::atomic::{
        AtomicU32,
        Ordering::{AcqRel, Acquire},
    },
};
use windows_sys::{
    Win32::Foundation::{E_NOINTERFACE, S_OK},
    core::{GUID, HRESULT},
};

const UNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_C000_000000000046);

/// What an object is, beside being one.
pub(crate) trait Interface: Sized + 'static {
    /// The interface's name.
    const NAME: GUID;
    /// Its functions after the three that every object has, in the order COM fixes, laid out as in C.
    type Functions: 'static;
    const TABLE: &'static Table<Self>;
}

/// All functions of an object, in the order COM fixes.
#[repr(C)]
pub(crate) struct Table<T: Interface> {
    query: unsafe extern "system" fn(*mut Object<T>, *const GUID, *mut *mut c_void) -> HRESULT,
    hold: unsafe extern "system" fn(*mut Object<T>) -> u32,
    release: unsafe extern "system" fn(*mut Object<T>) -> u32,
    own: T::Functions,
}

/// An object: COM reads the table through its first field.
#[repr(C)]
pub(crate) struct Object<T: Interface> {
    table: *const Table<T>,
    holders: AtomicU32,
    pub(crate) is: T,
}

impl<T: Interface> Table<T> {
    pub(crate) const fn new(own: T::Functions) -> Self {
        Self {
            query: query::<T>,
            hold: hold::<T>,
            release: release::<T>,
            own,
        }
    }
}

impl<T: Interface> Object<T> {
    /// Makes one, which its caller holds.
    pub(crate) fn new(is: T) -> *mut Self {
        Box::into_raw(Box::new(Self {
            table: T::TABLE,
            holders: AtomicU32::new(1),
            is,
        }))
    }

    /// How many hold it.
    pub(crate) fn holders(&self) -> u32 {
        self.holders.load(Acquire)
    }
}

unsafe extern "system" fn query<T: Interface>(
    this: *mut Object<T>,
    interface: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: COM passes the object, an interface's name and a place for the answer.
    unsafe {
        let wanted = &*interface;
        let same = |name: GUID| {
            (name.data1, name.data2, name.data3, name.data4)
                == (wanted.data1, wanted.data2, wanted.data3, wanted.data4)
        };
        if same(UNKNOWN) || same(T::NAME) {
            hold(this);
            *out = this.cast();
            S_OK
        } else {
            *out = null_mut();
            E_NOINTERFACE
        }
    }
}

/// Holds the object as well.
///
/// # Safety
/// `this` is an object that somebody holds.
pub(crate) unsafe extern "system" fn hold<T: Interface>(this: *mut Object<T>) -> u32 {
    // SAFETY: as the caller says.
    unsafe { (*this).holders.fetch_add(1, AcqRel) + 1 }
}

/// Lets go of the object. Its last holder frees it.
///
/// # Safety
/// `this` is an object that the caller holds, and no more from here on.
pub(crate) unsafe extern "system" fn release<T: Interface>(this: *mut Object<T>) -> u32 {
    // SAFETY: as the caller says; what the last holder frees is what `Object::new` allocated.
    unsafe {
        let left = (*this).holders.fetch_sub(1, AcqRel) - 1;
        if left == 0 {
            drop(Box::from_raw(this));
        }
        left
    }
}
