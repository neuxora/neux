//! Native Win32 `WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP` window host for Neux Dock.
//!
//! Creates Lucent-Obsidian v3 style layered DirectComposition windows with
//! `SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA)` so dynamic `WS_EX_TRANSPARENT`
//! toggling passes clicks cleanly to windows behind while DirectComposition renders
//! full per-pixel `PreMultiplied` alpha without clipping shadows or hover previews.

use std::cell::RefCell;

use crate::popups::PopupKey;

/// Mouse button reported by [`NativeEvent::MouseUp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeMouseButton {
    Left,
    Right,
    Middle,
}

/// Events delivered from native Win32 dock/popup/preview windows to the Dock loop.
#[derive(Debug, Clone, PartialEq)]
pub enum NativeEvent {
    CursorMoved { hwnd: isize, x_px: f32, y_px: f32 },
    CursorLeft { hwnd: isize },
    MouseDown { hwnd: isize, button: NativeMouseButton },
    MouseUp { hwnd: isize, button: NativeMouseButton },
    MouseWheel { hwnd: isize, delta_lines: f32 },
    FocusLost { hwnd: isize },
    Key { hwnd: isize, key: PopupKey },
    Paint { hwnd: isize },
}

impl NativeEvent {
    /// The window this event happened in.
    pub fn hwnd(&self) -> isize {
        match *self {
            Self::CursorMoved { hwnd, .. }
            | Self::CursorLeft { hwnd }
            | Self::MouseDown { hwnd, .. }
            | Self::MouseUp { hwnd, .. }
            | Self::MouseWheel { hwnd, .. }
            | Self::FocusLost { hwnd }
            | Self::Key { hwnd, .. }
            | Self::Paint { hwnd } => hwnd,
        }
    }
}

/// Custom thread wake message (`WM_APP + 101`).
pub const WM_DOCK_WAKE: u32 = 0x8000 + 101;

/// Returns the current global cursor position in physical screen pixels.
#[cfg(windows)]
pub fn get_cursor_pos_px() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
        Some((pt.x, pt.y))
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn get_cursor_pos_px() -> Option<(i32, i32)> {
    None
}

/// Left mouse button: `(down now, down now or pressed since the last call)`.
#[cfg(windows)]
pub fn left_button_state() -> (bool, bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    let s = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } as u16;
    (s & 0x8000 != 0, s != 0)
}

#[cfg(not(windows))]
pub fn left_button_state() -> (bool, bool) {
    (false, false)
}

/// Posts a wake message to the dock UI thread.
#[cfg(windows)]
pub fn post_thread_wake(thread_id: u32) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;
    if thread_id != 0 {
        unsafe {
            let _ = PostThreadMessageW(thread_id, WM_DOCK_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

#[cfg(not(windows))]
pub fn post_thread_wake(_thread_id: u32) {}

/// Returns the current Win32 thread ID.
#[cfg(windows)]
pub fn current_thread_id() -> u32 {
    unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }
}

#[cfg(not(windows))]
pub fn current_thread_id() -> u32 {
    0
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::cell::Cell;
    use std::sync::Once;

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::HBRUSH;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, SendInput, TrackMouseEvent, INPUT, INPUT_MOUSE, TME_LEAVE, TRACKMOUSEEVENT, VK_A, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN,
        VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_MENU, VK_RETURN, VK_RIGHT, VK_TAB, VK_UP, VK_V,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow, GetWindow,
        GetWindowLongPtrW,
        LoadCursorW, MsgWaitForMultipleObjectsEx, PeekMessageW, RegisterClassExW,
        SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos,
        ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, GWL_EXSTYLE,
        GW_HWNDNEXT, SW_HIDE,
        HTCLIENT, HWND_TOPMOST, IDC_ARROW, LWA_ALPHA, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE,
        QS_ALLINPUT, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_SHOW,
        SW_SHOWNOACTIVATE, WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_ENDSESSION, WM_ERASEBKGND,
        WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
        WM_MOUSEWHEEL, WM_NCHITTEST, WM_PAINT, WM_QUERYENDSESSION, WM_RBUTTONUP, WNDCLASSEXW,
        WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    const MA_NOACTIVATE: isize = 3;
    const WM_MOUSELEAVE: u32 = 0x02A3;

    static REGISTER_CLASS: Once = Once::new();
    const CLASS_NAME_UTF16: &[u16] = &[
        b'N' as u16, b'e' as u16, b'u' as u16, b'x' as u16, b'D' as u16, b'o' as u16, b'c' as u16,
        b'k' as u16, b'G' as u16, b'l' as u16, b'a' as u16, b's' as u16, b's' as u16, b'W' as u16,
        b'n' as u16, b'd' as u16, 0,
    ];

    thread_local! {
        static EVENT_QUEUE: RefCell<Vec<NativeEvent>> = const { RefCell::new(Vec::new()) };
    }

    /// Per-window activation & hover tracking state stored in `GWLP_USERDATA`.
    struct WindowState {
        no_activate: bool,
        tracking_leave: bool,
    }

    /// Owned native Win32 `WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP` window.
    pub struct NativeWindow {
        hwnd: HWND,
        state_ptr: *mut WindowState,
        click_through: Cell<bool>,
    }

    impl NativeWindow {
        pub fn create(
            title: &str,
            x_px: i32,
            y_px: i32,
            width_px: u32,
            height_px: u32,
            no_activate: bool,
            click_through: bool,
        ) -> Result<Self, String> {
            ensure_window_class_registered();

            let hinst = unsafe { GetModuleHandleW(None) }
                .map_err(|e| format!("GetModuleHandleW failed: {e}"))?;

            let mut ex_style = WS_EX_TOOLWINDOW
                | WS_EX_TOPMOST
                | WS_EX_LAYERED
                | WS_EX_NOREDIRECTIONBITMAP;
            if no_activate {
                ex_style |= WS_EX_NOACTIVATE;
            }
            if click_through {
                ex_style |= WS_EX_TRANSPARENT;
            }

            let title_u16: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
            let hwnd = unsafe {
                CreateWindowExW(
                    ex_style,
                    PCWSTR(CLASS_NAME_UTF16.as_ptr()),
                    PCWSTR(title_u16.as_ptr()),
                    WS_POPUP,
                    x_px,
                    y_px,
                    width_px.max(1) as i32,
                    height_px.max(1) as i32,
                    HWND::default(),
                    None,
                    hinst,
                    None,
                )
            }
            .map_err(|e| format!("CreateWindowExW({title}) failed: {e}"))?;

            // Lucent v3 rule: WS_EX_LAYERED + LWA_ALPHA 255 makes WS_EX_TRANSPARENT pass clicks
            // cleanly to windows behind while DirectComposition renders full per-pixel alpha.
            unsafe {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            }

            let state = Box::new(WindowState {
                no_activate,
                tracking_leave: false,
            });
            let state_ptr = Box::into_raw(state);
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    x_px,
                    y_px,
                    width_px.max(1) as i32,
                    height_px.max(1) as i32,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                let _ = ShowWindow(
                    hwnd,
                    if no_activate {
                        SW_SHOWNOACTIVATE
                    } else {
                        SW_SHOW
                    },
                );
            }

            Ok(Self {
                hwnd,
                state_ptr,
                click_through: Cell::new(click_through),
            })
        }

        #[inline]
        pub fn hwnd(&self) -> isize {
            self.hwnd.0 as isize
        }

        /// Toggle `WS_EX_TRANSPARENT` click-through dynamically via `GWL_EXSTYLE` only when changed.
        pub fn set_click_through(&self, on: bool) {
            if self.click_through.get() == on {
                return;
            }
            self.click_through.set(on);
            unsafe {
                let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
                let next = if on {
                    ex | (WS_EX_TRANSPARENT.0 as isize)
                } else {
                    ex & !(WS_EX_TRANSPARENT.0 as isize)
                };
                if next != ex {
                    SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, next);
                }
            }
        }

        pub fn focus(&self) {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOW);
                let _ = SetForegroundWindow(self.hwnd);
                if GetForegroundWindow() != self.hwnd {
                    // Windows refuses once another app got input after our hotkey, such as its
                    // key release. An empty mouse input makes the latest input ours again.
                    let input = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
                    SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
                    let _ = SetForegroundWindow(self.hwnd);
                }
            }
        }

        pub fn show_no_activate(&self) {
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }

        /// Show without activating, directly below the topmost window `above`.
        pub fn show_below(&self, above: isize) {
            let above = HWND(above as *mut core::ffi::c_void);
            unsafe {
                // Below a window that is not topmost, this one would stop being topmost too.
                let topmost = GetWindowLongPtrW(above, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0;
                let placed = topmost
                    && SetWindowPos(
                        self.hwnd,
                        above,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    )
                    .is_ok();
                if !placed {
                    self.show_no_activate();
                }
            }
        }

        /// Whether this window is higher than `other` in the window order.
        pub fn is_above(&self, other: isize) -> bool {
            let mut at = self.hwnd;
            // Windows can reorder while we walk, so the walk is bounded.
            for _ in 0..4096 {
                match unsafe { GetWindow(at, GW_HWNDNEXT) } {
                    Ok(next) if next.0 as isize == other => return true,
                    Ok(next) if !next.0.is_null() => at = next,
                    _ => return false,
                }
            }
            false
        }

        pub fn hide(&self) {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }

        /// Reposition this window in physical screen pixels without resizing or activating.
        pub fn set_position(&self, x_px: i32, y_px: i32) {
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    x_px,
                    y_px,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }

        /// Resize and reposition this window in physical screen pixels in-place without destroying
        /// the HWND or disturbing keyboard focus (prevents Spotlight focus-loss while typing).
        pub fn set_bounds(&self, x_px: i32, y_px: i32, width_px: u32, height_px: u32) {
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    x_px,
                    y_px,
                    width_px.max(1) as i32,
                    height_px.max(1) as i32,
                    SWP_NOACTIVATE,
                );
            }
        }
    }

    impl Drop for NativeWindow {
        fn drop(&mut self) {
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.hwnd);
                if !self.state_ptr.is_null() {
                    drop(Box::from_raw(self.state_ptr));
                    self.state_ptr = std::ptr::null_mut();
                }
            }
        }
    }

    /// Pumps all pending Win32 messages on the current thread and returns queued [`NativeEvent`]s.
    pub fn pump_events() -> Vec<NativeEvent> {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        EVENT_QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()))
    }

    /// Sleeps efficiently until either a Win32 message arrives or `timeout_ms` elapses.
    pub fn wait_for_events(timeout_ms: u32) {
        unsafe {
            let _ = MsgWaitForMultipleObjectsEx(
                None,
                timeout_ms,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
        }
    }

    fn ensure_window_class_registered() {
        REGISTER_CLASS.call_once(|| unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(dock_wnd_proc),
                hInstance: hinst.into(),
                hCursor: cursor,
                hbrBackground: HBRUSH::default(),
                lpszClassName: PCWSTR(CLASS_NAME_UTF16.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassExW(&wc);
        });
    }

    fn push_event(ev: NativeEvent) {
        EVENT_QUEUE.with(|q| q.borrow_mut().push(ev));
    }

    unsafe extern "system" fn dock_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowState;
        let hwnd_raw = hwnd.0 as isize;

        match msg {
            WM_QUERYENDSESSION => return LRESULT(1),
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    crate::shell::emergency_restore_windows_shell();
                }
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_MOUSEACTIVATE => {
                if !state_ptr.is_null() && (*state_ptr).no_activate {
                    return LRESULT(MA_NOACTIVATE);
                }
            }
            WM_NCHITTEST => {
                return LRESULT(HTCLIENT as isize);
            }
            WM_MOUSEMOVE => {
                if !state_ptr.is_null() && !(*state_ptr).tracking_leave {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    if TrackMouseEvent(&mut tme).is_ok() {
                        (*state_ptr).tracking_leave = true;
                    }
                }
                let x = (lparam.0 & 0xFFFF) as i16 as f32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                push_event(NativeEvent::CursorMoved {
                    hwnd: hwnd_raw,
                    x_px: x,
                    y_px: y,
                });
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                if !state_ptr.is_null() {
                    (*state_ptr).tracking_leave = false;
                }
                push_event(NativeEvent::CursorLeft { hwnd: hwnd_raw });
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                push_event(NativeEvent::MouseDown {
                    hwnd: hwnd_raw,
                    button: NativeMouseButton::Left,
                });
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                push_event(NativeEvent::MouseUp {
                    hwnd: hwnd_raw,
                    button: NativeMouseButton::Left,
                });
                return LRESULT(0);
            }
            WM_RBUTTONUP => {
                push_event(NativeEvent::MouseUp {
                    hwnd: hwnd_raw,
                    button: NativeMouseButton::Right,
                });
                return LRESULT(0);
            }
            WM_MBUTTONUP => {
                push_event(NativeEvent::MouseUp {
                    hwnd: hwnd_raw,
                    button: NativeMouseButton::Middle,
                });
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0;
                push_event(NativeEvent::MouseWheel {
                    hwnd: hwnd_raw,
                    delta_lines: delta,
                });
                return LRESULT(0);
            }
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    push_event(NativeEvent::FocusLost { hwnd: hwnd_raw });
                }
            }
            WM_KEYDOWN => {
                let vk = (wparam.0 & 0xFFFF) as u16;
                let down = |key: i32| (GetKeyState(key) as u16 & 0x8000) != 0;
                // AltGr counts as Ctrl+Alt and types a character.
                let ctrl_only = down(VK_CONTROL.0 as i32) && !down(VK_MENU.0 as i32);
                let mapped = if vk == VK_ESCAPE.0 {
                    Some(PopupKey::Escape)
                } else if vk == VK_RETURN.0 {
                    if down(VK_CONTROL.0 as i32) {
                        Some(PopupKey::CtrlEnter)
                    } else {
                        Some(PopupKey::Enter)
                    }
                } else if vk == VK_BACK.0 {
                    Some(PopupKey::Backspace)
                } else if vk == VK_TAB.0 {
                    Some(PopupKey::Tab)
                } else if vk == VK_UP.0 {
                    Some(PopupKey::Up)
                } else if vk == VK_DOWN.0 {
                    Some(PopupKey::Down)
                } else if vk == VK_LEFT.0 {
                    Some(PopupKey::Left)
                } else if vk == VK_RIGHT.0 {
                    Some(PopupKey::Right)
                } else if vk == VK_HOME.0 {
                    Some(PopupKey::Home)
                } else if vk == VK_END.0 {
                    Some(PopupKey::End)
                } else if vk == VK_DELETE.0 {
                    Some(PopupKey::Delete)
                } else if ctrl_only && vk == VK_A.0 {
                    Some(PopupKey::SelectAll)
                } else if ctrl_only && vk == VK_V.0 {
                    Some(PopupKey::Paste)
                } else {
                    None
                };
                if let Some(key) = mapped {
                    push_event(NativeEvent::Key {
                        hwnd: hwnd_raw,
                        key,
                    });
                    return LRESULT(0);
                }
            }
            WM_CHAR => {
                if let Some(ch) = char::from_u32((wparam.0 & 0xFFFF) as u32) {
                    if !ch.is_control() {
                        push_event(NativeEvent::Key {
                            hwnd: hwnd_raw,
                            key: PopupKey::Char(ch),
                        });
                        return LRESULT(0);
                    }
                }
            }
            WM_PAINT => {
                push_event(NativeEvent::Paint { hwnd: hwnd_raw });
            }
            _ => {}
        }

        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub struct NativeWindow;

    impl NativeWindow {
        pub fn create(
            _title: &str,
            _x_px: i32,
            _y_px: i32,
            _width_px: u32,
            _height_px: u32,
            _no_activate: bool,
            _click_through: bool,
        ) -> Result<Self, String> {
            Err("NativeWindow is only supported on Windows".into())
        }
        pub fn hwnd(&self) -> isize {
            0
        }
        pub fn set_click_through(&self, _on: bool) {}
        pub fn focus(&self) {}
        pub fn show_no_activate(&self) {}
        pub fn show_below(&self, _above: isize) {}
        pub fn is_above(&self, _other: isize) -> bool {
            false
        }
        pub fn hide(&self) {}
        pub fn set_position(&self, _x_px: i32, _y_px: i32) {}
        pub fn set_bounds(&self, _x_px: i32, _y_px: i32, _width_px: u32, _height_px: u32) {}
    }

    pub fn pump_events() -> Vec<NativeEvent> {
        Vec::new()
    }

    pub fn wait_for_events(timeout_ms: u32) {
        std::thread::sleep(std::time::Duration::from_millis(timeout_ms as u64));
    }
}

pub use imp::{pump_events, wait_for_events, NativeWindow};
