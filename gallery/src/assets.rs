mod constants;
mod cursor_animation;
mod cursors;
pub(crate) use cursor_animation::GalleryCursorAnimation;
pub(crate) use cursors::GalleryCursorImage;

use bevy::asset::io::embedded::{EmbeddedAssetRegistry, watched_path};
use bevy::asset::{AssetPath, embedded_path};
use bevy::prelude::*;
use constants::{
    BASIC_REPLAY_WAVEFORM, BUTTON_STAR_ICON, CANVAS_CHARACTER_REFERENCE, CANVAS_STICKERS_REFERENCE,
    EMBEDDED_SOURCE, LOGO_ICON, SPLASH_FRAMES, WINDOW_BACKGROUND_1_IMAGE,
    WINDOW_BACKGROUND_2_IMAGE,
};

pub(crate) struct GalleryAssetPlugin;

pub(crate) const TRAY_ICON: &[u8] = include_bytes!("assets/icons/widget_gallery_exe.ico");
pub(crate) const TRAY_EXIT_ICON: &[u8] = include_bytes!("assets/icons/tray-power-off.png");
pub(crate) const FILE_LINK_SAMPLE_IMAGE: &[u8] =
    include_bytes!("assets/icons/widget_gallery_taskbar.png");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum GalleryIcon {
    Logo,
    ButtonStar,
}

#[derive(Clone, Copy)]
pub(crate) enum GalleryImage {
    WindowBackground1,
    WindowBackground2,
    CanvasCharacterReference,
    CanvasStickersReference,
}

impl GalleryImage {
    pub(crate) fn path(self) -> AssetPath<'static> {
        AssetPath::from_path_buf(match self {
            Self::WindowBackground1 => embedded_path!(WINDOW_BACKGROUND_1_IMAGE.0),
            Self::WindowBackground2 => embedded_path!(WINDOW_BACKGROUND_2_IMAGE.0),
            Self::CanvasCharacterReference => embedded_path!(CANVAS_CHARACTER_REFERENCE.0),
            Self::CanvasStickersReference => embedded_path!(CANVAS_STICKERS_REFERENCE.0),
        })
        .with_source(EMBEDDED_SOURCE)
    }
}

impl GalleryIcon {
    pub(crate) fn path(self) -> AssetPath<'static> {
        let path = match self {
            Self::Logo => embedded_path!(LOGO_ICON.0),
            Self::ButtonStar => embedded_path!(BUTTON_STAR_ICON.0),
        };
        AssetPath::from_path_buf(path).with_source(EMBEDDED_SOURCE)
    }
}

impl Plugin for GalleryAssetPlugin {
    fn build(&self, app: &mut App) {
        {
            let embedded = app.world_mut().resource_mut::<EmbeddedAssetRegistry>();
            cursors::register(&embedded);
            for (path, bytes) in [
                LOGO_ICON,
                BUTTON_STAR_ICON,
                BASIC_REPLAY_WAVEFORM,
                WINDOW_BACKGROUND_1_IMAGE,
                WINDOW_BACKGROUND_2_IMAGE,
                CANVAS_CHARACTER_REFERENCE,
                CANVAS_STICKERS_REFERENCE,
            ]
            .into_iter()
            .chain(SPLASH_FRAMES)
            {
                embedded.insert_asset(watched_path(file!(), path), &embedded_path!(path), bytes);
            }
        }
        app.init_asset::<crate::waveform_data::ReplayAsset>()
            .init_asset_loader::<crate::waveform_data::ReplayLoader>();
    }
}

pub(crate) fn splash_frames() -> impl Iterator<Item = AssetPath<'static>> {
    SPLASH_FRAMES
        .into_iter()
        .enumerate()
        .map(|(index, (path, _))| {
            let path =
                if index == 0 && std::env::var("GALLERY_SPLASH_FAULT").as_deref() == Ok("asset") {
                    "assets/splash/frames/missing.png"
                } else {
                    path
                };
            AssetPath::from_path_buf(embedded_path!(path)).with_source(EMBEDDED_SOURCE)
        })
}

pub(crate) enum GalleryWaveform {
    BasicReplay,
}

impl GalleryWaveform {
    pub(crate) fn path(self) -> AssetPath<'static> {
        AssetPath::from_path_buf(match self {
            Self::BasicReplay => embedded_path!(BASIC_REPLAY_WAVEFORM.0),
        })
        .with_source(EMBEDDED_SOURCE)
    }
}
