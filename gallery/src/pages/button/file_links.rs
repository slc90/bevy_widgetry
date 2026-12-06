use super::{ITEM_GAP, on_link_activated};
use crate::assets::FILE_LINK_SAMPLE_IMAGE;
use crate::diagnostics;
use crate::i18n::{ButtonKey, TextKey, localized};
use bevy::prelude::*;
use bevy_widgetry::button::{WidgetryLinkButton, WidgetryOpenUrl};
use bevy_widgetry::diagnostics::ErrorFrame;
use bevy_widgetry::text::WidgetryText;
use std::path::Path;

#[derive(Resource)]
pub(super) struct Samples {
    _directory: tempfile::TempDir,
    pub(super) urls: [String; 2],
}

pub(super) fn prepare(mut commands: Commands) -> Result {
    let directory = tempfile::Builder::new()
        .prefix("widgetry-gallery-file-links-")
        .tempdir()
        .map_err(|error| diagnostics::at(error, ErrorFrame::new("gallery.file_links.directory")))?;
    let text = write_sample(
        directory.path(),
        "Widget Gallery sample.txt",
        b"Widget Gallery local file link sample.\r\n",
    )?;
    let image = write_sample(
        directory.path(),
        "Widget Gallery logo.png",
        FILE_LINK_SAMPLE_IMAGE,
    )?;
    commands.insert_resource(Samples {
        _directory: directory,
        urls: [text, image],
    });
    Ok(())
}

fn write_sample(directory: &Path, filename: &str, contents: &[u8]) -> Result<String> {
    let path = directory.join(filename);
    std::fs::write(&path, contents).map_err(|error| {
        diagnostics::at(
            error,
            ErrorFrame::new("gallery.file_links.write").field("path", path.display()),
        )
    })?;
    let url = url::Url::from_file_path(&path)
        .ok()
        .filter(|url| WidgetryOpenUrl::supports_url(url.as_str()))
        .ok_or_else(|| {
            diagnostics::at(
                "示例路径无法转换为受支持的文件 URI",
                ErrorFrame::new("gallery.file_links.url").field("path", path.display()),
            )
        })?;
    Ok(url.into())
}

pub(super) fn scene(urls: Option<[String; 2]>) -> impl Scene {
    let unavailable = urls.is_none();
    bsn! {
        Node {
            width: percent(100), flex_direction: FlexDirection::Column,
            row_gap: px(ITEM_GAP), align_items: AlignItems::Start
        }
        Children [
            @localized(TextKey::Button(ButtonKey::LocalFileLinks)) WidgetryText--
            {urls.map(|[text, image]| bsn_list! {
                @WidgetryLinkButton { @url: {text} } Name("ButtonTextFileLink") on(on_link_activated)--
                @WidgetryLinkButton { @url: {image} } Name("ButtonImageFileLink") on(on_link_activated)
            })}--
            @{unavailable.then(|| bsn! {
                @localized(TextKey::Button(ButtonKey::LocalFileLinksUnavailable)) WidgetryText
            })}
        ]
    }
}
