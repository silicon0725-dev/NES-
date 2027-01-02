//! Minimal Xlib/XRender ARGB window provider used by the Linux WGPU surface.
#![allow(missing_docs)] // FFI adapter API is documented at the public surface.
use crate::BackendError;
use std::ffi::{c_char, c_int, c_long, c_short, c_uint, c_ulong, c_void, CStr};
use std::ptr::{self, NonNull};
type Xid = c_ulong;
#[repr(C)]
struct VisualInfo {
    visual: *mut c_void,
    visual_id: Xid,
    screen: c_int,
    depth: c_int,
    class: c_int,
    red_mask: c_ulong,
    green_mask: c_ulong,
    blue_mask: c_ulong,
    colormap_size: c_int,
    bits_per_rgb: c_int,
}
#[repr(C)]
struct Attributes {
    background_pixmap: c_ulong,
    background_pixel: c_ulong,
    border_pixmap: c_ulong,
    border_pixel: c_ulong,
    bit_gravity: c_int,
    win_gravity: c_int,
    backing_store: c_int,
    backing_planes: c_ulong,
    backing_pixel: c_ulong,
    save_under: c_int,
    event_mask: c_long,
    do_not_propagate_mask: c_long,
    override_redirect: c_int,
    colormap: Xid,
    cursor: Xid,
}
#[repr(C)]
struct Direct {
    red_shift: c_short,
    red_mask: c_short,
    green_shift: c_short,
    green_mask: c_short,
    blue_shift: c_short,
    blue_mask: c_short,
    alpha_shift: c_short,
    alpha_mask: c_short,
}
#[repr(C)]
struct PictureFormat {
    id: Xid,
    kind: c_int,
    depth: c_int,
    direct: Direct,
    colormap: Xid,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct ClientMessage {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: Xid,
    message_type: Xid,
    format: c_int,
    data: [c_long; 5],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct ButtonEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: Xid,
    root: Xid,
    subwindow: Xid,
    time: c_ulong,
    x: c_int,
    y: c_int,
    root_x: c_int,
    root_y: c_int,
    state: c_uint,
    button: c_uint,
    same_screen: c_int,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct MotionEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: Xid,
    root: Xid,
    subwindow: Xid,
    time: c_ulong,
    x: c_int,
    y: c_int,
    root_x: c_int,
    root_y: c_int,
    state: c_uint,
    is_hint: c_char,
    same_screen: c_int,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct CrossingEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: Xid,
    root: Xid,
    subwindow: Xid,
    time: c_ulong,
    x: c_int,
    y: c_int,
    root_x: c_int,
    root_y: c_int,
    mode: c_int,
    detail: c_int,
    same_screen: c_int,
    focus: c_int,
    state: c_uint,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct EventHeader {
    kind: c_int,
}
#[repr(C)]
union Event {
    header: EventHeader,
    client: ClientMessage,
    button: ButtonEvent,
    motion: MotionEvent,
    crossing: CrossingEvent,
    pad: [c_long; 24],
}
#[repr(C)]
struct SizeHints {
    flags: c_long,
    position: [c_int; 2],
    size: [c_int; 2],
    min_size: [c_int; 2],
    max_size: [c_int; 2],
    resize_inc: [c_int; 2],
    min_aspect: [c_int; 2],
    max_aspect: [c_int; 2],
    base_size: [c_int; 2],
    gravity: c_int,
}
const CLIENT_MESSAGE: c_int = 33;
const EXPOSE: c_int = 12;
const EXPOSURE_MASK: c_long = 1 << 15;
const BUTTON_PRESS: c_int = 4;
const BUTTON_RELEASE: c_int = 5;
const MOTION_NOTIFY: c_int = 6;
const BUTTON_MASK: c_long = 1 << 2;
pub const BUTTON1_STATE_MASK: c_uint = 1 << 8;
const BUTTON_RELEASE_MASK: c_long = 1 << 3;
const POINTER_MOTION_MASK: c_long = 1 << 6;
const ENTER_NOTIFY: c_int = 7;
const LEAVE_NOTIFY: c_int = 8;
const ENTER_WINDOW_MASK: c_long = 1 << 4;
const LEAVE_WINDOW_MASK: c_long = 1 << 5;
const POINTER_EVENTS: c_long =
    BUTTON_MASK | BUTTON_RELEASE_MASK | POINTER_MOTION_MASK | ENTER_WINDOW_MASK | LEAVE_WINDOW_MASK;
// Standard X11 cursorfont glyphs (XC_hand2 and XC_fleur).
const HAND_CURSOR: c_uint = 60;
const MOVE_CURSOR: c_uint = 52;
const MIN_SIZE: c_long = 1 << 4;
const XA_ATOM: Xid = 4;
const XA_CARDINAL: Xid = 6;
const USER_POSITION: c_long = 1;
const WIN_GRAVITY: c_long = 1 << 9;
const STATIC_GRAVITY: c_int = 10;
const WM_EVENT_MASK: c_long = (1 << 19) | (1 << 20);
// StaticGravity keeps the requested origin relative to the client, not its frame.
const CLIENT_MOVE_FLAGS: c_long = STATIC_GRAVITY as c_long | (1 << 8) | (1 << 9) | (1 << 12);
#[link(name = "X11")]
extern "C" {
    fn XOpenDisplay(n: *const c_char) -> *mut c_void;
    fn XCloseDisplay(d: *mut c_void) -> c_int;
    fn XDefaultScreen(d: *mut c_void) -> c_int;
    fn XDisplayWidth(d: *mut c_void, screen: c_int) -> c_int;
    fn XDisplayHeight(d: *mut c_void, screen: c_int) -> c_int;
    fn XRootWindow(d: *mut c_void, s: c_int) -> Xid;
    fn XGetVisualInfo(
        d: *mut c_void,
        m: c_long,
        t: *mut VisualInfo,
        n: *mut c_int,
    ) -> *mut VisualInfo;
    fn XFree(p: *mut c_void) -> c_int;
    fn XCreateColormap(d: *mut c_void, w: Xid, v: *mut c_void, a: c_int) -> Xid;
    fn XFreeColormap(d: *mut c_void, cmap: Xid) -> c_int;
    fn XDestroyWindow(d: *mut c_void, w: Xid) -> c_int;
    fn XCreateWindow(
        d: *mut c_void,
        p: Xid,
        x: c_int,
        y: c_int,
        w: c_uint,
        h: c_uint,
        b: c_uint,
        depth: c_int,
        class: c_uint,
        v: *mut c_void,
        m: c_ulong,
        a: *mut Attributes,
    ) -> Xid;
    fn XStoreName(d: *mut c_void, w: Xid, n: *const c_char) -> c_int;
    fn XInternAtom(d: *mut c_void, n: *const c_char, only: c_int) -> Xid;
    fn XSetWMProtocols(d: *mut c_void, w: Xid, p: *mut Xid, n: c_int) -> c_int;
    fn XCheckTypedWindowEvent(d: *mut c_void, w: Xid, k: c_int, e: *mut Event) -> c_int;
    fn XCheckMaskEvent(d: *mut c_void, mask: c_long, e: *mut Event) -> c_int;
    fn XMapWindow(d: *mut c_void, w: Xid) -> c_int;
    fn XTranslateCoordinates(
        d: *mut c_void,
        src: Xid,
        dst: Xid,
        x: c_int,
        y: c_int,
        out_x: *mut c_int,
        out_y: *mut c_int,
        child: *mut Xid,
    ) -> c_int;
    fn XGetWindowProperty(
        d: *mut c_void,
        w: Xid,
        property: Xid,
        offset: c_long,
        length: c_long,
        delete: c_int,
        requested_type: Xid,
        actual_type: *mut Xid,
        format: *mut c_int,
        count: *mut c_ulong,
        remaining: *mut c_ulong,
        data: *mut *mut u8,
    ) -> c_int;
    fn XMoveWindow(d: *mut c_void, w: Xid, x: c_int, y: c_int) -> c_int;
    fn XWithdrawWindow(d: *mut c_void, w: Xid, s: c_int) -> c_int;
    fn XSelectInput(d: *mut c_void, w: Xid, mask: c_long) -> c_int;
    fn XChangeProperty(
        d: *mut c_void,
        w: Xid,
        p: Xid,
        kind: Xid,
        format: c_int,
        mode: c_int,
        data: *const u8,
        n: c_int,
    ) -> c_int;
    fn XCreateFontCursor(d: *mut c_void, shape: c_uint) -> Xid;
    fn XDefineCursor(d: *mut c_void, w: Xid, cursor: Xid) -> c_int;
    fn XUndefineCursor(d: *mut c_void, w: Xid) -> c_int;
    fn XFreeCursor(d: *mut c_void, cursor: Xid) -> c_int;
    #[cfg(test)]
    fn XSync(d: *mut c_void, discard: c_int) -> c_int;
    fn XFlush(d: *mut c_void) -> c_int;
    fn XGetGeometry(
        d: *mut c_void,
        w: Xid,
        r: *mut Xid,
        x: *mut c_int,
        y: *mut c_int,
        ww: *mut c_uint,
        hh: *mut c_uint,
        b: *mut c_uint,
        depth: *mut c_uint,
    ) -> c_int;
    fn XGetWMNormalHints(d: *mut c_void, w: Xid, h: *mut SizeHints, supplied: *mut c_long)
        -> c_int;
    fn XSetWMNormalHints(d: *mut c_void, w: Xid, h: *mut SizeHints);
    fn XIconifyWindow(d: *mut c_void, w: Xid, s: c_int) -> c_int;
    fn XSendEvent(d: *mut c_void, w: Xid, p: c_int, mask: c_long, e: *mut Event) -> c_int;
}
#[link(name = "Xext")]
extern "C" {
    fn XShapeQueryExtension(d: *mut c_void, event: *mut c_int, error: *mut c_int) -> c_int;
    fn XShapeQueryVersion(d: *mut c_void, major: *mut c_int, minor: *mut c_int) -> c_int;
    fn XShapeCombineRectangles(
        d: *mut c_void,
        w: Xid,
        dest: c_int,
        x: c_int,
        y: c_int,
        rects: *const c_void,
        n: c_int,
        op: c_int,
        order: c_int,
    );
    fn XShapeCombineMask(
        d: *mut c_void,
        w: Xid,
        dest: c_int,
        x: c_int,
        y: c_int,
        pixmap: Xid,
        op: c_int,
    );

}
#[link(name = "Xrender")]
extern "C" {
    fn XRenderQueryExtension(d: *mut c_void, e: *mut c_int, er: *mut c_int) -> c_int;
    fn XRenderFindVisualFormat(d: *mut c_void, v: *mut c_void) -> *const PictureFormat;
}
struct Display(NonNull<c_void>);
impl Drop for Display {
    fn drop(&mut self) {
        unsafe {
            XCloseDisplay(self.0.as_ptr());
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct LeftPress {
    pub x: i32,
    pub y: i32,
    pub root_x: i32,
    pub root_y: i32,
    pub time: c_ulong,
}
#[derive(Clone, Copy, Debug)]
pub enum PointerEvent {
    Press(LeftPress),
    Leave,
    Enter {
        x: i32,
        y: i32,
    },
    Release {
        x: i32,
        y: i32,
        root_x: i32,
        root_y: i32,
        time: c_ulong,
    },
    Motion {
        x: i32,
        y: i32,
        root_x: i32,
        root_y: i32,
        state: c_uint,
        time: c_ulong,
    },
}
/// Window-local pointer shapes. Default inherits the parent cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowCursor {
    Default,
    Hand,
    Move,
}
#[derive(Clone, Copy, Debug)]
pub enum WindowDrag {
    Move,
    ResizeBottomRight,
}
fn moveresize_payload(press: LeftPress, op: WindowDrag) -> [c_long; 5] {
    let direction = match op {
        WindowDrag::Move => 8,
        WindowDrag::ResizeBottomRight => 4,
    };
    [
        press.root_x as c_long,
        press.root_y as c_long,
        direction,
        1, // initiating button
        1, // EWMH source indication: normal application
    ]
}

/// Hidden X11 window using a 32-bit ARGB TrueColor visual.
pub struct ArgbWindow {
    display: Display,
    id: Xid,
    alpha: u16,
    screen: c_int,
    root: Xid,
    protocols: Xid,
    delete: Xid,
    maximized: std::cell::Cell<bool>,
    colormap: Xid,
    cursor: std::cell::Cell<WindowCursor>,
    hand_cursor: std::cell::Cell<Xid>,
    move_cursor: std::cell::Cell<Xid>,
    wm_move: Option<Xid>,
}
impl Drop for ArgbWindow {
    fn drop(&mut self) {
        unsafe {
            XDestroyWindow(self.d(), self.id);
            for cursor in [self.hand_cursor.get(), self.move_cursor.get()] {
                if cursor != 0 {
                    XFreeCursor(self.d(), cursor);
                }
            }
            XFreeColormap(self.d(), self.colormap);
            XFlush(self.d());
        }
    }
}
// Keep as much of the client visible as possible when a work area is smaller
// than the window plus the preferred margins.
fn bottom_right_origin(area: [i32; 4], window: [u32; 2], margin: u16) -> (i32, i32) {
    let [x, y, width, height] = area;
    let [w, h] = window;
    let inset = i64::from(margin);
    let place = |start: i32, span: i32, size: u32| {
        let offset = (i64::from(span) - i64::from(size) - inset).max(0);
        (i64::from(start) + offset).min(i64::from(i32::MAX)) as i32
    };
    (place(x, width, w), place(y, height, h))
}

impl ArgbWindow {
    pub fn open(title: &CStr, width: u32, height: u32) -> Result<Self, BackendError> {
        let fail = |s: &str| BackendError::X11Window(s.into());
        if width == 0 || height == 0 || width > 65535 || height > 65535 {
            return Err(fail("window dimensions must fit nonzero X11 CARD16 fields"));
        }
        unsafe {
            let display = Display(
                NonNull::new(XOpenDisplay(ptr::null()))
                    .ok_or_else(|| fail("cannot open DISPLAY"))?,
            );
            let d = display.0.as_ptr();
            let (mut ev, mut er) = (0, 0);
            if XRenderQueryExtension(d, &mut ev, &mut er) == 0 {
                return Err(fail("XRender extension unavailable"));
            }
            let screen = XDefaultScreen(d);
            let root = XRootWindow(d, screen);
            let mut t: VisualInfo = std::mem::zeroed();
            t.screen = screen;
            t.depth = 32;
            t.class = 4;
            let mut count = 0;
            let infos = XGetVisualInfo(d, (1 << 1) | (1 << 2) | (1 << 3), &mut t, &mut count);
            let mut selected = None;
            if !infos.is_null() {
                for i in 0..count as usize {
                    let v = (*infos.add(i)).visual;
                    let f = XRenderFindVisualFormat(d, v);
                    if let Some(f) = f.as_ref() {
                        if f.kind == 1
                            && [
                                f.direct.red_shift,
                                f.direct.red_mask,
                                f.direct.green_shift,
                                f.direct.green_mask,
                                f.direct.blue_shift,
                                f.direct.blue_mask,
                                f.direct.alpha_shift,
                                f.direct.alpha_mask,
                            ] == [16, 255, 8, 255, 0, 255, 24, 255]
                        {
                            selected = Some((v, f.direct.alpha_mask as u16));
                            break;
                        }
                    }
                }
                XFree(infos.cast());
            }
            let (v, alpha) =
                selected.ok_or_else(|| fail("no XRender ARGB8888 visual on default screen"))?;
            let cmap = XCreateColormap(d, root, v, 0);
            if cmap == 0 {
                return Err(fail("XCreateColormap failed"));
            }
            let mut attrs: Attributes = std::mem::zeroed();
            attrs.colormap = cmap;
            attrs.border_pixel = 0;
            attrs.event_mask =
                BUTTON_MASK | BUTTON_RELEASE_MASK | POINTER_MOTION_MASK | EXPOSURE_MASK;
            let id = XCreateWindow(
                d,
                root,
                0,
                0,
                width,
                height,
                0,
                32,
                1,
                v,
                (1 << 1) | (1 << 3) | (1 << 11) | (1 << 13),
                &mut attrs,
            );
            if id == 0 {
                return Err(fail("XCreateWindow failed"));
            }
            XStoreName(d, id, title.as_ptr());
            let protocols = XInternAtom(d, c"WM_PROTOCOLS".as_ptr(), 0);
            let mut delete = XInternAtom(d, c"WM_DELETE_WINDOW".as_ptr(), 0);
            if protocols == 0 || delete == 0 || XSetWMProtocols(d, id, &mut delete, 1) == 0 {
                return Err(fail("cannot register WM_DELETE_WINDOW"));
            }
            let wm_move = Self::supported_wm_move(d, root);
            XFlush(d);
            Ok(Self {
                display,
                id,
                alpha,
                screen,
                root,
                protocols,
                delete,
                maximized: std::cell::Cell::new(false),
                colormap: cmap,
                cursor: std::cell::Cell::new(WindowCursor::Default),
                hand_cursor: std::cell::Cell::new(0),
                move_cursor: std::cell::Cell::new(0),
                wm_move,
            })
        }
    }
    fn d(&self) -> *mut c_void {
        self.display.0.as_ptr()
    }
    pub fn show(&self) {
        unsafe {
            XMapWindow(self.d(), self.id);
            XFlush(self.d());
        }
    }
    pub fn listen_for_exposure(&self) {
        unsafe {
            XSelectInput(self.d(), self.id, POINTER_EVENTS | EXPOSURE_MASK);
            XFlush(self.d());
        }
    }
    /// Set the window cursor, lazily allocating and reusing X11 resources.
    pub fn set_cursor(&self, shape: WindowCursor) {
        if self.cursor.get() == shape {
            return;
        }
        unsafe {
            let (slot, glyph) = match shape {
                WindowCursor::Default => {
                    XUndefineCursor(self.d(), self.id);
                    self.cursor.set(shape);
                    XFlush(self.d());
                    return;
                }
                WindowCursor::Hand => (&self.hand_cursor, HAND_CURSOR),
                WindowCursor::Move => (&self.move_cursor, MOVE_CURSOR),
            };
            let mut cursor = slot.get();
            if cursor == 0 {
                cursor = XCreateFontCursor(self.d(), glyph);
                if cursor == 0 {
                    return;
                }
                slot.set(cursor);
            }
            XDefineCursor(self.d(), self.id, cursor);
            self.cursor.set(shape);
            XFlush(self.d());
        }
    }
    pub fn poll_exposed(&self) -> bool {
        let mut e = Event { pad: [0; 24] };
        let mut exposed = false;
        unsafe {
            while XCheckTypedWindowEvent(self.d(), self.id, EXPOSE, &mut e) != 0 {
                exposed = true;
            }
        }
        exposed
    }
    pub fn xid(&self) -> c_ulong {
        self.id
    }
    pub fn display_ptr(&self) -> *mut c_void {
        self.d()
    }
    pub fn alpha_mask(&self) -> u16 {
        self.alpha
    }
    pub fn client_size(&self) -> Result<(u32, u32), BackendError> {
        let (mut root, mut x, mut y, mut w, mut h, mut b, mut depth) = (0, 0, 0, 0, 0, 0, 0);
        if unsafe {
            XGetGeometry(
                self.d(),
                self.id,
                &mut root,
                &mut x,
                &mut y,
                &mut w,
                &mut h,
                &mut b,
                &mut depth,
            )
        } == 0
        {
            return Err(BackendError::X11Window("XGetGeometry failed".into()));
        }
        Ok((w, h))
    }
    // Read an exact number of 32-bit CARDINAL values starting at an offset
    // measured in 32-bit units. Xlib stores each result in an unsigned long.
    fn root_cardinals<const N: usize>(&self, name: &CStr, offset: c_long) -> Option<[u32; N]> {
        unsafe {
            let property = XInternAtom(self.d(), name.as_ptr(), 1);
            if property == 0 {
                return None;
            }
            let (mut kind, mut format, mut count, mut remaining) = (0, 0, 0, 0);
            let mut data = ptr::null_mut();
            let status = XGetWindowProperty(
                self.d(),
                self.root,
                property,
                offset,
                N as c_long,
                0,
                XA_CARDINAL,
                &mut kind,
                &mut format,
                &mut count,
                &mut remaining,
                &mut data,
            );
            if data.is_null() {
                return None;
            }
            let values =
                (status == 0 && kind == XA_CARDINAL && format == 32 && count == N as c_ulong)
                    .then(|| std::array::from_fn(|i| *data.cast::<c_ulong>().add(i) as u32));
            XFree(data.cast());
            values
        }
    }

    fn desktop_work_area(&self) -> Option<[i32; 4]> {
        // Some XWayland window managers publish work areas without a current
        // desktop index. The first work area still accounts for panels and docks.
        let [desktop] = self
            .root_cardinals(c"_NET_CURRENT_DESKTOP", 0)
            .unwrap_or([0]);
        let offset = c_long::try_from(u64::from(desktop) * 4).ok()?;
        // XGetWindowProperty's wire offset is limited to 32 bits.
        if u64::from(desktop) * 4 > u64::from(u32::MAX) - 3 {
            return None;
        }
        let [x, y, width, height] = self.root_cardinals(c"_NET_WORKAREA", offset)?;
        let (width, height) = (i32::try_from(width).ok()?, i32::try_from(height).ok()?);
        (width > 0 && height > 0).then_some([x as i32, y as i32, width, height])
    }

    /// Request initial placement at the lower right of the current desktop's
    /// work area. Call before the first `show`; the WM may override placement.
    pub fn place_initial_bottom_right(&self, margin: u16) -> Result<(), BackendError> {
        let (w, h) = self.client_size()?;
        let area = self.desktop_work_area().unwrap_or_else(|| unsafe {
            [
                0,
                0,
                XDisplayWidth(self.d(), self.screen),
                XDisplayHeight(self.d(), self.screen),
            ]
        });
        let (x, y) = bottom_right_origin(area, [w, h], margin);
        unsafe {
            let mut hints: SizeHints = std::mem::zeroed();
            let mut supplied = 0;
            XGetWMNormalHints(self.d(), self.id, &mut hints, &mut supplied);
            hints.flags |= USER_POSITION | WIN_GRAVITY;
            hints.position = [x, y];
            hints.gravity = STATIC_GRAVITY;
            XSetWMNormalHints(self.d(), self.id, &mut hints);
            XMoveWindow(self.d(), self.id, x, y);
            XFlush(self.d());
        }
        Ok(())
    }

    unsafe fn supported_wm_move(d: *mut c_void, root: Xid) -> Option<Xid> {
        let property = XInternAtom(d, c"_NET_SUPPORTED".as_ptr(), 1);
        let request = XInternAtom(d, c"_NET_MOVERESIZE_WINDOW".as_ptr(), 1);
        if property == 0 || request == 0 {
            return None;
        }
        let (mut kind, mut format, mut count, mut remaining) = (0, 0, 0, 0);
        let mut data = ptr::null_mut();
        let status = XGetWindowProperty(
            d,
            root,
            property,
            0,
            4096,
            0,
            XA_ATOM,
            &mut kind,
            &mut format,
            &mut count,
            &mut remaining,
            &mut data,
        );
        if data.is_null() {
            return None;
        }
        let supported = status == 0
            && kind == XA_ATOM
            && format == 32
            && count <= 4096
            && std::slice::from_raw_parts(data.cast::<Xid>(), count as usize).contains(&request);
        XFree(data.cast());
        supported.then_some(request)
    }

    /// Move to a client origin in root coordinates using EWMH when available.
    /// In legacy mode use the existing XMoveWindow coordinates (see `move_origin`).
    pub fn move_to(&self, x: i32, y: i32) {
        unsafe {
            let sent = self.wm_move.is_some_and(|message_type| {
                let mut event = Event {
                    client: ClientMessage {
                        kind: CLIENT_MESSAGE,
                        serial: 0,
                        send_event: 1,
                        display: self.d(),
                        window: self.id,
                        message_type,
                        format: 32,
                        data: [CLIENT_MOVE_FLAGS, x as c_long, y as c_long, 0, 0],
                    },
                };
                XSendEvent(self.d(), self.root, 0, WM_EVENT_MASK, &mut event) != 0
            });
            if !sent {
                XMoveWindow(self.d(), self.id, x, y);
            }
            XFlush(self.d());
        }
    }

    /// The current client origin in screen-root coordinates, excluding decorations.
    pub fn position(&self) -> Result<(i32, i32), BackendError> {
        let (mut x, mut y, mut child) = (0, 0, 0);
        if unsafe {
            XTranslateCoordinates(
                self.d(),
                self.id,
                self.root,
                0,
                0,
                &mut x,
                &mut y,
                &mut child,
            )
        } == 0
        {
            return Err(BackendError::X11Window(
                "XTranslateCoordinates failed".into(),
            ));
        }
        Ok((x, y))
    }

    /// Return the starting origin in the coordinate system used by `move_to`.
    pub fn move_origin(&self, press: LeftPress) -> Result<(i32, i32), BackendError> {
        if self.wm_move.is_some() {
            // Use the coordinates sampled at press time, not a later geometry query.
            return Ok((press.root_x - press.x, press.root_y - press.y));
        }
        let (mut root, mut x, mut y, mut w, mut h, mut border, mut depth) = (0, 0, 0, 0, 0, 0, 0);
        if unsafe {
            XGetGeometry(
                self.d(),
                self.id,
                &mut root,
                &mut x,
                &mut y,
                &mut w,
                &mut h,
                &mut border,
                &mut depth,
            )
        } == 0
        {
            return Err(BackendError::X11Window("XGetGeometry failed".into()));
        }
        Ok((x, y))
    }

    pub fn poll_close_requested(&self) -> bool {
        let mut e = Event { pad: [0; 24] };
        unsafe {
            while XCheckTypedWindowEvent(self.d(), self.id, CLIENT_MESSAGE, &mut e) != 0 {
                let m = e.client;
                if m.format == 32
                    && m.message_type == self.protocols
                    && m.data[0] as Xid == self.delete
                {
                    return true;
                }
            }
        }
        false
    }
    /// Discard pointer and exposure notifications for hosts that do not route X11 input.
    /// The Runtime still pumps close requests separately, so this prevents event buildup
    /// without pretending to provide keyboard or pointer input parity.
    pub fn discard_pointer_exposure_events(&self) {
        let mut event = Event { pad: [0; 24] };
        for kind in [BUTTON_PRESS, BUTTON_RELEASE, MOTION_NOTIFY, EXPOSE, ENTER_NOTIFY, LEAVE_NOTIFY] {
            unsafe {
                while XCheckTypedWindowEvent(self.d(), self.id, kind, &mut event) != 0 {}
            }
        }
    }

    pub fn poll_left_press(&self) -> Option<LeftPress> {
        let mut e = Event { pad: [0; 24] };
        unsafe {
            while XCheckTypedWindowEvent(self.d(), self.id, BUTTON_PRESS, &mut e) != 0 {
                let b = e.button;
                if b.button == 1 && b.same_screen != 0 && b.root == self.root {
                    return Some(LeftPress {
                        x: b.x,
                        y: b.y,
                        root_x: b.root_x,
                        root_y: b.root_y,
                        time: b.time,
                    });
                }
            }
        }
        None
    }
    pub fn poll_pointer_event(&self) -> Option<PointerEvent> {
        let mut event = Event { pad: [0; 24] };
        let mask = POINTER_EVENTS;
        unsafe {
            while XCheckMaskEvent(self.d(), mask, &mut event) != 0 {
                match event.header.kind {
                    BUTTON_PRESS => {
                        let b = event.button;
                        if b.window == self.id
                            && b.button == 1
                            && b.same_screen != 0
                            && b.root == self.root
                        {
                            return Some(PointerEvent::Press(LeftPress {
                                x: b.x,
                                y: b.y,
                                root_x: b.root_x,
                                root_y: b.root_y,
                                time: b.time,
                            }));
                        }
                    }
                    BUTTON_RELEASE => {
                        let b = event.button;
                        if b.window == self.id
                            && b.button == 1
                            && b.same_screen != 0
                            && b.root == self.root
                        {
                            return Some(PointerEvent::Release {
                                x: b.x,
                                y: b.y,
                                root_x: b.root_x,
                                root_y: b.root_y,
                                time: b.time,
                            });
                        }
                    }
                    LEAVE_NOTIFY => {
                        if event.crossing.window == self.id {
                            return Some(PointerEvent::Leave);
                        }
                    }
                    ENTER_NOTIFY => {
                        let e = event.crossing;
                        if e.window == self.id && e.same_screen != 0 && e.root == self.root {
                            return Some(PointerEvent::Enter { x: e.x, y: e.y });
                        }
                    }
                    MOTION_NOTIFY => {
                        let m = event.motion;
                        if m.window == self.id && m.same_screen != 0 && m.root == self.root {
                            return Some(PointerEvent::Motion {
                                x: m.x,
                                y: m.y,
                                root_x: m.root_x,
                                root_y: m.root_y,
                                state: m.state,
                                time: m.time,
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
        None
    }

    pub fn set_min_size(&self, w: u16, h: u16) -> Result<(), BackendError> {
        if w == 0 || h == 0 {
            return Err(BackendError::X11Window(
                "minimum size must be nonzero".into(),
            ));
        }
        unsafe {
            let mut hints: SizeHints = std::mem::zeroed();
            hints.flags = MIN_SIZE;
            hints.min_size = [w.into(), h.into()];
            XSetWMNormalHints(self.d(), self.id, &mut hints);
            XFlush(self.d());
        }
        Ok(())
    }
    pub fn minimize(&self) -> Result<(), BackendError> {
        if unsafe { XIconifyWindow(self.d(), self.id, self.screen) } == 0 {
            return Err(BackendError::X11Window("XIconifyWindow failed".into()));
        }
        unsafe {
            XFlush(self.d());
        }
        Ok(())
    }
    fn wm_state_action(
        &self,
        first: &CStr,
        second: Option<&CStr>,
        action: c_long,
    ) -> Result<(), BackendError> {
        unsafe {
            let root = XRootWindow(self.d(), self.screen);
            let atom = XInternAtom(self.d(), c"_NET_WM_STATE".as_ptr(), 0);
            let a = XInternAtom(self.d(), first.as_ptr(), 0);
            let b = second
                .map(|s| XInternAtom(self.d(), s.as_ptr(), 0))
                .unwrap_or(0);
            if atom == 0 || a == 0 {
                return Err(BackendError::X11Window(
                    "EWMH state atoms unavailable".into(),
                ));
            }
            let mut e = Event {
                client: ClientMessage {
                    kind: CLIENT_MESSAGE,
                    serial: 0,
                    send_event: 1,
                    display: self.d(),
                    window: self.id,
                    message_type: atom,
                    format: 32,
                    data: [action, a as c_long, b as c_long, 1, 0],
                },
            };
            if XSendEvent(self.d(), root, 0, (1 << 19) | (1 << 20), &mut e) == 0 {
                return Err(BackendError::X11Window(
                    "window manager rejected state request".into(),
                ));
            }
            XFlush(self.d());
        }
        Ok(())
    }
    pub fn toggle_maximized(&self) -> Result<(), BackendError> {
        let was_maximized = self.maximized.get();
        self.wm_state_action(
            c"_NET_WM_STATE_MAXIMIZED_VERT",
            Some(c"_NET_WM_STATE_MAXIMIZED_HORZ"),
            if was_maximized { 0 } else { 1 },
        )?;
        self.maximized.set(!was_maximized);
        Ok(())
    }
    pub fn hide(&self) {
        unsafe {
            XWithdrawWindow(self.d(), self.id, self.screen);
            XFlush(self.d());
        }
    }
    pub fn set_decorated(&self, decorated: bool) -> Result<(), BackendError> {
        let atom = unsafe { XInternAtom(self.d(), c"_MOTIF_WM_HINTS".as_ptr(), 0) };
        if atom == 0 {
            return Err(BackendError::X11Window(
                "Motif decoration hints unavailable".into(),
            ));
        }
        let hints: [c_long; 5] = [2, 0, if decorated { 1 } else { 0 }, 0, 0];
        unsafe {
            XChangeProperty(
                self.d(),
                self.id,
                atom,
                atom,
                32,
                0,
                hints.as_ptr().cast(),
                5,
            );
            XFlush(self.d());
        }
        Ok(())
    }
    pub fn set_always_on_top(&self, enabled: bool) -> Result<(), BackendError> {
        self.wm_state_action(c"_NET_WM_STATE_ABOVE", None, if enabled { 1 } else { 0 })
    }
    pub fn set_click_through(&self, enabled: bool) -> Result<(), BackendError> {
        let (mut event, mut error, mut major, mut minor) = (0, 0, 0, 0);
        unsafe {
            if XShapeQueryExtension(self.d(), &mut event, &mut error) == 0
                || XShapeQueryVersion(self.d(), &mut major, &mut minor) == 0
                || (major, minor) < (1, 1)
            {
                return Err(BackendError::X11Window(
                    "XShape 1.1 input regions unavailable".into(),
                ));
            }
            if enabled {
                XShapeCombineRectangles(self.d(), self.id, 2, 0, 0, ptr::null(), 0, 0, 0);
            } else {
                XShapeCombineMask(self.d(), self.id, 2, 0, 0, 0, 0);
            }
            XFlush(self.d());
        }
        Ok(())
    }
    pub fn begin_drag(&self, press: LeftPress, op: WindowDrag) -> Result<(), BackendError> {
        let (root, atom) = unsafe {
            (
                XRootWindow(self.d(), self.screen),
                XInternAtom(self.d(), c"_NET_WM_MOVERESIZE".as_ptr(), 0),
            )
        };
        if atom == 0 {
            return Err(BackendError::X11Window(
                "EWMH moveresize unavailable".into(),
            ));
        }
        unsafe {
            let mut e = Event {
                client: ClientMessage {
                    kind: CLIENT_MESSAGE,
                    serial: 0,
                    send_event: 1,
                    display: self.d(),
                    window: self.id,
                    message_type: atom,
                    format: 32,
                    data: moveresize_payload(press, op),
                },
            };
            if XSendEvent(self.d(), root, 0, (1 << 19) | (1 << 20), &mut e) == 0 {
                return Err(BackendError::X11Window(
                    "window manager rejected drag request".into(),
                ));
            }
            XFlush(self.d());
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_origin_respects_work_area_offset_and_small_desktops() {
        assert_eq!(
            bottom_right_origin([0, 32, 1920, 1048], [380, 280], 40),
            (1500, 760)
        );
        assert_eq!(
            bottom_right_origin([-1600, 24, 1600, 876], [380, 280], 40),
            (-420, 580)
        );
        assert_eq!(
            bottom_right_origin([200, 120, 300, 290], [380, 280], 40),
            (200, 120)
        );
    }
    #[test]
    fn moveresize_payload_uses_source_indication_not_press_timestamp() {
        let press = LeftPress {
            x: 12,
            y: 8,
            root_x: 712,
            root_y: 408,
            time: 0x1234_5678,
        };
        assert_eq!(
            moveresize_payload(press, WindowDrag::Move),
            [712, 408, 8, 1, 1]
        );
        assert_eq!(
            moveresize_payload(press, WindowDrag::ResizeBottomRight),
            [712, 408, 4, 1, 1]
        );
    }

    #[test]
    fn invalid_dimensions_fail_before_connecting() {
        assert!(ArgbWindow::open(c"test", 0, 64).is_err());
        assert!(ArgbWindow::open(c"test", 64, 65536).is_err());
    }
    #[test]
    #[ignore = "requires X11/XWayland display"]
    fn creates_argb_window_on_live_display() {
        let w = ArgbWindow::open(c"alpha test", 64, 48).unwrap();
        assert_eq!(w.alpha_mask(), 255);
        assert_eq!(w.client_size().unwrap(), (64, 48));
        assert!(!w.poll_close_requested());
        w.listen_for_exposure();
        w.set_cursor(WindowCursor::Hand);
        let hand = w.hand_cursor.get();
        assert_ne!(hand, 0);
        w.set_cursor(WindowCursor::Move);
        assert_ne!(w.move_cursor.get(), 0);
        assert_ne!(w.move_cursor.get(), hand);
        w.set_cursor(WindowCursor::Default);
        assert_eq!(w.cursor.get(), WindowCursor::Default);
        w.set_cursor(WindowCursor::Hand);
        assert_eq!(w.hand_cursor.get(), hand);
        // Drain server errors and check that EnterNotify is decoded by the
        // same event stream as presses, motion and releases.
        let mut event = Event {
            crossing: CrossingEvent {
                kind: ENTER_NOTIFY,
                serial: 0,
                send_event: 1,
                display: w.d(),
                window: w.id,
                root: w.root,
                subwindow: 0,
                time: 0,
                x: 17,
                y: 23,
                root_x: 17,
                root_y: 23,
                mode: 0,
                detail: 0,
                same_screen: 1,
                focus: 0,
                state: 0,
            },
        };
        unsafe {
            assert_ne!(XSendEvent(w.d(), w.id, 0, ENTER_WINDOW_MASK, &mut event), 0);
            XSync(w.d(), 0);
        }
        assert!(matches!(
            w.poll_pointer_event(),
            Some(PointerEvent::Enter { x: 17, y: 23 })
        ));

        // A WM_DELETE_WINDOW payload is only valid under WM_PROTOCOLS and
        // format 32. Exercise the actual Xlib ABI/queue, not just a predicate.
        let mut close = Event {
            client: ClientMessage {
                kind: CLIENT_MESSAGE,
                serial: 0,
                send_event: 1,
                display: w.d(),
                window: w.id,
                message_type: w.protocols,
                format: 32,
                data: [w.delete as c_long, 0, 0, 0, 0],
            },
        };
        unsafe {
            close.client.message_type = w.delete;
            assert_ne!(XSendEvent(w.d(), w.id, 0, 0, &mut close), 0);
            XSync(w.d(), 0);
        }
        assert!(!w.poll_close_requested());
        unsafe {
            close.client.message_type = w.protocols;
            close.client.format = 8;
            assert_ne!(XSendEvent(w.d(), w.id, 0, 0, &mut close), 0);
            XSync(w.d(), 0);
        }
        assert!(!w.poll_close_requested());
        unsafe {
            close.client.format = 32;
            assert_ne!(XSendEvent(w.d(), w.id, 0, 0, &mut close), 0);
            XSync(w.d(), 0);
        }
        assert!(w.poll_close_requested());
        assert!(!w.poll_close_requested());
    }
}
