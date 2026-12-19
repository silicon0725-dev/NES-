//! Fixed-size Win32 per-pixel alpha presentation (no HWND swap chain).
use super::{Point, ShowWindow, Window, SW_SHOW};
use crate::{BackendError, FrameImage};
use core::{ffi::c_void, ptr};

#[repr(C)]
struct Size {
    cx: i32,
    cy: i32,
}
#[repr(C)]
struct Blend {
    op: u8,
    flags: u8,
    opacity: u8,
    format: u8,
}
#[repr(C)]
struct BitmapInfo {
    header_size: u32,
    width: i32,
    height: i32,
    planes: u16,
    depth: u16,
    compression: u32,
    image_size: u32,
    x_ppm: i32,
    y_ppm: i32,
    colors_used: u32,
    colors_important: u32,
    color_table: [u8; 4],
}

type Handle = *mut c_void;
#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(dc: Handle) -> Handle;
    fn DeleteDC(dc: Handle) -> i32;
    fn CreateDIBSection(
        dc: Handle,
        info: *const BitmapInfo,
        usage: u32,
        bits: *mut Handle,
        section: Handle,
        offset: u32,
    ) -> Handle;
    fn SelectObject(dc: Handle, object: Handle) -> Handle;
    fn DeleteObject(object: Handle) -> i32;
}
#[link(name = "user32")]
extern "system" {
    fn UpdateLayeredWindow(
        hwnd: Handle,
        dst: Handle,
        position: *const Point,
        size: *const Size,
        src: Handle,
        origin: *const Point,
        key: u32,
        blend: *const Blend,
        flags: u32,
    ) -> i32;
}

struct Dib {
    dc: Handle,
    bitmap: Handle,
    original: Handle,
    bits: Handle,
    len: usize,
}
impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            if !self.original.is_null() {
                SelectObject(self.dc, self.original);
            }
            DeleteDC(self.dc);
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
        }
    }
}

/// A borderless, initially hidden window for frames from
/// [`crate::CommandConsumer::consume_transparent`]. No swap chain is used.
/// Open, present, pump, and destroy it on the same thread. Fixed size for now.
pub struct LayeredWindow {
    window: Window,
    dib: Dib,
    width: u32,
    height: u32,
    shown: bool,
}

impl LayeredWindow {
    /// Create a hidden fixed-size layered window; the first successful frame shows it.
    pub fn open(title: &str, width: u32, height: u32) -> Result<Self, BackendError> {
        let len = (width as u64 * height as u64)
            .checked_mul(4)
            .filter(|&n| n > 0 && n <= isize::MAX as u64 && n <= u32::MAX as u64)
            .ok_or(BackendError::InvalidImageSize { width, height })? as usize;
        let w =
            i32::try_from(width).map_err(|_| BackendError::InvalidImageSize { width, height })?;
        let h =
            i32::try_from(height).map_err(|_| BackendError::InvalidImageSize { width, height })?;
        let info = BitmapInfo {
            header_size: 40,
            width: w,
            height: -h,
            planes: 1,
            depth: 32,
            compression: 0,
            image_size: 0,
            x_ppm: 0,
            y_ppm: 0,
            colors_used: 0,
            colors_important: 0,
            color_table: [0; 4],
        };
        // The memory DC and top-down 32-bit DIB stay alive across frames.
        let dib = unsafe {
            let dc = CreateCompatibleDC(ptr::null_mut());
            if dc.is_null() {
                return Err(BackendError::NullHandle("CreateCompatibleDC"));
            }
            let mut dib = Dib {
                dc,
                bitmap: ptr::null_mut(),
                original: ptr::null_mut(),
                bits: ptr::null_mut(),
                len,
            };
            dib.bitmap = CreateDIBSection(dc, &info, 0, &mut dib.bits, ptr::null_mut(), 0);
            if dib.bitmap.is_null() || dib.bits.is_null() {
                return Err(BackendError::NullHandle("CreateDIBSection"));
            }
            let original = SelectObject(dc, dib.bitmap);
            if original.is_null() || original as isize == -1 {
                return Err(BackendError::NullHandle("SelectObject"));
            }
            dib.original = original;
            dib
        };
        let window = Window::open_impl(title, width, height, true)?;
        Ok(Self {
            window,
            dib,
            width,
            height,
            shown: false,
        })
    }

    /// Upload tightly packed, top-down premultiplied RGBA8. Does not multiply alpha again.
    pub fn present(&mut self, image: &FrameImage) -> Result<(), BackendError> {
        if (image.width, image.height) != (self.width, self.height) {
            return Err(BackendError::ConfigMismatch(
                "layered window and frame dimensions differ".into(),
            ));
        }
        if image.rgba.len() != self.dib.len {
            return Err(BackendError::PixelBufferSize {
                expected: self.dib.len,
                actual: image.rgba.len(),
            });
        }
        // CreateDIBSection supplies writable storage for exactly width*height*4 bytes.
        let bgra =
            unsafe { core::slice::from_raw_parts_mut(self.dib.bits.cast::<u8>(), self.dib.len) };
        for (src, dst) in image.rgba.chunks_exact(4).zip(bgra.chunks_exact_mut(4)) {
            dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
        }
        let size = Size {
            cx: self.width as i32,
            cy: self.height as i32,
        };
        let origin = Point { x: 0, y: 0 };
        let blend = Blend {
            op: 0,
            flags: 0,
            opacity: 255,
            format: 1,
        }; // AC_SRC_OVER / AC_SRC_ALPHA
        let hwnd = self.window.hwnd();
        if unsafe {
            UpdateLayeredWindow(
                hwnd,
                ptr::null_mut(),
                ptr::null(),
                &size,
                self.dib.dc,
                &origin,
                0,
                &blend,
                2,
            )
        } == 0
        {
            return Err(BackendError::Io(format!(
                "UpdateLayeredWindow: {}",
                std::io::Error::last_os_error()
            )));
        }
        if !self.shown {
            unsafe { ShowWindow(hwnd, SW_SHOW) };
            self.shown = true;
        }
        Ok(())
    }

    /// Process Win32 messages; false means the host should stop presenting.
    pub fn pump(&self) -> bool {
        self.window.pump()
    }
}
