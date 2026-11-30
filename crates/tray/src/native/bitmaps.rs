use super::{centered, failure};
use crate::{TrayFailure, TrayMenuEntry, TrayMenuIcon};
use bevy_widgetry_diagnostics::ErrorFrame;
use std::{io, mem::size_of, ptr::null_mut};
use tray_icon::menu::{ContextMenu, Menu};
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HBITMAP,
    MONITOR_DEFAULTTONEAREST, MonitorFromPoint,
};
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODT_MENU};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMenuInfo, GetMenuItemID, GetSubMenu, HMENU, MENUINFO, MENUITEMINFOW, MFT_OWNERDRAW,
    MIIM_BITMAP, MIIM_FTYPE, MIM_STYLE, MNS_NOCHECK, SetMenuInfo, SetMenuItemInfoW,
};

const MENU_ICON_SIZE: u32 = 16;
const BGRA_CHANNELS: usize = 4;

pub(crate) struct MenuBitmaps {
    root: HMENU,
    items: Vec<ItemBitmap>,
    dpi: Option<u32>,
    single_icon_popup_width: u16,
}

struct ItemBitmap {
    menu: HMENU,
    position: u32,
    centered_command: Option<u32>,
    source: TrayMenuIcon,
    bitmap: Option<Bitmap>,
}

impl MenuBitmaps {
    pub(crate) fn new(
        menu: &Menu,
        entries: &[TrayMenuEntry],
        single_icon_popup_width: u16,
    ) -> Result<Self, TrayFailure> {
        let root = menu.hpopupmenu() as HMENU;
        let mut items = Vec::new();
        collect_icons(root, entries, &mut items)?;
        Ok(Self {
            root,
            items,
            dpi: None,
            single_icon_popup_width,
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

    pub(super) fn measure_item(&self, item: &mut MEASUREITEMSTRUCT) -> bool {
        let Some(bitmap) = self.centered_bitmap(item.CtlType, item.itemID) else {
            return false;
        };
        (item.itemWidth, item.itemHeight) =
            centered::dimensions(self.single_icon_popup_width, bitmap.dpi, bitmap.size);
        true
    }

    pub(super) fn draw_item(
        &self,
        owner: HWND,
        item: &DRAWITEMSTRUCT,
    ) -> Option<Result<(), TrayFailure>> {
        let bitmap = self.centered_bitmap(item.CtlType, item.itemID)?;
        Some(centered::draw(
            owner,
            item,
            bitmap.handle,
            bitmap.size,
            bitmap.dpi,
        ))
    }

    fn centered_bitmap(&self, kind: u32, command: u32) -> Option<&Bitmap> {
        if kind != ODT_MENU {
            return None;
        }
        let item = self
            .items
            .iter()
            .find(|item| item.centered_command == Some(command))?;
        item.bitmap.as_ref()
    }

    fn resize(&mut self, dpi: u32) -> Result<(), TrayFailure> {
        if self.items.is_empty() || self.dpi == Some(dpi) {
            return Ok(());
        }
        // If an update fails after applying some items, retry every item on the next popup.
        self.dpi = None;
        for item in &mut self.items {
            item.resize(dpi)?;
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
    let centered = centered::single_icon_popup(entries);
    if centered {
        hide_check_column(menu)?;
    }
    for (position, entry) in entries.iter().enumerate() {
        match entry {
            TrayMenuEntry::Icon { icon, .. } => {
                let centered_command = if centered {
                    // SAFETY: This native item was just appended to the live owning menu.
                    let command = unsafe { GetMenuItemID(menu, position as i32) };
                    if command == u32::MAX {
                        return Err(failure(
                            "read centered tray menu item ID",
                            io::Error::last_os_error(),
                        ));
                    }
                    Some(command)
                } else {
                    None
                };
                items.push(ItemBitmap {
                    menu,
                    position: position as u32,
                    centered_command,
                    source: icon.clone(),
                    bitmap: None,
                });
            }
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

fn hide_check_column(menu: HMENU) -> Result<(), TrayFailure> {
    let mut info = MENUINFO {
        cbSize: size_of::<MENUINFO>() as u32,
        fMask: MIM_STYLE,
        ..Default::default()
    };
    // SAFETY: The Menu owns the handle and the structure is initialized for a style query.
    if unsafe { GetMenuInfo(menu, &mut info) } == 0 {
        return Err(failure(
            "read icon-only tray menu style",
            io::Error::last_os_error(),
        ));
    }
    info.dwStyle |= MNS_NOCHECK;
    // SAFETY: Only the style field is applied to the live menu.
    if unsafe { SetMenuInfo(menu, &info) } == 0 {
        return Err(failure(
            "set icon-only tray menu style",
            io::Error::last_os_error(),
        ));
    }
    Ok(())
}

impl ItemBitmap {
    fn resize(&mut self, dpi: u32) -> Result<(), TrayFailure> {
        let bitmap = Bitmap::new(&self.source, dpi)?;
        let centered = self.centered_command.is_some();
        let info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: if centered { MIIM_FTYPE } else { MIIM_BITMAP },
            fType: MFT_OWNERDRAW,
            hbmpItem: bitmap.handle,
            ..Default::default()
        };
        // SAFETY: The owning Menu keeps the handle live. Both bitmaps are live during replacement.
        if unsafe { SetMenuItemInfoW(self.menu, self.position, 1, &info) } == 0 {
            return Err(
                failure("set native tray menu bitmap", io::Error::last_os_error()).with_context(
                    ErrorFrame::new("scale tray menu icon")
                        .field("position", self.position)
                        .field("size", bitmap.size),
                ),
            );
        }
        self.bitmap = Some(bitmap);
        Ok(())
    }
}

struct Bitmap {
    handle: HBITMAP,
    size: u32,
    dpi: u32,
}

impl Bitmap {
    fn new(icon: &TrayMenuIcon, dpi: u32) -> Result<Self, TrayFailure> {
        let size = centered::scale(MENU_ICON_SIZE, dpi);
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
        let bitmap = Self { handle, size, dpi };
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
        unsafe { DeleteObject(self.handle) };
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
    fn a_single_icon_popup_owns_its_item_layout() {
        let menu = NativeMenu::new(&WidgetryTrayMenu::new(vec![test_icon()]).unwrap()).unwrap();
        let mut bitmaps = menu.bitmaps.borrow_mut();
        let mut info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_FTYPE,
            ..Default::default()
        };
        // SAFETY: The owning menu is live and the output buffer matches the requested item data.
        assert_ne!(
            unsafe { GetMenuItemInfoW(bitmaps.root, 0, 1, &mut info) },
            0
        );
        assert_ne!(info.fType & MFT_OWNERDRAW, 0);
        let command = bitmaps.items[0].centered_command.unwrap();
        for (dpi, width, height) in [(96, 120, 19), (144, 180, 28), (192, 240, 38)] {
            bitmaps.resize(dpi).unwrap();
            let mut measure = MEASUREITEMSTRUCT {
                CtlType: ODT_MENU,
                itemID: command,
                ..Default::default()
            };
            assert!(bitmaps.measure_item(&mut measure));
            assert_eq!((measure.itemWidth, measure.itemHeight), (width, height));
        }
    }

    #[test]
    fn custom_popup_width_follows_dpi_and_survives_entry_updates() {
        let mut model = WidgetryTrayMenu::new(vec![test_icon()])
            .unwrap()
            .with_single_icon_popup_width(90);
        assert!(!model.set_enabled("quit", true).unwrap());
        assert!(model.set_enabled("quit", false).unwrap());
        let menu = NativeMenu::new(&model).unwrap();
        let mut bitmaps = menu.bitmaps.borrow_mut();
        let mut measure = MEASUREITEMSTRUCT {
            CtlType: ODT_MENU,
            itemID: bitmaps.items[0].centered_command.unwrap(),
            ..Default::default()
        };
        for (dpi, width, height) in [(96, 90, 19), (144, 135, 28), (192, 180, 38)] {
            bitmaps.resize(dpi).unwrap();
            assert!(bitmaps.measure_item(&mut measure));
            assert_eq!((measure.itemWidth, measure.itemHeight), (width, height));
        }
    }

    #[test]
    fn a_single_icon_submenu_keeps_enough_space_for_the_icon() {
        let model =
            WidgetryTrayMenu::new(vec![TrayMenuEntry::submenu("Actions", vec![test_icon()])])
                .unwrap()
                .with_single_icon_popup_width(8);
        let menu = NativeMenu::new(&model).unwrap();
        let mut bitmaps = menu.bitmaps.borrow_mut();
        bitmaps.resize(192).unwrap();
        let mut measure = MEASUREITEMSTRUCT {
            CtlType: ODT_MENU,
            itemID: bitmaps.items[0].centered_command.unwrap(),
            ..Default::default()
        };
        assert!(bitmaps.measure_item(&mut measure));
        assert_eq!((measure.itemWidth, measure.itemHeight), (32, 38));
    }

    #[test]
    fn a_failed_dpi_update_retains_the_previous_icon_layout_until_retry() {
        let menu = NativeMenu::new(&WidgetryTrayMenu::new(vec![test_icon()]).unwrap()).unwrap();
        let mut bitmaps = menu.bitmaps.borrow_mut();
        bitmaps.resize(96).unwrap();
        let item = &mut bitmaps.items[0];
        let menu_handle = std::mem::replace(&mut item.menu, null_mut());
        let mut measure = MEASUREITEMSTRUCT {
            CtlType: ODT_MENU,
            itemID: item.centered_command.unwrap(),
            ..Default::default()
        };

        let result = bitmaps.resize(192);
        bitmaps.items[0].menu = menu_handle;
        assert!(result.is_err());
        assert!(bitmaps.measure_item(&mut measure));
        assert_eq!((measure.itemWidth, measure.itemHeight), (120, 19));

        bitmaps.resize(192).unwrap();
        assert!(bitmaps.measure_item(&mut measure));
        assert_eq!((measure.itemWidth, measure.itemHeight), (240, 38));
    }

    #[test]
    fn native_submenu_bitmaps_follow_dpi_changes_in_both_directions() {
        let model = WidgetryTrayMenu::new(vec![TrayMenuEntry::submenu(
            "Actions",
            vec![test_icon(), TrayMenuEntry::item("open", "Open")],
        )])
        .unwrap()
        .with_single_icon_popup_width(90);
        let menu = NativeMenu::new(&model).unwrap();
        let mut bitmaps = menu.bitmaps.borrow_mut();
        for (dpi, size) in [(96, 16), (144, 24), (192, 32), (96, 16)] {
            bitmaps.resize(dpi).unwrap();
            assert_eq!(native_dimensions(&bitmaps.items[0]), (size, size));
        }
    }

    fn test_icon() -> TrayMenuEntry {
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(&[255, 0, 0, 255], 1, 1, ExtendedColorType::Rgba8)
            .unwrap();
        TrayMenuEntry::icon("quit", TrayMenuIcon::from_png(&png).unwrap())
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
