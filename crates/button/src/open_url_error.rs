use bevy::prelude::Entity;
use bevy_widgetry_diagnostics::{ErrorFrame, WidgetryFailure};
use std::{error::Error, fmt};
pub type OpenUrlFailure = WidgetryFailure<OpenUrlError>;

#[derive(Debug)]
pub enum OpenUrlRejection {
    UnsafeCharacters,
    Incomplete,
    UnsupportedScheme,
    MissingHost,
    UnsupportedFileAuthority,
    FileQueryOrFragment,
    InvalidFilePath,
    InvalidFilePathEncoding(std::str::Utf8Error),
    Parse(url::ParseError),
    Syntax(url::SyntaxViolation),
}

impl fmt::Display for OpenUrlRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsafeCharacters => f.write_str("URL 不能包含空白、控制字符或反斜杠"),
            Self::Incomplete => f.write_str("必须提供包含 :// 的完整 URL"),
            Self::UnsupportedScheme => f.write_str("仅支持 HTTP / HTTPS / file URL"),
            Self::MissingHost => f.write_str("URL 缺少主机"),
            Self::UnsupportedFileAuthority => f.write_str("文件 URI 的主机必须为空或 localhost"),
            Self::FileQueryOrFragment => f.write_str("文件 URI 不能包含查询或片段"),
            Self::InvalidFilePath => f.write_str("文件 URI 必须指向有效的 Windows 盘符绝对路径"),
            Self::InvalidFilePathEncoding(_) => f.write_str("文件 URI 路径不是有效的 UTF-8"),
            Self::Parse(_) => f.write_str("URL 解析失败"),
            Self::Syntax(violation) => f.write_str(violation.description()),
        }
    }
}

impl Error for OpenUrlRejection {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Parse(source) => Some(source),
            Self::InvalidFilePathEncoding(source) => Some(source),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub enum OpenUrlError {
    InvalidTarget {
        root: Entity,
    },
    MissingPart {
        root: Entity,
        part: &'static str,
    },
    MissingResource {
        root: Entity,
        resource: &'static str,
    },
    InvalidUrl {
        root: Entity,
        url: String,
        reason: OpenUrlRejection,
    },
    OpenBrowser {
        root: Entity,
        url: String,
        source: winsafe::co::ERROR,
    },
    OpenFile {
        root: Entity,
        url: String,
        path: String,
        source: winsafe::co::ERROR,
    },
}
impl fmt::Display for OpenUrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTarget { .. } => f.write_str("OpenUrl 目标不存在或类型不匹配"),
            Self::MissingPart { part, .. } => write!(f, "OpenUrl 缺失必要能力 {part}"),
            Self::MissingResource { resource, .. } => write!(f, "OpenUrl 缺失运行资源 {resource}"),
            Self::InvalidUrl { .. } => f.write_str("OpenUrl URL 无效"),
            Self::OpenBrowser { .. } => f.write_str("请求系统浏览器打开链接失败"),
            Self::OpenFile { .. } => f.write_str("请求系统关联程序打开文件失败"),
        }
    }
}
impl Error for OpenUrlError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::InvalidUrl { reason, .. } => Some(reason),
            Self::OpenBrowser { source, .. } | Self::OpenFile { source, .. } => Some(source),
            _ => None,
        }
    }
}
#[track_caller]
pub(crate) fn failure(kind: OpenUrlError, operation: &'static str) -> OpenUrlFailure {
    let context = match &kind {
        OpenUrlError::InvalidTarget { root } => ErrorFrame::new(operation).field("root", root),
        OpenUrlError::MissingPart { root, part } => ErrorFrame::new(operation)
            .field("root", root)
            .field("part", part),
        OpenUrlError::MissingResource { root, resource } => ErrorFrame::new(operation)
            .field("root", root)
            .field("resource", resource),
        OpenUrlError::InvalidUrl { root, url, .. }
        | OpenUrlError::OpenBrowser { root, url, .. } => ErrorFrame::new(operation)
            .field("root", root)
            .field("url", url),
        OpenUrlError::OpenFile {
            root, url, path, ..
        } => ErrorFrame::new(operation)
            .field("root", root)
            .field("url", url)
            .field("path", path),
    };
    OpenUrlFailure::new(kind, context)
}
