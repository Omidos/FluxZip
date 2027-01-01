//! Read-only disk image and partition table inspection for FluxFiles (#35, #29, #37).
//!
//! Pure-Rust, zero external tools, strictly read-only (`File::open`).
//! Never follows external backing/parent file references automatically and never
//! writes to or formats source images.

use serde::Serialize;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// Detected container/image format from magic bytes (independent of extension).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiskImageFormat {
    Iso9660,
    VmdkSparse,
    VmdkDescriptor,
    Vhdx,
    Vhd,
    Vdi,
    Qcow1,
    Qcow2,
    ParallelsHdd,
    RawDisk,
    Unknown,
}

impl DiskImageFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Iso9660 => "ISO 9660",
            Self::VmdkSparse => "VMware VMDK (sparse)",
            Self::VmdkDescriptor => "VMware VMDK (descriptor)",
            Self::Vhdx => "Hyper-V VHDX",
            Self::Vhd => "Hyper-V VHD",
            Self::Vdi => "VirtualBox VDI",
            Self::Qcow1 => "QEMU QCOW1",
            Self::Qcow2 => "QEMU QCOW2",
            Self::ParallelsHdd => "Parallels HDD/HDS",
            Self::RawDisk => "RAW/IMG",
            Self::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PartitionTableKind {
    Gpt,
    Mbr,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PartitionEntry {
    pub index: u32,
    pub name: Option<String>,
    pub type_code: String,
    pub start_lba: u64,
    pub end_lba: u64,
    pub size_bytes: u64,
    pub bootable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiskImageInfo {
    pub format: DiskImageFormat,
    pub format_label: String,
    pub file_size_bytes: u64,
    pub read_only: bool,
    pub partition_table: PartitionTableKind,
    pub partitions: Vec<PartitionEntry>,
    pub requires_parent_file: bool,
    pub parent_reference_hint: Option<String>,
    pub is_encrypted: bool,
    pub warnings: Vec<String>,
}

const MAX_HEADER_READ: usize = 64 * 1024;
const SECTOR_SIZE: u64 = 512;
const ISO_PVD_OFFSETS: [u64; 3] = [0x8000, 0x8800, 0x9000];
const VHD_COOKIE: &[u8; 8] = b"conectix";
const VHDX_SIGNATURE: &[u8; 8] = b"vhdxfile";
const VDI_SIGNATURE: u32 = 0xBEDA_107F;
const QCOW_MAGIC: &[u8; 4] = b"QFI\xfb";
const VMDK_SPARSE_MAGIC: &[u8; 4] = b"KDMV";
const PARALLELS_MAGIC_1: &[u8; 16] = b"WithoutFreeSpace";
const PARALLELS_MAGIC_2: &[u8; 16] = b"WithouFreSpacExt";
const GPT_SIGNATURE: &[u8; 8] = b"EFI PART";

/// Inspect a disk image strictly read-only. Returns structured metadata and warnings.
pub fn inspect_disk_image(path: &Path) -> io::Result<DiskImageInfo> {
    let mut file = File::open(path)?;
    let file_size = file.metadata()?.len();

    let mut head = vec![0u8; (file_size as usize).min(MAX_HEADER_READ)];
    file.read_exact(&mut head)?;

    let mut warnings = Vec::new();
    let mut requires_parent_file = false;
    let mut parent_reference_hint = None;
    let mut is_encrypted = false;

    let format = detect_format(&mut file, file_size, &head, &mut requires_parent_file, &mut parent_reference_hint, &mut is_encrypted, &mut warnings)?;

    let (partition_table, partitions) = if matches!(format, DiskImageFormat::RawDisk) {
        inspect_partition_table(&mut file, file_size, &mut warnings)?
    } else if matches!(format, DiskImageFormat::Iso9660) {
        (PartitionTableKind::None, Vec::new())
    } else {
        // Container formats (VMDK/VHD/VHDX/VDI/QCOW/Parallels) require format-specific block translation
        // before raw LBA partition parsing is valid.
        (PartitionTableKind::None, Vec::new())
    };

    if requires_parent_file {
        warnings.push(
            "Image references a parent/base disk. FluxFiles will not open external references automatically; select the base disk explicitly."
                .into(),
        );
    }
    if is_encrypted {
        warnings.push("Image appears encrypted. Unlocking is not yet supported in this read-only inspector.".into());
    }
    if file_size == 0 {
        warnings.push("Image file is empty (0 bytes).".into());
    }

    Ok(DiskImageInfo {
        format,
        format_label: format.label().to_owned(),
        file_size_bytes: file_size,
        read_only: true,
        partition_table,
        partitions,
        requires_parent_file,
        parent_reference_hint,
        is_encrypted,
        warnings,
    })
}

fn detect_format(
    file: &mut File,
    file_size: u64,
    head: &[u8],
    requires_parent_file: &mut bool,
    parent_reference_hint: &mut Option<String>,
    is_encrypted: &mut bool,
    warnings: &mut Vec<String>,
) -> io::Result<DiskImageFormat> {
    // 1. VHDX
    if head.len() >= 8 && &head[..8] == VHDX_SIGNATURE {
        return Ok(DiskImageFormat::Vhdx);
    }

    // 2. QCOW / QCOW2
    if head.len() >= 8 && &head[..4] == QCOW_MAGIC {
        let version = u32::from_be_bytes([head[4], head[5], head[6], head[7]]);
        if version == 2 || version == 3 {
            if head.len() >= 36 {
                let backing_offset = u64::from_be_bytes(head[8..16].try_into().unwrap());
                if backing_offset != 0 {
                    *requires_parent_file = true;
                    if let Some(hint) = read_qcow_backing_hint(file, file_size, backing_offset, head) {
                        *parent_reference_hint = Some(hint);
                    }
                }
                let crypt_method = u32::from_be_bytes(head[32..36].try_into().unwrap());
                if crypt_method != 0 {
                    *is_encrypted = true;
                }
            } else {
                warnings.push("QCOW2 header is truncated.".into());
            }
            return Ok(DiskImageFormat::Qcow2);
        }
        if version == 1 {
            if head.len() >= 36 {
                let backing_offset = u64::from_be_bytes(head[8..16].try_into().unwrap());
                if backing_offset != 0 {
                    *requires_parent_file = true;
                }
                let crypt_method = u32::from_be_bytes(head[32..36].try_into().unwrap());
                if crypt_method != 0 {
                    *is_encrypted = true;
                }
            }
            return Ok(DiskImageFormat::Qcow1);
        }
        warnings.push(format!("Unsupported QCOW version: {version}"));
    }

    // 3. VMDK sparse extent
    if head.len() >= 4 && &head[..4] == VMDK_SPARSE_MAGIC {
        return Ok(DiskImageFormat::VmdkSparse);
    }

    // 4. VMDK text descriptor
    if head.starts_with(b"# Disk DescriptorFile") {
        let text = String::from_utf8_lossy(&head[..head.len().min(8192)]);
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("parentFileNameHint=") {
                *requires_parent_file = true;
                let cleaned = rest.trim().trim_matches('"');
                if !cleaned.is_empty() {
                    *parent_reference_hint = Some(cleaned.to_owned());
                }
            }
        }
        return Ok(DiskImageFormat::VmdkDescriptor);
    }

    // 5. VirtualBox VDI (signature at offset 0x40)
    if head.len() >= 0x44 {
        let sig = u32::from_le_bytes([head[0x40], head[0x41], head[0x42], head[0x43]]);
        if sig == VDI_SIGNATURE {
            return Ok(DiskImageFormat::Vdi);
        }
    }

    // 6. Parallels HDD/HDS
    if head.len() >= 16 && (&head[..16] == PARALLELS_MAGIC_1 || &head[..16] == PARALLELS_MAGIC_2) {
        return Ok(DiskImageFormat::ParallelsHdd);
    }

    // 7. VHD (512-byte footer at EOF)
    if file_size >= 512 {
        let mut footer = [0u8; 512];
        file.seek(SeekFrom::End(-512))?;
        file.read_exact(&mut footer)?;
        if &footer[..8] == VHD_COOKIE {
            let disk_type = u32::from_be_bytes([footer[60], footer[61], footer[62], footer[63]]);
            if disk_type == 4 {
                *requires_parent_file = true;
            }
            return Ok(DiskImageFormat::Vhd);
        }
    }

    // 8. ISO 9660 volume descriptor ("CD001" at descriptor offset + 1)
    for offset in ISO_PVD_OFFSETS {
        if file_size >= offset + 6 {
            let mut magic = [0u8; 5];
            file.seek(SeekFrom::Start(offset + 1))?;
            file.read_exact(&mut magic)?;
            if &magic == b"CD001" {
                return Ok(DiskImageFormat::Iso9660);
            }
        }
    }

    // 9. Raw disk with MBR or GPT
    if has_gpt_header(head) || has_mbr_signature(head) {
        return Ok(DiskImageFormat::RawDisk);
    }

    Ok(DiskImageFormat::Unknown)
}

fn read_qcow_backing_hint(file: &mut File, file_size: u64, offset: u64, head: &[u8]) -> Option<String> {
    if head.len() < 20 {
        return None;
    }
    let size = u32::from_be_bytes([head[16], head[17], head[18], head[19]]) as u64;
    if size == 0 || size > 4096 || offset.checked_add(size)? > file_size {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    file.seek(SeekFrom::Start(offset)).ok()?;
    file.read_exact(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn has_mbr_signature(head: &[u8]) -> bool {
    head.len() >= 512 && head[510] == 0x55 && head[511] == 0xAA
}

fn has_gpt_header(head: &[u8]) -> bool {
    head.len() >= 520 && &head[512..520] == GPT_SIGNATURE
}

fn inspect_partition_table(
    file: &mut File,
    file_size: u64,
    warnings: &mut Vec<String>,
) -> io::Result<(PartitionTableKind, Vec<PartitionEntry>)> {
    let mut first_two = vec![0u8; (file_size as usize).min(1024)];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut first_two)?;

    // Prefer GPT when present at LBA 1.
    if has_gpt_header(&first_two) {
        match parse_gpt(file, file_size, &first_two[512..]) {
            Ok(entries) => return Ok((PartitionTableKind::Gpt, entries)),
            Err(msg) => {
                warnings.push(format!("GPT header detected but could not be parsed cleanly: {msg}"));
                return Ok((PartitionTableKind::Gpt, Vec::new()));
            }
        }
    }

    if has_mbr_signature(&first_two) {
        let entries = parse_mbr(&first_two[..512]);
        return Ok((PartitionTableKind::Mbr, entries));
    }

    Ok((PartitionTableKind::None, Vec::new()))
}

fn parse_mbr(sector0: &[u8]) -> Vec<PartitionEntry> {
    let mut out = Vec::new();
    for i in 0..4usize {
        let base = 446 + i * 16;
        let status = sector0[base];
        let part_type = sector0[base + 4];
        let start_lba = u32::from_le_bytes(sector0[base + 8..base + 12].try_into().unwrap()) as u64;
        let sector_count = u32::from_le_bytes(sector0[base + 12..base + 16].try_into().unwrap()) as u64;
        if part_type == 0 || sector_count == 0 {
            continue;
        }
        let end_lba = start_lba.saturating_add(sector_count).saturating_sub(1);
        out.push(PartitionEntry {
            index: (i + 1) as u32,
            name: None,
            type_code: format!("0x{part_type:02X}"),
            start_lba,
            end_lba,
            size_bytes: sector_count.saturating_mul(SECTOR_SIZE),
            bootable: status == 0x80,
        });
    }
    out
}

fn parse_gpt(file: &mut File, file_size: u64, hdr: &[u8]) -> Result<Vec<PartitionEntry>, &'static str> {
    if hdr.len() < 92 {
        return Err("truncated GPT header");
    }
    let entries_lba = u64::from_le_bytes(hdr[72..80].try_into().unwrap());
    let num_entries = u32::from_le_bytes(hdr[80..84].try_into().unwrap()).min(128) as usize;
    let entry_size = u32::from_le_bytes(hdr[84..88].try_into().unwrap()) as usize;
    if entry_size < 128 || entry_size > 4096 {
        return Err("invalid GPT partition entry size");
    }

    let table_offset = entries_lba.checked_mul(SECTOR_SIZE).ok_or("GPT offset overflow")?;
    let table_bytes = (num_entries as u64).checked_mul(entry_size as u64).ok_or("GPT size overflow")?;
    if table_offset.checked_add(table_bytes).ok_or("GPT end overflow")? > file_size {
        return Err("GPT partition array exceeds image size");
    }

    let mut table = vec![0u8; table_bytes as usize];
    file.seek(SeekFrom::Start(table_offset)).map_err(|_| "seek failed")?;
    file.read_exact(&mut table).map_err(|_| "read failed")?;

    let mut out = Vec::new();
    for i in 0..num_entries {
        let entry = &table[i * entry_size..(i + 1) * entry_size];
        let type_guid = &entry[0..16];
        if type_guid.iter().all(|&b| b == 0) {
            continue;
        }
        let start_lba = u64::from_le_bytes(entry[32..40].try_into().unwrap());
        let end_lba = u64::from_le_bytes(entry[40..48].try_into().unwrap());
        let name_units: Vec<u16> = entry[56..128]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&u| u != 0)
            .collect();
        let name = if name_units.is_empty() {
            None
        } else {
            Some(String::from_utf16_lossy(&name_units))
        };
        let sectors = if end_lba >= start_lba {
            end_lba - start_lba + 1
        } else {
            0
        };
        out.push(PartitionEntry {
            index: (i + 1) as u32,
            name,
            type_code: format_guid_le(type_guid),
            start_lba,
            end_lba,
            size_bytes: sectors.saturating_mul(SECTOR_SIZE),
            bootable: false,
        });
    }
    Ok(out)
}

fn format_guid_le(b: &[u8]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[3], b[2], b[1], b[0], b[5], b[4], b[7], b[6], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("fluxfiles_disk_img_{label}_{}_{id}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_fixture(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
        let p = dir.join(name);
        fs::write(&p, data).unwrap();
        p
    }

    #[test]
    fn detects_qcow2_backing_and_encryption_without_following() {
        let dir = TempDir::new("t");
        let mut buf = vec![0u8; 1024];
        buf[..4].copy_from_slice(b"QFI\xfb");
        buf[4..8].copy_from_slice(&3u32.to_be_bytes());
        buf[8..16].copy_from_slice(&256u64.to_be_bytes()); // backing offset
        let parent = b"../outside-secret-base.qcow2";
        buf[16..20].copy_from_slice(&(parent.len() as u32).to_be_bytes()); // backing size
        buf[32..36].copy_from_slice(&2u32.to_be_bytes()); // LUKS encrypted
        buf[256..256 + parent.len()].copy_from_slice(parent);

        let path = write_fixture(dir.path(), "diff.bin", &buf);
        let info = inspect_disk_image(&path).unwrap();
        assert_eq!(info.format, DiskImageFormat::Qcow2);
        assert!(info.read_only);
        assert!(info.requires_parent_file);
        assert_eq!(info.parent_reference_hint.as_deref(), Some("../outside-secret-base.qcow2"));
        assert!(info.is_encrypted);
        assert_eq!(fs::read(&path).unwrap(), buf);
    }

    #[test]
    fn detects_vmdk_descriptor_parent_hint_and_sparse() {
        let dir = TempDir::new("t");
        let desc = b"# Disk DescriptorFile\nversion=1\nparentFileNameHint=\"base-disk.vmdk\"\n";
        let p_desc = write_fixture(dir.path(), "snap.bin", desc);
        let info = inspect_disk_image(&p_desc).unwrap();
        assert_eq!(info.format, DiskImageFormat::VmdkDescriptor);
        assert!(info.requires_parent_file);
        assert_eq!(info.parent_reference_hint.as_deref(), Some("base-disk.vmdk"));

        let mut sparse = vec![0u8; 64];
        sparse[..4].copy_from_slice(b"KDMV");
        let p_sparse = write_fixture(dir.path(), "sparse.bin", &sparse);
        assert_eq!(inspect_disk_image(&p_sparse).unwrap().format, DiskImageFormat::VmdkSparse);
    }

    #[test]
    fn detects_vhd_vhdx_vdi_and_parallels() {
        let dir = TempDir::new("t");

        let mut vhdx = vec![0u8; 64];
        vhdx[..8].copy_from_slice(b"vhdxfile");
        assert_eq!(inspect_disk_image(&write_fixture(dir.path(), "a.bin", &vhdx)).unwrap().format, DiskImageFormat::Vhdx);

        let mut vhd = vec![0u8; 1024];
        vhd[512..520].copy_from_slice(b"conectix");
        vhd[512 + 60..512 + 64].copy_from_slice(&4u32.to_be_bytes()); // differencing VHD
        let vhd_info = inspect_disk_image(&write_fixture(dir.path(), "b.bin", &vhd)).unwrap();
        assert_eq!(vhd_info.format, DiskImageFormat::Vhd);
        assert!(vhd_info.requires_parent_file);

        let mut vdi = vec![0u8; 128];
        vdi[0x40..0x44].copy_from_slice(&VDI_SIGNATURE.to_le_bytes());
        assert_eq!(inspect_disk_image(&write_fixture(dir.path(), "c.bin", &vdi)).unwrap().format, DiskImageFormat::Vdi);

        let mut parallels = vec![0u8; 64];
        parallels[..16].copy_from_slice(b"WithoutFreeSpace");
        assert_eq!(inspect_disk_image(&write_fixture(dir.path(), "d.bin", &parallels)).unwrap().format, DiskImageFormat::ParallelsHdd);
    }

    #[test]
    fn detects_iso9660_with_unicode_and_spaces_unchanged() {
        let dir = TempDir::new("t");
        let mut iso = vec![0u8; 0x9000];
        iso[0x8000] = 1; // Primary Volume Descriptor
        iso[0x8001..0x8006].copy_from_slice(b"CD001");
        let path = write_fixture(dir.path(), "Test ISO äöå, 1.bin", &iso);
        let info = inspect_disk_image(&path).unwrap();
        assert_eq!(info.format, DiskImageFormat::Iso9660);
        assert!(info.read_only);
        assert_eq!(fs::read(&path).unwrap(), iso);
    }

    #[test]
    fn parses_raw_mbr_and_gpt_with_unicode_partition_name() {
        let dir = TempDir::new("t");

        // MBR
        let mut mbr = vec![0u8; 1024];
        mbr[510] = 0x55;
        mbr[511] = 0xAA;
        mbr[446] = 0x80; // bootable
        mbr[446 + 4] = 0x07; // NTFS/exFAT
        mbr[446 + 8..446 + 12].copy_from_slice(&2048u32.to_le_bytes());
        mbr[446 + 12..446 + 16].copy_from_slice(&4096u32.to_le_bytes());
        let mbr_info = inspect_disk_image(&write_fixture(dir.path(), "mbr.img", &mbr)).unwrap();
        assert_eq!(mbr_info.format, DiskImageFormat::RawDisk);
        assert_eq!(mbr_info.partition_table, PartitionTableKind::Mbr);
        assert_eq!(mbr_info.partitions.len(), 1);
        assert!(mbr_info.partitions[0].bootable);
        assert_eq!(mbr_info.partitions[0].type_code, "0x07");
        assert_eq!(mbr_info.partitions[0].size_bytes, 4096 * 512);

        // GPT (LBA 0 protective MBR, LBA 1 header, LBA 2 partition entries)
        let mut gpt = vec![0u8; 4096];
        gpt[510] = 0x55;
        gpt[511] = 0xAA;
        gpt[512..520].copy_from_slice(b"EFI PART");
        gpt[512 + 72..512 + 80].copy_from_slice(&2u64.to_le_bytes()); // entries LBA = 2
        gpt[512 + 80..512 + 84].copy_from_slice(&2u32.to_le_bytes()); // 2 entries
        gpt[512 + 84..512 + 88].copy_from_slice(&128u32.to_le_bytes()); // 128 bytes/entry
        let e0 = 1024;
        gpt[e0] = 0xAF; // non-zero type GUID
        gpt[e0 + 32..e0 + 40].copy_from_slice(&100u64.to_le_bytes());
        gpt[e0 + 40..e0 + 48].copy_from_slice(&199u64.to_le_bytes());
        for (idx, unit) in "Arkiv-åäö".encode_utf16().enumerate() {
            gpt[e0 + 56 + idx * 2..e0 + 58 + idx * 2].copy_from_slice(&unit.to_le_bytes());
        }
        let p_gpt = write_fixture(dir.path(), "gpt.img", &gpt);
        let gpt_info = inspect_disk_image(&p_gpt).unwrap();
        assert_eq!(gpt_info.format, DiskImageFormat::RawDisk);
        assert_eq!(gpt_info.partition_table, PartitionTableKind::Gpt);
        assert_eq!(gpt_info.partitions.len(), 1);
        assert_eq!(gpt_info.partitions[0].name.as_deref(), Some("Arkiv-åäö"));
        assert_eq!(gpt_info.partitions[0].size_bytes, 100 * 512);
        assert_eq!(fs::read(&p_gpt).unwrap(), gpt);
    }

    #[test]
    fn handles_empty_truncated_and_unknown_files() {
        let dir = TempDir::new("t");
        let empty = inspect_disk_image(&write_fixture(dir.path(), "empty.img", &[])).unwrap();
        assert_eq!(empty.format, DiskImageFormat::Unknown);
        assert!(!empty.warnings.is_empty());

        let short = inspect_disk_image(&write_fixture(dir.path(), "short.qcow2", b"QFI\xfb\x00\x00\x00\x03")).unwrap();
        assert_eq!(short.format, DiskImageFormat::Qcow2);
        assert!(short.warnings.iter().any(|w| w.contains("truncated")));

        let random = inspect_disk_image(&write_fixture(dir.path(), "rand.dat", &[0x42u8; 600])).unwrap();
        assert_eq!(random.format, DiskImageFormat::Unknown);
    }
}
