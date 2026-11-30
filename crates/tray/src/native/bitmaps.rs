use super::failure;
use crate::{TrayFailure, TrayMenuEntry, TrayMenuIcon};
use bevy_widgetry_diagnostics::ErrorFrame;
use std::{io, mem::size_of, ptr::null_mut};
use tray_icon::menu::{ContextMenu, Menu};
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HBITMAP,
    MONITOR_DEFAULTTONEAREST, MonitorFromPoint,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSubMenu, HMENU, MENUITEMINFOW, MIIM_BITMAP, SetMenuItemInfoW,
};

const DEFAULT_DPI: u32 = 96;
const MENU_ICON_SIZE: u32 = 16;
const BGRA_CHANNELS: usize = 4;

pub(crate) struct MenuBitmaps {
    root: HMENU,
    items: Vec<ItemBitmap>,
    dpi: Option<u32>,
}

struct ItemBitmap {
    menu: HMENU,
    position: u32,
    source: TrayMenuIcon,
    bitmap: Option<Bitmap>,
}

impl MenuBitmaps {
    pub(crate) fn new(menu: &Menu, entries: &[TrayMenuEntry]) -> Result<Self, TrayFailure> {
        let root = menu.hpopupmenu() as HMENU;
        let mut items = Vec::new();
        collect_icons(root, entries, &mut items)?;
        Ok(Self {
            root,
            items,
            dpi: None,
        })
    }

    pub(crate) fn apply_system_dpi(&mut self) -> Result<(), TrayFailure> {
        // SAFETY: This call reads the current process's system DPI.
        self.resize(unsafe { GetDpiForSystem() })
    }

    pub(super) fn prepare_popup(&mut self, popup: HMENU, anchor: POINT) -> Result<(), TrayFailure> {
        if self.items.is_empty() || popup != self.root {
            return Ok(());
        }
        self.resize(popup_dpi(anchor)?)
    }

    fn resize(&mut self, dpi: u32) -> Result<(), TrayFailure> {
        if self.items.is_empty() || self.dpi == Some(dpi) {
            return Ok(());
        }
        // If an update fails after applying some items, retry every item on the next popup.
        self.dpi = None;
        let size = (dpi.saturating_mul(MENU_ICON_SIZE) / DEFAULT_DPI).max(1);
        for item in &mut self.items {
            item.resize(size)?;
        }
        self.dpi = Some(dpi);
        Ok(())
    }
}

fn collect_icons(
    menu: HMENU,
    entries: &[TrayMenuEntry],
    items: &mut Vec<ItemBitmap>,
) -> Result<(), TrayFailure> {
    for (position, entry) in entries.iter().enumerate() {
        match entry {
            TrayMenuEntry::Icon { icon, .. } => items.push(ItemBitmap {
                menu,
                position: position as u32,
                source: icon.clone(),
                bitmap: None,
            }),
            TrayMenuEntry::Submenu { entries, .. } => {
                // SAFETY: The owning Menu is alive, and Windows validates the position.
                let submenu = unsafe { GetSubMenu(menu, position as i32) };
                if submenu.is_null() {
                    return Err(failure(
                        "find native tray submenu",
                        io::Error::last_os_error(),
                    ));
                }
                collect_icons(submenu, entries, items)?;
            }
            _ => {}
        }
    }
    Ok(())
}

impl ItemBitmap {
    fn resize(&mut self, size: u32) -> Result<(), TrayFailure> {
        let bitmap = Bitmap::new(&self.source, size)?;
        let info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_BITMAP,
            hbmpItem: bitmap.0,
            ..Default::default()
        };
        // SAFETY: The owning Menu keeps the handle live. Both bitmaps are live during replacement.
        if unsafe { SetMenuItemInfoW(self.menu, self.position, 1, &info) } == 0 {
            return Err(
                failure("set native tray menu bitmap", io::Error::last_os_error()).with_context(
                    ErrorFrame::new("scale tray menu icon")
                        .field("position", self.position)
                        .field("size", size),
                ),
            );
        }
        self.bitmap = Some(bitmap);
        Ok(())
    }
}

struct Bitmap(HBITMAP);

impl Bitmap {
    fn new(icon: &TrayMenuIcon, size: u32) -> Result<Self, TrayFailure> {
        let pixels = icon.rasterize(size);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size as i32,
                biHeight: -(size as i32),
                biPlanes: 1,
                biBitCount: (BGRA_CHANNELS * u8::BITS as usize) as u16,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = null_mut();
        // SAFETY: The header specifies a top-down 32-bit DIB. Windows allocates the pixel buffer.
        let handle = unsafe {
            CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0)
        };
        if handle.is_null() {
            return Err(failure(
                "create native tray menu bitmap",
                io::Error::last_os_error(),
            ));
        }
        let bitmap = Self(handle);
        if bits.is_null() {
            return Err(failure(
                "access native tray menu bitmap",
                io::Error::last_os_error(),
            ));
        }
        // SAFETY: The new bitmap exclusively owns a 32-bit buffer matching the size of pixels.
        let dest =
            unsafe { std::slice::from_raw_parts_mut(bits.cast::<u8>(), pixels.as_raw().len()) };
        let (dest, _) = dest.as_chunks_mut::<BGRA_CHANNELS>();
        for (dest, src) in dest.iter_mut().zip(pixels.pixels()) {
            let [r, g, b, a] = src.0;
            dest.copy_from_slice(&[b, g, r, a]);
        }
        Ok(bitmap)
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: This is an owned bitmap with no menu referring to it and no selected DC.
        unsafe { DeleteObject(self.0) };
    }
}

fn popup_dpi(anchor: POINT) -> Result<u32, TrayFailure> {
    #[cfg(test)]
    DPI_QUERY_ANCHOR.with(|queried| queried.set(Some(anchor)));

    // SAFETY: Windows resolves the nearest monitor without retaining any pointers.
    let monitor = unsafe { MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST) };
    let (mut x, mut y) = (0, 0);
    // SAFETY: The monitor is selected from the desktop, and the two outputs are live and distinct.
    let result = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
    if result < 0 {
        return Err(failure(
            "read native tray menu monitor DPI",
            io::Error::from_raw_os_error(result),
        ));
    }
    Ok(x)
}

#[cfg(test)]
thread_local! {
    static DPI_QUERY_ANCHOR: std::cell::Cell<Option<POINT>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn take_dpi_query_anchor() -> Option<POINT> {
    DPI_QUERY_ANCHOR.with(std::cell::Cell::take)
}

#[cfg(test)]
#[allow(clippy::disallowed_macros)]
mod tests {
    use super::*;
    use crate::{WidgetryTrayMenu, menu::NativeMenu};
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    use windows_sys::Win32::Graphics::Gdi::{BITMAP, GetObjectW};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetMenuItemInfoW;

    #[test]
    fn native_submenu_bitmaps_follow_dpi_changes_in_both_directions() {
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(&[255, 0, 0, 255], 1, 1, ExtendedColorType::Rgba8)
            .unwrap();
        let icon = TrayMenuIcon::from_png(&png).unwrap();
        let model = WidgetryTrayMenu::new(vec![TrayMenuEntry::submenu(
            "Actions",
            vec![TrayMenuEntry::icon("quit", icon)],
        )])
        .unwrap();
        let menu = NativeMenu::new(&model).unwrap();
        let mut bitmaps = menu.bitmaps.borrow_mut();
        for (dpi, size) in [(96, 16), (144, 24), (192, 32), (96, 16)] {
            bitmaps.resize(dpi).unwrap();
            assert_eq!(native_dimensions(&bitmaps.items[0]), (size, size));
        }
    }

    fn native_dimensions(item: &ItemBitmap) -> (i32, i32) {
        let mut info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_BITMAP,
            ..Default::default()
        };
        // SAFETY: The owning menu and the output buffer are live for the query.
        assert_ne!(
            unsafe { GetMenuItemInfoW(item.menu, item.position, 1, &mut info) },
            0
        );
        let mut bitmap = BITMAP::default();
        // SAFETY: The menu owns a live bitmap and the output buffer matches BITMAP.
        let bytes = unsafe {
            GetObjectW(
                info.hbmpItem,
                size_of::<BITMAP>() as i32,
                (&raw mut bitmap).cast(),
            )
        };
        assert_eq!(bytes, size_of::<BITMAP>() as i32);
        (bitmap.bmWidth, bitmap.bmHeight)
    }
}
