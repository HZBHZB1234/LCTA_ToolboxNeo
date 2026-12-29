//! Report the custom maximize button to the Windows Snap Layouts hit test.
//! WebView2 keeps its own buttons and Tauri still owns border resizing.
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    UI::{
        HiDpi::GetDpiForWindow,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{GetClientRect, HTCLIENT, HTMAXBUTTON, WM_NCDESTROY, WM_NCHITTEST},
    },
};

pub fn install(window: &tauri::WebviewWindow) {
    if let Ok(hwnd) = window.hwnd() {
        // Called from setup on the thread owning the window. No borrowed state
        // crosses the callback boundary. Failure leaves the Vue controls intact.
        unsafe { SetWindowSubclass(hwnd.0, Some(hit_test), 1, 0) };
    }
}

// TitleBar.vue has three 46 px buttons flush right in a 48 px header.
// Round the edges independently at fractional monitor scale factors.
fn over_maximize(width: i32, x: i32, y: i32, dpi: u32) -> bool {
    let px = |dip: i32| (dip * dpi as i32 + 48) / 96;
    (width - px(92)..width - px(46)).contains(&x) && (0..px(48)).contains(&y)
}

unsafe extern "system" fn hit_test(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(hit_test), id);
    }
    let hit = DefSubclassProc(hwnd, msg, wp, lp);
    if msg != WM_NCHITTEST || hit != HTCLIENT as LRESULT {
        return hit;
    }

    // Screen coordinates are signed on displays above or left of the primary.
    let mut pt = POINT {
        x: lp as i16 as i32,
        y: (lp >> 16) as i16 as i32,
    };
    let mut rect = RECT::default();
    if ScreenToClient(hwnd, &mut pt) != 0
        && GetClientRect(hwnd, &mut rect) != 0
        && over_maximize(rect.right, pt.x, pt.y, GetDpiForWindow(hwnd))
    {
        return HTMAXBUTTON as LRESULT;
    }
    hit
}

#[test]
fn maximize_hit_area_excludes_neighboring_controls_and_content() {
    for dpi in [96, 120, 144, 168, 192] {
        let px = |dip: i32| (dip * dpi as i32 + 48) / 96;
        let width = px(880);
        let hit = |right, top| over_maximize(width, width - px(right), px(top), dpi);
        assert!(hit(69, 24));
        assert!(!hit(23, 24));
        assert!(!hit(115, 24));
        assert!(!hit(69, 48));
        assert!(!over_maximize(width, width - px(69), -1, dpi));
    }
}
