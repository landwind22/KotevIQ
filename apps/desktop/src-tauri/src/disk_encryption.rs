//! OS disk encryption verification for the local data folder (FR-101).
//!
//! Checks `BitLocker` on Windows via unprivileged locale-independent `System.Volume.BitLockerProtection`,
//! target-volume `FileVault` on macOS, and dm-crypt/LUKS (including LVM-on-LUKS slave chains),
//! ZFS native encryption, `eCryptfs`, `gocryptfs`, and `CryFS` on Linux.

#[cfg(any(target_os = "linux", test))]
use std::collections::BTreeSet;
use std::path::Path;
#[cfg(any(target_os = "linux", test))]
use std::path::PathBuf;

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiskEncryptionStatus {
    pub encrypted: bool,
    pub method: String,
    pub enforced: bool,
}

/// Checks whether the filesystem holding `data_dir` has OS disk encryption active (FR-101).
pub fn check_disk_encryption(data_dir: &Path, enforce: bool) -> DiskEncryptionStatus {
    let (encrypted, method) = detect_platform_encryption(data_dir);
    DiskEncryptionStatus { encrypted, method, enforced: enforce }
}

#[cfg(target_os = "linux")]
fn detect_platform_encryption(data_dir: &Path) -> (bool, String) {
    use std::os::unix::fs::MetadataExt as _;

    let target = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    if let Ok(meta) = std::fs::metadata(&target) {
        let dev = meta.dev();
        let major = linux_major(dev);
        let minor = linux_minor(dev);
        let dev_node = PathBuf::from(format!("/sys/dev/block/{major}:{minor}"));
        if dev_node.exists() && is_sysfs_block_encrypted(&dev_node, 0, &mut BTreeSet::new()) {
            return (true, "LUKS/dm-crypt".to_owned());
        }
    }
    let Ok(mounts) = std::fs::read_to_string("/proc/mounts") else {
        return (false, "linux-unknown".to_owned());
    };
    let (encrypted, method) = parse_linux_mounts_in(&mounts, &target, Path::new("/sys/block"));
    if encrypted {
        return (true, method);
    }
    if method == "unencrypted-zfs"
        && let Some(dataset) = zfs_dataset_for_target(&mounts, &target)
        && check_zfs_encryption(&dataset)
    {
        return (true, "ZFS-encrypted".to_owned());
    }
    (false, method)
}

#[cfg(target_os = "linux")]
fn linux_major(dev: u64) -> u64 {
    ((dev >> 8) & 0xfff) | ((dev >> 32) & !0xfff)
}

#[cfg(target_os = "linux")]
fn linux_minor(dev: u64) -> u64 {
    (dev & 0xff) | ((dev >> 12) & !0xff)
}

#[cfg(target_os = "linux")]
fn zfs_dataset_for_target(mounts: &str, target: &Path) -> Option<String> {
    let mut best_len = 0usize;
    let mut best = None;
    for line in mounts.lines() {
        let mut parts = line.split_whitespace();
        let (Some(dev), Some(mount), Some(fstype)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let mount_path = PathBuf::from(unescape_proc_mount(mount));
        if fstype == "zfs" && target.starts_with(&mount_path) && mount_path.as_os_str().len() >= best_len {
            best_len = mount_path.as_os_str().len();
            best = Some(unescape_proc_mount(dev));
        }
    }
    best
}

#[cfg(target_os = "linux")]
fn check_zfs_encryption(dataset: &str) -> bool {
    let Ok(out) = std::process::Command::new("zfs").args(["get", "-H", "-o", "value", "encryption", dataset]).output()
    else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let val = String::from_utf8_lossy(&out.stdout);
    let trimmed = val.trim();
    !trimmed.is_empty() && trimmed != "off" && trimmed != "-"
}

#[cfg(target_os = "macos")]
fn detect_platform_encryption(data_dir: &Path) -> (bool, String) {
    let target = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    if let Ok(out) = std::process::Command::new("diskutil").arg("info").arg("-plist").arg(&target).output()
        && out.status.success()
    {
        let plist = String::from_utf8_lossy(&out.stdout);
        if let Some(encrypted) = parse_macos_diskutil_plist(&plist) {
            return if encrypted { (true, "FileVault".to_owned()) } else { (false, "FileVault-off".to_owned()) };
        }
    }
    let output = std::process::Command::new("fdesetup").arg("status").output();
    match output {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout);
            if text.contains("FileVault is On") {
                (true, "FileVault".to_owned())
            } else {
                (false, "FileVault-off".to_owned())
            }
        }
        _ => (false, "FileVault-unknown".to_owned()),
    }
}

#[cfg(windows)]
fn detect_platform_encryption(data_dir: &Path) -> (bool, String) {
    let Some(volume_root) = extract_windows_volume_root(data_dir) else {
        return (false, "BitLocker-non-local-volume".to_owned());
    };
    query_windows_bitlocker(&volume_root)
        .map_or_else(|_| (false, "BitLocker-unknown".to_owned()), |code| parse_bitlocker_protection_code(&code))
}

#[cfg(windows)]
fn query_windows_bitlocker(volume_root: &str) -> windows::core::Result<String> {
    use windows::Foundation::{IPropertyValue, PropertyType};
    use windows::Storage::StorageFolder;
    use windows::core::{HSTRING, Interface as _};
    use windows_collections::IIterable;

    let prop_name = HSTRING::from("System.Volume.BitLockerProtection");
    let folder = StorageFolder::GetFolderFromPathAsync(&HSTRING::from(volume_root))?.join()?;
    let requested = IIterable::<HSTRING>::from(vec![prop_name.clone()]);
    let props = folder.Properties()?.RetrievePropertiesAsync(&requested)?.join()?;
    if !props.HasKey(&prop_name)? {
        return Ok(String::new());
    }
    let val = props.Lookup(&prop_name)?.cast::<IPropertyValue>()?;
    match val.Type()? {
        PropertyType::Int32 => Ok(val.GetInt32()?.to_string()),
        PropertyType::UInt32 => Ok(val.GetUInt32()?.to_string()),
        PropertyType::Int64 => Ok(val.GetInt64()?.to_string()),
        PropertyType::UInt64 => Ok(val.GetUInt64()?.to_string()),
        PropertyType::String => Ok(val.GetString()?.to_string_lossy()),
        _ => Ok(String::new()),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn detect_platform_encryption(_data_dir: &Path) -> (bool, String) {
    (false, "unsupported-os".to_owned())
}

#[cfg(any(target_os = "linux", test))]
fn unescape_proc_mount(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() && bytes[i + 1..i + 4].iter().all(|b| (b'0'..=b'7').contains(b)) {
            let val = ((bytes[i + 1] - b'0') << 6) | ((bytes[i + 2] - b'0') << 3) | (bytes[i + 3] - b'0');
            out.push(val);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(any(target_os = "linux", test))]
fn parse_linux_mounts_in(mounts: &str, target: &Path, sys_block: &Path) -> (bool, String) {
    let mut best_len = 0usize;
    let mut best: Option<(String, String)> = None;
    for line in mounts.lines() {
        let mut parts = line.split_whitespace();
        let (Some(dev), Some(mount), Some(fstype)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let mount_unescaped = unescape_proc_mount(mount);
        let mount_path = Path::new(&mount_unescaped);
        if target.starts_with(mount_path) && mount_unescaped.len() >= best_len {
            best_len = mount_unescaped.len();
            best = Some((unescape_proc_mount(dev), fstype.to_owned()));
        }
    }
    let Some((dev, fstype)) = best else {
        return (false, "unencrypted".to_owned());
    };
    if matches!(fstype.as_str(), "ecryptfs" | "fuse.gocryptfs" | "fuse.cryfs") {
        return (true, format!("linux-{fstype}"));
    }
    if is_dm_crypt_in_sysfs(sys_block, &dev) {
        return (true, "LUKS/dm-crypt".to_owned());
    }
    (false, format!("unencrypted-{fstype}"))
}

#[cfg(any(target_os = "linux", test))]
fn is_dm_crypt_in_sysfs(sys_block: &Path, dev: &str) -> bool {
    if let Some(dm_name) = dev.strip_prefix("/dev/").filter(|n| n.starts_with("dm-")) {
        let node = sys_block.join(dm_name);
        if node.exists() && is_sysfs_block_encrypted(&node, 0, &mut BTreeSet::new()) {
            return true;
        }
    }
    let Some(mapper_name) = dev.strip_prefix("/dev/mapper/").filter(|name| !name.is_empty()) else {
        return false;
    };
    let Ok(entries) = std::fs::read_dir(sys_block) else { return false };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with("dm-") {
            continue;
        }
        let dm_name = std::fs::read_to_string(entry.path().join("dm/name")).unwrap_or_default();
        if dm_name.trim() == mapper_name && is_sysfs_block_encrypted(&entry.path(), 0, &mut BTreeSet::new()) {
            return true;
        }
    }
    false
}

#[cfg(any(target_os = "linux", test))]
fn is_sysfs_block_encrypted(block_dir: &Path, depth: usize, visited: &mut BTreeSet<PathBuf>) -> bool {
    const MAX_SLAVE_DEPTH: usize = 16;
    if depth > MAX_SLAVE_DEPTH {
        return false;
    }
    let canonical = std::fs::canonicalize(block_dir).unwrap_or_else(|_| block_dir.to_path_buf());
    if !visited.insert(canonical.clone()) {
        return false;
    }
    let dm_uuid = std::fs::read_to_string(canonical.join("dm/uuid")).unwrap_or_default();
    if dm_uuid.trim().starts_with("CRYPT-") {
        return true;
    }
    let slaves_dir = canonical.join("slaves");
    let Ok(entries) = std::fs::read_dir(&slaves_dir) else {
        return false;
    };
    let mut saw_slave = false;
    let mut all_slaves_encrypted = true;
    for entry in entries.flatten() {
        saw_slave = true;
        if !is_sysfs_block_encrypted(&entry.path(), depth + 1, visited) {
            all_slaves_encrypted = false;
            break;
        }
    }
    saw_slave && all_slaves_encrypted
}

#[cfg(any(target_os = "macos", test))]
fn parse_macos_diskutil_plist(plist: &str) -> Option<bool> {
    for key in ["<key>FileVault</key>", "<key>Encrypted</key>"] {
        if let Some(pos) = plist.find(key) {
            let after = plist[pos + key.len()..].trim_start();
            if after.starts_with("<true/>") {
                return Some(true);
            }
            if after.starts_with("<false/>") {
                return Some(false);
            }
        }
    }
    None
}

#[cfg(any(windows, test))]
fn extract_windows_volume_root(data_dir: &Path) -> Option<String> {
    let raw = data_dir.to_string_lossy();
    if raw.starts_with(r"\\?\UNC\") || raw.starts_with(r"\\") && !raw.starts_with(r"\\?\") && !raw.starts_with(r"\\.\")
    {
        return None;
    }
    let stripped = raw.strip_prefix(r"\\?\").or_else(|| raw.strip_prefix(r"\\.\")).unwrap_or(&raw);
    let mut chars = stripped.chars();
    if let (Some(letter), Some(':')) = (chars.next(), chars.next())
        && letter.is_ascii_alphabetic()
    {
        return Some(format!("{}:\\", letter.to_ascii_uppercase()));
    }
    None
}

/// Interprets Windows `System.Volume.BitLockerProtection` integer codes (unprivileged & locale-independent).
/// `1` = `BitLocker` On (fully encrypted & protected); `6` = `BitLocker` On (locked).
#[cfg(any(windows, test))]
fn parse_bitlocker_protection_code(raw: &str) -> (bool, String) {
    match raw.trim().parse::<i32>() {
        Ok(1) => (true, "BitLocker".to_owned()),
        Ok(6) => (true, "BitLocker-locked".to_owned()),
        Ok(2) => (false, "BitLocker-off".to_owned()),
        Ok(3) => (false, "BitLocker-encrypting".to_owned()),
        Ok(4) => (false, "BitLocker-decrypting".to_owned()),
        Ok(5) => (false, "BitLocker-suspended".to_owned()),
        Ok(8) => (false, "BitLocker-waiting-activation".to_owned()),
        _ => (false, "BitLocker-unknown".to_owned()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]
mod tests {
    use super::*;

    #[test]
    fn fr_101_detects_luks_lvm_on_luks_dm_direct_escaped_spaces_and_rejects_unencrypted_lvm() {
        let sys = tempfile::tempdir().unwrap();
        let luks_dm = sys.path().join("dm-0/dm");
        let lvm_on_luks = sys.path().join("dm-1/dm");
        let lvm_slaves = sys.path().join("dm-1/slaves");
        let plain_lvm = sys.path().join("dm-2/dm");
        std::fs::create_dir_all(&luks_dm).unwrap();
        std::fs::create_dir_all(&lvm_on_luks).unwrap();
        std::fs::create_dir_all(&lvm_slaves).unwrap();
        std::fs::create_dir_all(&plain_lvm).unwrap();
        std::fs::write(luks_dm.join("name"), "nvme_root\n").unwrap();
        std::fs::write(luks_dm.join("uuid"), "CRYPT-LUKS2-123456-nvme_root\n").unwrap();
        std::fs::write(lvm_on_luks.join("name"), "vg0-root\n").unwrap();
        std::fs::write(lvm_on_luks.join("uuid"), "LVM-root-on-luks\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(sys.path().join("dm-0"), lvm_slaves.join("dm-0")).unwrap();
        std::fs::write(plain_lvm.join("name"), "vg-crypt_backup\n").unwrap();
        std::fs::write(plain_lvm.join("uuid"), "LVM-abcdef123456\n").unwrap();

        let mounts = "\
/dev/nvme0n1p2 / ext4 rw 0 0
/dev/mapper/nvme_root /home/my\\040user ext4 rw 0 0
/dev/mapper/vg0-root /srv/lvm btrfs rw 0 0
/dev/dm-0 /srv/btrfs btrfs rw 0 0
/dev/mapper/vg-crypt_backup /mnt/backup ext4 rw 0 0
";
        assert_eq!(
            parse_linux_mounts_in(mounts, Path::new("/home/my user/kotev"), sys.path()),
            (true, "LUKS/dm-crypt".to_owned())
        );
        #[cfg(unix)]
        assert_eq!(
            parse_linux_mounts_in(mounts, Path::new("/srv/lvm/kotev"), sys.path()),
            (true, "LUKS/dm-crypt".to_owned())
        );
        assert_eq!(
            parse_linux_mounts_in(mounts, Path::new("/srv/btrfs/kotev"), sys.path()),
            (true, "LUKS/dm-crypt".to_owned())
        );
        assert_eq!(
            parse_linux_mounts_in(mounts, Path::new("/mnt/backup/kotev"), sys.path()),
            (false, "unencrypted-ext4".to_owned())
        );
        assert_eq!(
            parse_linux_mounts_in(mounts, Path::new("/var/lib/kotev"), sys.path()),
            (false, "unencrypted-ext4".to_owned())
        );
    }

    #[test]
    fn fr_101_detects_windows_bitlocker_codes_and_verbatim_paths_regardless_of_locale() {
        assert_eq!(parse_bitlocker_protection_code("1"), (true, "BitLocker".to_owned()));
        assert_eq!(parse_bitlocker_protection_code("6\r\n"), (true, "BitLocker-locked".to_owned()));
        assert_eq!(parse_bitlocker_protection_code("2"), (false, "BitLocker-off".to_owned()));
        assert_eq!(parse_bitlocker_protection_code("3"), (false, "BitLocker-encrypting".to_owned()));
        assert_eq!(parse_bitlocker_protection_code("5"), (false, "BitLocker-suspended".to_owned()));
        assert_eq!(parse_bitlocker_protection_code("8"), (false, "BitLocker-waiting-activation".to_owned()));
        assert_eq!(parse_bitlocker_protection_code(""), (false, "BitLocker-unknown".to_owned()));

        assert_eq!(extract_windows_volume_root(Path::new(r"\\?\D:\Users\KotevIQ")).as_deref(), Some("D:\\"));
        assert_eq!(extract_windows_volume_root(Path::new(r"e:\data")).as_deref(), Some("E:\\"));
        assert_eq!(extract_windows_volume_root(Path::new(r"\\?\UNC\server\share")), None);
        assert_eq!(extract_windows_volume_root(Path::new("/fallback")), None);
    }

    #[test]
    fn fr_101_parses_macos_diskutil_volume_encryption() {
        assert_eq!(parse_macos_diskutil_plist("<dict><key>FileVault</key><true/></dict>"), Some(true));
        assert_eq!(parse_macos_diskutil_plist("<dict><key>Encrypted</key>\n\t<false/></dict>"), Some(false));
        assert_eq!(parse_macos_diskutil_plist("<dict></dict>"), None);
    }
}
