//! Finding files in the folders the user added.

use crate::library::Kind;

/// What kind of file a name is, from its extension. Case does not matter.
pub fn kind_of(name: &str) -> Kind {
    let ext = match name.rsplit_once('.') {
        Some((_, ext)) => ext.to_ascii_lowercase(),
        None => return Kind::Other,
    };
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "heic" | "heif" | "cr2"
        | "cr3" | "nef" | "arw" | "dng" | "orf" | "rw2" | "raf" => Kind::Photo,
        "mp4" | "mov" | "m4v" | "avi" | "mkv" | "wmv" | "mts" | "m2ts" | "3gp" | "webm" => Kind::Video,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "txt"
        | "rtf" => Kind::Document,
        _ => Kind::Other,
    }
}
