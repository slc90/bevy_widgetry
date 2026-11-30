use super::failure;
use crate::{TrayFailure, TrayMenuEntry};
use std::{io, ptr::null};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, AlphaBlend, BLENDFUNCTION, COLOR_HIGHLIGHT, COLOR_MENU,
    CreateCompatibleDC, DeleteDC, FillRect, GetSysColorBrush, HBITMAP, HDC, SelectObject,
};
use windows_sys::Win32::UI::Controls::{
    CloseThemeData, DRAWITEMSTRUCT, DrawThemeBackground, MENU_POPUPITEM, MPI_DISABLED,
    MPI_DISABLEDHOT, MPI_HOT, MPI_NORMAL, ODS_DISABLED, ODS_GRAYED, ODS_SELECTED,
};
use windows_sys::Win32::UI::HiDpi::OpenThemeDataForDpi;

const ITEM_HEIGHT: u32 = 19;
const DISABLED_OPACITY: u8 = 128;
const DEFAULT_DPI: u32 = 96;

pub(super) fn single_icon_popup(entries: &[TrayMenuEntry]) -> bool {
    matches!(entries, [TrayMenuEntry::Icon { .. }])
}

pub(super) fn scale(logical: u32, dpi: u32) -> u32 {
    (logical.saturating_mul(dpi) / DEFAULT_DPI).max(1)
}

pub(super) fn dimensions(width: u16, dpi: u32, icon_size: u32) -> (u32, u32) {
    (
        scale(u32::from(width), dpi).max(icon_size),
        scale(ITEM_HEIGHT, dpi).max(icon_size),
    )
}

pub(super) fn draw(
    owner: HWND,
    item: &DRAWITEMSTRUCT,
    bitmap: HBITMAP,
    icon_size: u32,
    dpi: u32,
) -> Result<(), TrayFailure> {
    let selected = item.itemState & ODS_SELECTED != 0;
    let disabled = item.itemState & (ODS_DISABLED | ODS_GRAYED) != 0;
    draw_background(
        selected,
        disabled,
        |state| draw_theme_background(owner, item.hDC, &item.rcItem, dpi, state),
        |color, operation| fill_background(item.hDC, &item.rcItem, color, operation),
    )?;
    let size = icon_size as i32;
    let (x, y) = icon_origin(item.rcItem, size);
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: if disabled { DISABLED_OPACITY } else { u8::MAX },
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    // SAFETY: The draw message provides a live destination DC.
    let source = unsafe { CreateCompatibleDC(item.hDC) };
    if source.is_null() {
        return Err(failure(
            "create tray icon drawing context",
            io::Error::last_os_error(),
        ));
    }
    // SAFETY: The item retains a live GDI bitmap during drawing.
    let previous = unsafe { SelectObject(source, bitmap) };
    if previous.is_null() {
        let error = io::Error::last_os_error();
        // SAFETY: This call owns the compatibility DC.
        unsafe { DeleteDC(source) };
        return Err(failure("select tray icon for drawing", error));
    }
    // SAFETY: Both DCs and the selected bitmap remain live. Source dimensions match the bitmap.
    let success =
        unsafe { AlphaBlend(item.hDC, x, y, size, size, source, 0, 0, size, size, blend) };
    let error = (success == 0).then(io::Error::last_os_error);
    // SAFETY: Restore the DC's previous bitmap before releasing the DC.
    unsafe {
        SelectObject(source, previous);
        DeleteDC(source);
    }
    error.map_or(Ok(()), |source| {
        Err(failure("draw centered tray icon", source))
    })
}

fn icon_origin(rect: RECT, size: i32) -> (i32, i32) {
    (
        rect.left + (rect.right - rect.left - size) / 2,
        rect.top + (rect.bottom - rect.top - size) / 2,
    )
}

fn draw_background(
    selected: bool,
    disabled: bool,
    draw_theme: impl FnOnce(i32) -> Option<i32>,
    mut fill: impl FnMut(i32, &'static str) -> Result<(), TrayFailure>,
) -> Result<(), TrayFailure> {
    let state = match (selected, disabled) {
        (false, false) => MPI_NORMAL,
        (true, false) => MPI_HOT,
        (false, true) => MPI_DISABLED,
        (true, true) => MPI_DISABLEDHOT,
    };
    fill(COLOR_MENU, "fill tray menu background")?;
    let theme_error = match draw_theme(state) {
        Some(result) if result >= 0 => return Ok(()),
        Some(result) => Some(failure(
            "draw themed tray menu background",
            io::Error::from_raw_os_error(result),
        )),
        None => None,
    };
    let fallback = if selected && !disabled {
        fill(COLOR_HIGHLIGHT, "fill tray menu highlight")
    } else {
        Ok(())
    };
    if let Some(error) = theme_error {
        let outcome = if fallback.is_ok() {
            "fell back to system menu colors"
        } else {
            "aborted after system menu color fallback failed"
        };
        error.record_handled("draw tray menu background", outcome);
    }
    fallback
}

fn fill_background(
    dc: HDC,
    rect: &RECT,
    color: i32,
    operation: &'static str,
) -> Result<(), TrayFailure> {
    // SAFETY: The draw context and system color brush are live for this synchronous menu draw.
    if unsafe { FillRect(dc, rect, GetSysColorBrush(color)) } == 0 {
        return Err(failure(operation, io::Error::last_os_error()));
    }
    Ok(())
}

fn draw_theme_background(owner: HWND, dc: HDC, rect: &RECT, dpi: u32, state: i32) -> Option<i32> {
    // SAFETY: The window is live and the class name is a static, terminated UTF-16 string.
    let theme = unsafe { OpenThemeDataForDpi(owner, windows_sys::w!("Menu"), dpi) };
    if theme == 0 {
        return None;
    }
    // SAFETY: This call owns the theme handle and the draw message owns the DC.
    let result = unsafe {
        let result = DrawThemeBackground(theme, dc, MENU_POPUPITEM, state, rect, null());
        CloseThemeData(theme);
        result
    };
    Some(result)
}

#[cfg(test)]
#[allow(clippy::disallowed_macros)]
mod tests {
    use super::*;
    use bevy::log::Level;
    use bevy_widgetry_test_utils::{DiagnosticPhase, LogCapture};
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{E_FAIL, ERROR_INVALID_HANDLE};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, DeleteObject, GetDC, GetPixel, GetSysColor, ReleaseDC,
    };

    #[test]
    fn theme_draw_failure_paints_the_classic_highlight_and_records_handling() {
        let rect = RECT {
            right: 1,
            bottom: 1,
            ..Default::default()
        };
        // SAFETY: The screen DC is borrowed briefly to allocate a private color bitmap and DC.
        let (dc, bitmap) = unsafe {
            let screen = GetDC(null_mut());
            assert!(!screen.is_null());
            let dc = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, 1, 1);
            ReleaseDC(null_mut(), screen);
            (dc, bitmap)
        };
        assert!(!dc.is_null() && !bitmap.is_null());
        // SAFETY: The test exclusively owns the memory DC and its compatible bitmap.
        let previous = unsafe { SelectObject(dc, bitmap) };
        assert!(!previous.is_null());
        let logs = LogCapture::default();
        let result = logs.run(|| {
            draw_background(
                true,
                false,
                |_| Some(E_FAIL),
                |color, operation| fill_background(dc, &rect, color, operation),
            )
        });
        // SAFETY: The pixel belongs to the selected bitmap. Restore the DC before freeing both.
        let (pixel, highlight) = unsafe {
            let pixel = GetPixel(dc, 0, 0);
            SelectObject(dc, previous);
            DeleteObject(bitmap);
            DeleteDC(dc);
            (pixel, GetSysColor(COLOR_HIGHLIGHT))
        };

        result.unwrap();
        assert_eq!(pixel, highlight);
        let records = logs.records();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].level, Level::ERROR);
        assert_eq!(records[0].phase(), Some(DiagnosticPhase::Source));
        assert_eq!(records[1].level, Level::DEBUG);
        assert_eq!(records[1].phase(), Some(DiagnosticPhase::Handled));
        assert_eq!(records[0].fields["error_id"], records[1].fields["error_id"]);
    }

    #[test]
    fn theme_and_classic_highlight_failure_records_the_aborted_fallback() {
        let logs = LogCapture::default();
        let result = logs.run(|| {
            draw_background(
                true,
                false,
                |_| Some(E_FAIL),
                |color, operation| match color {
                    COLOR_MENU => Ok(()),
                    COLOR_HIGHLIGHT => Err(failure(
                        operation,
                        io::Error::from_raw_os_error(ERROR_INVALID_HANDLE as i32),
                    )),
                    _ => panic!("unexpected system color"),
                },
            )
        });
        let failure = result.unwrap_err();
        let records = logs.records();
        assert_eq!(records.len(), 3);
        assert_eq!(records[0].phase(), Some(DiagnosticPhase::Source));
        assert_eq!(records[1].phase(), Some(DiagnosticPhase::Source));
        assert_eq!(
            records[1].fields["error_id"],
            failure.origin().id().to_string()
        );
        assert_eq!(records[2].phase(), Some(DiagnosticPhase::Handled));
        assert_eq!(records[2].fields["error_id"], records[0].fields["error_id"]);
        assert!(
            records[2].matches_field("outcome", "aborted after system menu color fallback failed")
        );
    }

    #[test]
    fn icon_origin_centers_in_the_native_item_on_both_axes() {
        let rect = RECT {
            left: 3,
            top: 7,
            right: 243,
            bottom: 45,
        };
        assert_eq!(icon_origin(rect, 32), (107, 10));
    }
}
