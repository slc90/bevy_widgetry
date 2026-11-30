use crate::{TrayError, TrayFailure, native::MenuBitmaps};
use bevy::prelude::*;
use bevy_widgetry_diagnostics::ErrorFrame;
use image::{DynamicImage, RgbaImage, imageops};
use std::sync::Arc;
use std::{cell::RefCell, collections::HashSet, rc::Rc};
use tray_icon::menu::{
    CheckMenuItem, IsMenuItem, Menu, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayMenuIcon(Arc<RgbaImage>);

impl TrayMenuIcon {
    pub fn from_png(png: &[u8]) -> Result<Self, TrayFailure> {
        let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
            .map_err(|source| {
                TrayFailure::new(
                    TrayError::MenuIconDecode {
                        source: Box::new(source),
                    },
                    ErrorFrame::new("decode tray menu PNG"),
                )
            })?
            .into_rgba8();
        Ok(Self(Arc::new(image)))
    }

    pub(crate) fn rasterize(&self, size: u32) -> RgbaImage {
        let mut image = self.0.as_ref().clone();
        premultiply(&mut image);
        let scaled = if image.width().max(image.height()) == size {
            image
        } else {
            DynamicImage::ImageRgba8(image)
                .resize(size, size, imageops::FilterType::Triangle)
                .into_rgba8()
        };
        let left = (size - scaled.width()) / 2;
        let top = (size - scaled.height()) / 2;
        let mut bitmap = RgbaImage::new(size, size);
        imageops::replace(&mut bitmap, &scaled, i64::from(left), i64::from(top));
        bitmap
    }
}

fn premultiply(image: &mut RgbaImage) {
    const FULL_ALPHA: u16 = u8::MAX as u16;

    // Resize and the native 32-bit menu bitmap both expect premultiplied channels.
    for pixel in image.pixels_mut() {
        let [rgb @ .., alpha] = &mut pixel.0;
        let alpha = u16::from(*alpha);
        for channel in rgb {
            *channel = ((u16::from(*channel) * alpha + FULL_ALPHA / 2) / FULL_ALPHA) as u8;
        }
    }
}

#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct WidgetryTrayMenu {
    entries: Vec<TrayMenuEntry>,
    single_icon_popup_width: u16,
}

impl Default for WidgetryTrayMenu {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            single_icon_popup_width: 120,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayMenuEntry {
    Item {
        id: String,
        text: String,
        enabled: bool,
    },
    Icon {
        id: String,
        icon: TrayMenuIcon,
        enabled: bool,
    },
    Check {
        id: String,
        text: String,
        enabled: bool,
        checked: bool,
    },
    Separator,
    Submenu {
        text: String,
        enabled: bool,
        entries: Vec<Self>,
    },
}

impl TrayMenuEntry {
    pub fn item(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self::Item {
            id: id.into(),
            text: text.into(),
            enabled: true,
        }
    }

    pub fn icon(id: impl Into<String>, icon: TrayMenuIcon) -> Self {
        Self::Icon {
            id: id.into(),
            icon,
            enabled: true,
        }
    }

    pub fn submenu(text: impl Into<String>, entries: Vec<Self>) -> Self {
        Self::Submenu {
            text: text.into(),
            enabled: true,
            entries,
        }
    }

    pub fn check(id: impl Into<String>, text: impl Into<String>, checked: bool) -> Self {
        Self::Check {
            id: id.into(),
            text: text.into(),
            enabled: true,
            checked,
        }
    }

    pub fn with_enabled(mut self, value: bool) -> Self {
        match &mut self {
            Self::Item { enabled, .. }
            | Self::Icon { enabled, .. }
            | Self::Check { enabled, .. }
            | Self::Submenu { enabled, .. } => *enabled = value,
            Self::Separator => {}
        }
        self
    }
}

impl WidgetryTrayMenu {
    pub fn new(entries: Vec<TrayMenuEntry>) -> Result<Self, TrayFailure> {
        fn validate(
            entries: &[TrayMenuEntry],
            ids: &mut HashSet<String>,
        ) -> Result<(), TrayFailure> {
            for entry in entries {
                match entry {
                    TrayMenuEntry::Item { id, .. }
                    | TrayMenuEntry::Icon { id, .. }
                    | TrayMenuEntry::Check { id, .. }
                        if !ids.insert(id.clone()) =>
                    {
                        return Err(TrayFailure::new(
                            TrayError::DuplicateMenuId { id: id.clone() },
                            ErrorFrame::new("validate tray menu").field("item", id),
                        ));
                    }
                    TrayMenuEntry::Submenu { entries, .. } => validate(entries, ids)?,
                    _ => {}
                }
            }
            Ok(())
        }
        validate(&entries, &mut HashSet::new())?;
        Ok(Self {
            entries,
            ..Self::default()
        })
    }

    /// Sets the content width in logical pixels for popups whose only item is an icon.
    ///
    /// This applies to the root menu and its submenus. The default is 120, and the
    /// content width is at least the icon width. Windows adds the popup frame separately.
    pub fn with_single_icon_popup_width(mut self, width: u16) -> Self {
        self.single_icon_popup_width = width;
        self
    }

    pub fn entries(&self) -> &[TrayMenuEntry] {
        &self.entries
    }

    pub fn entry(&self, id: &str) -> Option<&TrayMenuEntry> {
        fn find<'a>(entries: &'a [TrayMenuEntry], id: &str) -> Option<&'a TrayMenuEntry> {
            entries.iter().find_map(|entry| match entry {
                TrayMenuEntry::Item { id: key, .. }
                | TrayMenuEntry::Icon { id: key, .. }
                | TrayMenuEntry::Check { id: key, .. }
                    if key == id =>
                {
                    Some(entry)
                }
                TrayMenuEntry::Submenu { entries, .. } => find(entries, id),
                _ => None,
            })
        }
        find(&self.entries, id)
    }

    pub(crate) fn accepts_activation(&self, id: &str) -> bool {
        fn accepts(entries: &[TrayMenuEntry], id: &str) -> bool {
            entries.iter().any(|entry| match entry {
                TrayMenuEntry::Item {
                    id: key, enabled, ..
                }
                | TrayMenuEntry::Icon {
                    id: key, enabled, ..
                }
                | TrayMenuEntry::Check {
                    id: key, enabled, ..
                } => key == id && *enabled,
                TrayMenuEntry::Submenu {
                    enabled, entries, ..
                } => *enabled && accepts(entries, id),
                TrayMenuEntry::Separator => false,
            })
        }
        accepts(&self.entries, id)
    }

    pub fn replace(&mut self, entries: Vec<TrayMenuEntry>) -> Result<bool, TrayFailure> {
        let next = Self::new(entries)?;
        if self.entries == next.entries {
            return Ok(false);
        }
        self.entries = next.entries;
        Ok(true)
    }

    pub fn edit(
        &mut self,
        edit: impl FnOnce(&mut Vec<TrayMenuEntry>),
    ) -> Result<bool, TrayFailure> {
        let mut next = self.entries.clone();
        edit(&mut next);
        self.replace(next)
    }

    pub fn set_text(&mut self, id: &str, text: impl Into<String>) -> Result<bool, TrayFailure> {
        let text = text.into();
        self.update_item(id, |entry| {
            match entry {
                TrayMenuEntry::Item { text: value, .. }
                | TrayMenuEntry::Check { text: value, .. } => *value = text,
                _ => {
                    return Err(TrayFailure::new(
                        TrayError::NotTextItem { id: id.into() },
                        ErrorFrame::new("set tray menu text").field("item", id),
                    ));
                }
            }
            Ok(())
        })
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<bool, TrayFailure> {
        self.update_item(id, |entry| {
            match entry {
                TrayMenuEntry::Item { enabled: value, .. }
                | TrayMenuEntry::Icon { enabled: value, .. }
                | TrayMenuEntry::Check { enabled: value, .. } => *value = enabled,
                _ => {}
            }
            Ok(())
        })
    }

    pub fn set_checked(&mut self, id: &str, checked: bool) -> Result<bool, TrayFailure> {
        self.update_item(id, |entry| match entry {
            TrayMenuEntry::Check { checked: value, .. } => {
                *value = checked;
                Ok(())
            }
            _ => Err(TrayFailure::new(
                TrayError::NotCheckItem { id: id.into() },
                ErrorFrame::new("set tray menu check state").field("item", id),
            )),
        })
    }

    fn update_item(
        &mut self,
        id: &str,
        update: impl FnOnce(&mut TrayMenuEntry) -> Result<(), TrayFailure>,
    ) -> Result<bool, TrayFailure> {
        fn find<'a>(entries: &'a mut [TrayMenuEntry], id: &str) -> Option<&'a mut TrayMenuEntry> {
            entries.iter_mut().find_map(|entry| match entry {
                TrayMenuEntry::Item { id: key, .. }
                | TrayMenuEntry::Icon { id: key, .. }
                | TrayMenuEntry::Check { id: key, .. }
                    if key == id =>
                {
                    Some(entry)
                }
                TrayMenuEntry::Submenu { entries, .. } => find(entries, id),
                _ => None,
            })
        }
        let mut next = self.entries.clone();
        let entry = find(&mut next, id).ok_or_else(|| {
            TrayFailure::new(
                TrayError::MissingMenuItem { id: id.into() },
                ErrorFrame::new("update tray menu item").field("item", id),
            )
        })?;
        update(entry)?;
        self.replace(next)
    }
}

pub(crate) struct NativeMenu {
    // The menu can reference its item bitmaps until the native menu is destroyed.
    pub(crate) root: Menu,
    pub(crate) routes: Vec<(MenuId, String, bool)>,
    pub(crate) bitmaps: Rc<RefCell<MenuBitmaps>>,
}

impl NativeMenu {
    pub(crate) fn new(model: &WidgetryTrayMenu) -> Result<Self, TrayFailure> {
        let root = Menu::new();
        let mut routes = Vec::new();
        for entry in model.entries() {
            let item = build_entry(entry, &mut routes)?;
            root.append(item.as_ref()).map_err(menu_failure)?;
        }
        let bitmaps = Rc::new(RefCell::new(MenuBitmaps::new(
            &root,
            model.entries(),
            model.single_icon_popup_width,
        )?));
        let menu = Self {
            root,
            routes,
            bitmaps,
        };
        menu.bitmaps.borrow_mut().apply_system_dpi()?;
        crate::native::verify_menu(&menu.root, model.entries())?;
        Ok(menu)
    }
}

fn build_entry(
    entry: &TrayMenuEntry,
    routes: &mut Vec<(MenuId, String, bool)>,
) -> Result<Box<dyn IsMenuItem>, TrayFailure> {
    Ok(match entry {
        TrayMenuEntry::Item { id, text, enabled } => {
            let item = MenuItem::new(text, *enabled, None);
            routes.push((item.id().clone(), id.clone(), false));
            Box::new(item)
        }
        TrayMenuEntry::Icon { id, enabled, .. } => {
            let item = MenuItem::new("", *enabled, None);
            routes.push((item.id().clone(), id.clone(), false));
            Box::new(item)
        }
        TrayMenuEntry::Check {
            id,
            text,
            enabled,
            checked,
        } => {
            let item = CheckMenuItem::new(text, *enabled, *checked, None);
            routes.push((item.id().clone(), id.clone(), true));
            Box::new(item)
        }
        TrayMenuEntry::Separator => Box::new(PredefinedMenuItem::separator()),
        TrayMenuEntry::Submenu {
            text,
            entries,
            enabled,
        } => {
            let submenu = Submenu::new(text, *enabled);
            for entry in entries {
                let item = build_entry(entry, routes)?;
                submenu.append(item.as_ref()).map_err(menu_failure)?;
            }
            Box::new(submenu)
        }
    })
}

fn menu_failure(source: tray_icon::menu::Error) -> TrayFailure {
    TrayFailure::new(
        TrayError::Menu { source },
        ErrorFrame::new("create tray menu"),
    )
}

#[cfg(test)]
#[allow(clippy::disallowed_macros)]
mod tests {
    use super::*;
    use image::{ImageEncoder, codecs::png::PngEncoder};

    fn encode_png(pixels: &RgbaImage) -> Vec<u8> {
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(
                pixels,
                pixels.width(),
                pixels.height(),
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        png
    }

    #[test]
    fn retains_source_pixels_for_higher_dpi_menus() {
        let png = encode_png(&RgbaImage::from_pixel(64, 32, image::Rgba([255; 4])));
        let icon = TrayMenuIcon::from_png(&png).unwrap();
        assert_eq!(icon.0.dimensions(), (64, 32));
    }

    #[test]
    fn fits_rectangular_png_in_square_menu_bitmap_without_stretching() {
        let red = image::Rgba([229, 57, 53, 255]);
        let png = encode_png(&RgbaImage::from_pixel(32, 16, red));
        let bitmap = TrayMenuIcon::from_png(&png).unwrap().rasterize(16);
        assert_eq!(bitmap.dimensions(), (16, 16));
        assert_eq!(bitmap.get_pixel(0, 3).0[3], 0);
        assert_eq!(*bitmap.get_pixel(0, 4), red);
        assert_eq!(*bitmap.get_pixel(15, 11), red);
        assert_eq!(bitmap.get_pixel(15, 12).0[3], 0);
    }

    #[test]
    fn resized_menu_png_blends_transparency_without_darkening_edges() {
        let pixels = RgbaImage::from_fn(32, 32, |x, _| {
            image::Rgba(if x < 16 { [255; 4] } else { [0; 4] })
        });
        let bitmap = TrayMenuIcon::from_png(&encode_png(&pixels))
            .unwrap()
            .rasterize(16);
        let edges: Vec<_> = bitmap
            .pixels()
            .filter(|pixel| (1..255).contains(&pixel.0[3]))
            .collect();
        assert!(!edges.is_empty());
        assert!(edges.iter().all(|pixel| pixel.0[..3] == [pixel.0[3]; 3]));
    }

    #[test]
    fn rejects_truncated_menu_png_with_original_image_error() {
        let failure = TrayMenuIcon::from_png(b"\x89PNG\r\n\x1a\n").unwrap_err();
        assert!(matches!(failure.kind(), TrayError::MenuIconDecode { .. }));
        let source = std::error::Error::source(failure.kind()).unwrap();
        assert!(source.is::<image::ImageError>());
    }

    #[test]
    fn model_edits_are_atomic_and_update_nested_items_by_stable_id() {
        let mut menu = WidgetryTrayMenu::new(vec![TrayMenuEntry::submenu(
            "More",
            vec![
                TrayMenuEntry::item("open", "Open"),
                TrayMenuEntry::check("mute", "Mute", false),
            ],
        )])
        .unwrap();
        assert!(menu.set_text("open", "Restore").unwrap());
        assert!(!menu.set_text("open", "Restore").unwrap());
        assert!(menu.set_enabled("open", false).unwrap());
        assert!(menu.set_checked("mute", true).unwrap());
        assert!(matches!(
            menu.entry("mute"),
            Some(TrayMenuEntry::Check { checked: true, .. })
        ));
        let before = menu.clone();
        assert!(
            menu.edit(|entries| entries.push(TrayMenuEntry::item("mute", "Duplicate")))
                .is_err()
        );
        assert_eq!(menu, before);
        assert!(menu.set_checked("open", true).is_err());
        assert!(menu.set_text("absent", "Missing").is_err());
        assert_eq!(menu, before);
        assert!(
            menu.edit(|entries| {
                if let TrayMenuEntry::Submenu { entries, .. } = &mut entries[0] {
                    entries.insert(1, TrayMenuEntry::Separator);
                    entries.push(TrayMenuEntry::item("dynamic", "Dynamic"));
                    entries.swap(0, 2);
                }
            })
            .unwrap()
        );
        assert!(menu.entry("dynamic").is_some());
        assert!(menu.edit(|entries| entries.clear()).unwrap());
        assert!(menu.entries().is_empty());
    }

    #[test]
    fn duplicate_business_ids_are_rejected_across_submenus() {
        let failure = WidgetryTrayMenu::new(vec![
            TrayMenuEntry::item("open", "Open"),
            TrayMenuEntry::submenu("More", vec![TrayMenuEntry::item("open", "Again")]),
        ])
        .unwrap_err();
        assert!(matches!(failure.kind(), TrayError::DuplicateMenuId { id } if id == "open"));
    }

    #[test]
    fn native_tree_preserves_order_and_only_routes_actions() {
        let model = WidgetryTrayMenu::new(vec![
            TrayMenuEntry::item("open", "Open"),
            TrayMenuEntry::Separator,
            TrayMenuEntry::submenu("More", vec![TrayMenuEntry::item("quit", "Quit")]),
        ])
        .unwrap();
        let native = NativeMenu::new(&model).unwrap();
        let items = native.root.items();
        assert_eq!(items[0].as_menuitem().unwrap().text(), "Open");
        assert!(items[1].as_predefined_menuitem().is_some());
        let submenu = items[2].as_submenu().unwrap();
        assert_eq!(submenu.text(), "More");
        assert_eq!(submenu.items()[0].as_menuitem().unwrap().text(), "Quit");
        assert_eq!(native.routes.len(), 2);
        assert_eq!(native.routes[0].1, "open");
        assert_eq!(native.routes[1].1, "quit");
        let other = NativeMenu::new(&model).unwrap();
        assert_ne!(native.routes[0].0, other.routes[0].0);
    }
}
