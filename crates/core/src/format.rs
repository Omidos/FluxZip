use crate::model::ArchiveFormat;
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Detect archive format from file extension (including multi-part `.zip.001`, `.7z.001`, and compound `.tar.*`).
pub fn detect_format_from_path(path: &Path) -> ArchiveFormat {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    // Strip numeric split-volume suffix like `.001`, `.002`
    let stripped = strip_volume_suffix(&name);

    if stripped.ends_with(".tar.gz") || stripped.ends_with(".tgz") {
        return ArchiveFormat::TarGz;
    }
    if stripped.ends_with(".tar.xz") || stripped.ends_with(".txz") {
        return ArchiveFormat::TarXz;
    }
    if stripped.ends_with(".tar.bz2") || stripped.ends_with(".tbz2") || stripped.ends_with(".tbz") {
        return ArchiveFormat::TarBz2;
    }
    if stripped.ends_with(".tar.zst") || stripped.ends_with(".tzst") {
        return ArchiveFormat::TarZst;
    }
    if stripped.ends_with(".zip") || stripped.ends_with(".zipx") {
        return ArchiveFormat::Zip;
    }
    if stripped.ends_with(".7z") {
        return ArchiveFormat::SevenZip;
    }
    if stripped.ends_with(".tar") {
        return ArchiveFormat::Tar;
    }
    if stripped.ends_with(".rar") {
        return ArchiveFormat::Rar;
    }
    if stripped.ends_with(".iso") {
        return ArchiveFormat::Iso;
    }
    if stripped.ends_with(".wim") {
        return ArchiveFormat::Wim;
    }
    if stripped.ends_with(".cab") {
        return ArchiveFormat::Cab;
    }
    if stripped.ends_with(".msi") {
        return ArchiveFormat::Msi;
    }
    if stripped.ends_with(".zst") {
        return ArchiveFormat::Zst;
    }
    if stripped.ends_with(".xz") {
        return ArchiveFormat::Xz;
    }
    if stripped.ends_with(".gz") {
        return ArchiveFormat::Gz;
    }
    if stripped.ends_with(".bz2") {
        return ArchiveFormat::Bz2;
    }

    ArchiveFormat::Unknown
}

/// Detect archive format by inspecting magic bytes, falling back to path extension.
pub fn detect_format(path: &Path) -> ArchiveFormat {
    let by_ext = detect_format_from_path(path);
    if by_ext != ArchiveFormat::Unknown {
        return by_ext;
    }

    let Ok(mut f) = File::open(path) else {
        return ArchiveFormat::Unknown;
    };
    let mut header = [0u8; 8];
    let n = f.read(&mut header).unwrap_or(0);
    if n >= 4 {
        // ZIP local header / empty archive / spanned
        if &header[..4] == b"PK\x03\x04"
            || &header[..4] == b"PK\x05\x06"
            || &header[..4] == b"PK\x07\x08"
        {
            return ArchiveFormat::Zip;
        }
        // 7z signature
        if n >= 6 && &header[..6] == b"7z\xBC\xAF\x27\x1C" {
            return ArchiveFormat::SevenZip;
        }
        // RAR4 / RAR5
        if n >= 7 && (&header[..7] == b"Rar!\x1A\x07\x00" || &header[..7] == b"Rar!\x1A\x07\x01") {
            return ArchiveFormat::Rar;
        }
        // Zstd
        if header[..4] == [0x28, 0xB5, 0x2F, 0xFD] {
            return ArchiveFormat::Zst;
        }
        // XZ
        if n >= 6 && header[..6] == [0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00] {
            return ArchiveFormat::Xz;
        }
        // GZIP
        if header[..2] == [0x1F, 0x8B] {
            return ArchiveFormat::Gz;
        }
        // BZIP2
        if &header[..3] == b"BZh" {
            return ArchiveFormat::Bz2;
        }
        // CAB
        if &header[..4] == b"MSCF" {
            return ArchiveFormat::Cab;
        }
    }

    ArchiveFormat::Unknown
}

fn strip_volume_suffix(name: &str) -> &str {
    if let Some((base, ext)) = name.rsplit_once('.')
        && ext.len() == 3
        && ext.bytes().all(|b| b.is_ascii_digit())
    {
        return base;
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn detects_compound_and_volume_extensions() {
        assert_eq!(detect_format_from_path(Path::new("backup.zip")), ArchiveFormat::Zip);
        assert_eq!(detect_format_from_path(Path::new("backup.zip.001")), ArchiveFormat::Zip);
        assert_eq!(detect_format_from_path(Path::new("data.7z")), ArchiveFormat::SevenZip);
        assert_eq!(detect_format_from_path(Path::new("data.7z.001")), ArchiveFormat::SevenZip);
        assert_eq!(detect_format_from_path(Path::new("db.tar.zst")), ArchiveFormat::TarZst);
        assert_eq!(detect_format_from_path(Path::new("logs.tar.gz")), ArchiveFormat::TarGz);
        assert_eq!(detect_format_from_path(Path::new("archive.rar")), ArchiveFormat::Rar);
        assert_eq!(detect_format_from_path(Path::new("disk.iso")), ArchiveFormat::Iso);
    }
}
