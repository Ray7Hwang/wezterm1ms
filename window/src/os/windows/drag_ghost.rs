//! A small floating label that follows the cursor while a tab is dragged
//! outside of any tab bar. It is only decoration: it never takes focus and
//! mouse input passes straight through it.

use super::wide_string;
use crate::ScreenPoint;
use std::ptr::{null, null_mut};
use std::sync::Once;
use winapi::shared::minwindef::*;
use winapi::shared::windef::*;
use winapi::um::libloaderapi::GetModuleHandleW;
use winapi::um::wingdi::*;
use winapi::um::winuser::*;

const CLASS_NAME: &str = "wezterm-tab-drag-ghost";
const PADDING: i32 = 10;
const OPACITY: u8 = 225;

struct GhostState {
    text: Vec<u16>,
    font: HFONT,
    background: COLORREF,
    foreground: COLORREF,
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let create = lparam as *const CREATESTRUCTW;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*create).lpCreateParams as isize);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_NCHITTEST => HTTRANSPARENT,
        WM_PAINT => {
            let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const GhostState;
            let mut paint = std::mem::zeroed::<PAINTSTRUCT>();
            let hdc = BeginPaint(hwnd, &mut paint);
            if !state.is_null() {
                let state = &*state;
                let mut rect = std::mem::zeroed::<RECT>();
                GetClientRect(hwnd, &mut rect);

                let brush = CreateSolidBrush(state.background);
                FillRect(hdc, &rect, brush);
                DeleteObject(brush as _);

                rect.left += PADDING;
                rect.right -= PADDING;
                let previous_font = SelectObject(hdc, state.font as _);
                SetBkMode(hdc, TRANSPARENT as i32);
                SetTextColor(hdc, state.foreground);
                DrawTextW(
                    hdc,
                    state.text.as_ptr(),
                    -1,
                    &mut rect,
                    DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                SelectObject(hdc, previous_font);
            }
            EndPaint(hwnd, &paint);
            0
        }
        WM_NCDESTROY => {
            let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut GhostState;
            if !state.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let state = Box::from_raw(state);
                DeleteObject(state.font as _);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn register_class(class_name: &[u16]) {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| unsafe {
        let class = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: GetModuleHandleW(null()),
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&class);
    });
}

pub struct DragGhost {
    hwnd: HWND,
}

impl DragGhost {
    /// Creates the label, initially hidden until the first `move_to`.
    pub fn new(
        text: &str,
        width: i32,
        height: i32,
        font_height: i32,
        background: (u8, u8, u8),
        foreground: (u8, u8, u8),
    ) -> Option<Self> {
        let class_name = wide_string(CLASS_NAME);
        register_class(&class_name);
        let face = wide_string("Segoe UI");

        unsafe {
            let font = CreateFontW(
                -font_height,
                0,
                0,
                0,
                FW_SEMIBOLD,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                DEFAULT_PITCH | FF_DONTCARE,
                face.as_ptr(),
            );
            let state = Box::into_raw(Box::new(GhostState {
                text: wide_string(text),
                font,
                background: RGB(background.0, background.1, background.2),
                foreground: RGB(foreground.0, foreground.1, foreground.2),
            }));

            let hwnd = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE,
                class_name.as_ptr(),
                null(),
                WS_POPUP,
                0,
                0,
                width,
                height,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                state as _,
            );
            if hwnd.is_null() {
                log::warn!("Failed to create the tab drag label");
                let state = Box::from_raw(state);
                DeleteObject(state.font as _);
                return None;
            }
            SetLayeredWindowAttributes(hwnd, 0, OPACITY, LWA_ALPHA);
            Some(Self { hwnd })
        }
    }

    pub fn move_to(&self, top_left: ScreenPoint) {
        unsafe {
            SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                top_left.x as i32,
                top_left.y as i32,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
}

impl Drop for DragGhost {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}
