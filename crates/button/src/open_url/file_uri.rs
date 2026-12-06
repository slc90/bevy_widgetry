use super::OpenUrlRejection;
use percent_encoding::percent_decode_str;

pub(super) fn local_path(authority_and_path: &str) -> Result<String, OpenUrlRejection> {
    if authority_and_path.contains(['?', '#']) {
        return Err(OpenUrlRejection::FileQueryOrFragment);
    }
    let (authority, path) = authority_and_path
        .split_once('/')
        .unwrap_or((authority_and_path, ""));
    if !authority.is_empty() && !authority.eq_ignore_ascii_case("localhost") {
        return Err(OpenUrlRejection::UnsupportedFileAuthority);
    }
    let (drive, segments) = path
        .split_once('/')
        .ok_or(OpenUrlRejection::InvalidFilePath)?;
    if !matches!(drive.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':']) {
        return Err(OpenUrlRejection::InvalidFilePath);
    }

    let mut path = String::with_capacity(path.len());
    path.push_str(drive);
    path.push('\\');
    for segment in segments.split_inclusive('/') {
        let name = segment.strip_suffix('/').unwrap_or(segment);
        // A literal '%' cannot be distinguished from a malformed escape after decoding.
        for (offset, _) in name.match_indices('%') {
            if !name
                .as_bytes()
                .get(offset + 1..offset + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
            {
                return Err(OpenUrlRejection::Syntax(
                    url::SyntaxViolation::PercentDecode,
                ));
            }
        }
        let name = percent_decode_str(name)
            .decode_utf8()
            .map_err(OpenUrlRejection::InvalidFilePathEncoding)?;
        if !valid_windows_name(&name) {
            return Err(OpenUrlRejection::InvalidFilePath);
        }
        path.push_str(&name);
        if segment.ends_with('/') {
            path.push('\\');
        }
    }
    Ok(path)
}

fn valid_windows_name(name: &str) -> bool {
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.chars().any(|ch| ch.is_control())
        || name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*'])
    {
        return false;
    }
    // Windows also treats device names followed by an extension as references to the device.
    let stem = name
        .split_once('.')
        .map_or(name, |(stem, _)| stem)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|number| {
            matches!(
                number,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}
