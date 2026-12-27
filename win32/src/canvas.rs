//! Memory in which a picture is handed to the system.

use crate::Window;
use std::{
    ptr::{null, null_mut},
    slice::from_raw_parts_mut,
};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC,
    SRCCOPY, SelectObject, ValidateRect,
};

/// A picture of physical pixels, `0xAARRGGBB` and premultiplied, that is drawn here and shown by the system.
pub struct Canvas {
    size: (u32, u32),
    /// How many pixels there are.
    count: usize,
    dc: HDC,
    bitmap: HBITMAP,
    /// What the device had before the picture.
    before: HGDIOBJ,
    bits: *mut u32,
}

impl Canvas {
    /// Room for a picture of `size`, all of it zero. `None` where the system has none, or the picture has no size.
    pub fn new(size: (u32, u32)) -> Option<Self> {
        let count = usize::try_from(u64::from(size.0) * u64::from(size.1)).ok()?;
        // SAFETY: a picture of the size said, and a device for it, are made here and freed as this is dropped. The
        // structure lives through the call.
        unsafe {
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: i32::try_from(size.0).ok()?,
                // From the top down.
                biHeight: -i32::try_from(size.1).ok()?,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..info.bmiHeader
            };
            let dc = CreateCompatibleDC(null_mut());
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            Some(Self {
                size,
                count,
                dc,
                bitmap,
                before: SelectObject(dc, bitmap),
                bits: bits.cast(),
            })
        }
    }

    /// How large the picture is.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// To draw into, row by row from the top. What was drawn before is there, and was shown as it was.
    pub fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: the memory has that many pixels of four bytes in rows without a gap, and lasts as long as this value,
        // which is borrowed. The system is done with what it was told to show.
        unsafe {
            GdiFlush();
            from_raw_parts_mut(self.bits, self.count)
        }
    }

    /// The device the system has the picture from.
    pub(crate) fn dc(&self) -> HDC {
        self.dc
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: what was made above, which nothing else has.
        unsafe {
            SelectObject(self.dc, self.before);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

impl Window {
    /// Shows these `parts` of a picture where they are in the content: of each its left, top, right and bottom edge, in
    /// pixels. Nothing waits to be painted after it.
    pub fn show_pixels(&self, canvas: &Canvas, parts: impl IntoIterator<Item = [u32; 4]>) {
        let hwnd = self.hwnd();
        // SAFETY: requests about a window by its number, whose device is given back, and about a picture that outlives
        // them: before that is drawn into again or freed they are carried out.
        unsafe {
            let dc = GetDC(hwnd);
            for part in parts {
                let [x, y, right, bottom] = part.map(|edge| edge as i32);
                BitBlt(dc, x, y, right - x, bottom - y, canvas.dc, x, y, SRCCOPY);
            }
            ReleaseDC(hwnd, dc);
            ValidateRect(hwnd, null());
        }
    }
}
