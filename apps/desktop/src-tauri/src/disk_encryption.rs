//! OS disk encryption verification for the local data folder (FR-101).
//!
//! Checks `BitLocker` on Windows, `FileVault` on macOS, and dm-crypt/LUKS/eCryptfs/gocryptfs/CryFS on Linux.
//! Production release installs enforce encryption; development builds report status clearly.

use std::path::Path;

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
    let Ok(mounts) = std::fs::read_to_string("/proc/mounts") else {
        return (false, "linux-unknown".to_owned());
    };
    let target = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    parse_linux_mounts_in(&mounts, &target, Path::new("/sys/block"))
}

#[cfg(target_os = "macos")]
fn detect_platform_encryption(_data_dir: &Path) -> (bool, String) {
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
    use std::os::windows::process::CommandExt as _;

    let drive = data_dir
        .components()
        .next()
        .and_then(|c| c.as_os_str().to_str())
        .and_then(|s| s.get(..2))
        .filter(|s| s.ends_with(':'))
        .unwrap_or("C:");
    let mut cmd = std::process::Command::new("manage-bde");
    cmd.args(["-status", drive]).creation_flags(0x0800_0000);
    let output = cmd.output();
    match output {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout);
            if parse_bitlocker_status(&text) {
                (true, "BitLocker".to_owned())
            } else {
                (false, "BitLocker-off".to_owned())
            }
        }
        _ => (false, "BitLocker-unknown".to_owned()),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn detect_platform_encryption(_data_dir: &Path) -> (bool, String) {
    (false, "unsupported-os".to_owned())
}

#[cfg(any(target_os = "linux", test))]
fn parse_linux_mounts_in(mounts: &str, target: &Path, sys_block: &Path) -> (bool, String) {
    let mut best_len = 0usize;
    let mut best: Option<(&str, &str)> = None;
    for line in mounts.lines() {
        let mut parts = line.split_whitespace();
        let (Some(dev), Some(mount), Some(fstype)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let mount_path = Path::new(mount);
        if target.starts_with(mount_path) && mount.len() >= best_len {
            best_len = mount.len();
            best = Some((dev, fstype));
        }
    }
    let Some((dev, fstype)) = best else {
        return (false, "unencrypted".to_owned());
    };
    if matches!(fstype, "ecryptfs" | "fuse.gocryptfs" | "fuse.cryfs") {
        return (true, format!("linux-{fstype}"));
    }
    if is_dm_crypt_in_sysfs(sys_block, dev) {
        return (true, "LUKS/dm-crypt".to_owned());
    }
    (false, format!("unencrypted-{fstype}"))
}

#[cfg(any(target_os = "linux", test))]
fn is_dm_crypt_in_sysfs(sys_block: &Path, dev: &str) -> bool {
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
        let dm_uuid = std::fs::read_to_string(entry.path().join("dm/uuid")).unwrap_or_default();
        if dm_name.trim() == mapper_name && dm_uuid.trim().starts_with("CRYPT-") {
            return true;
        }
    }
    false
}

#[cfg(any(windows, test))]
fn parse_bitlocker_status(stdout: &str) -> bool {
    stdout.lines().any(|line| {
        let lower = line.to_ascii_lowercase();
        lower.contains("protection status:") && lower.contains("protection on")
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]
mod tests {
    use super::*;

    #[test]
    fn fr_101_detects_luks_ecryptfs_and_rejects_unencrypted_lvm_named_crypt() {
        let sys = tempfile::tempdir().unwrap();
        let luks_dm = sys.path().join("dm-0/dm");
        let lvm_dm = sys.path().join("dm-1/dm");
        let empty_dm = sys.path().join("dm-2/dm");
        std::fs::create_dir_all(&luks_dm).unwrap();
        std::fs::create_dir_all(&lvm_dm).unwrap();
        std::fs::create_dir_all(&empty_dm).unwrap();
        std::fs::write(luks_dm.join("name"), "nvme_root\n").unwrap();
        std::fs::write(luks_dm.join("uuid"), "CRYPT-LUKS2-123456-nvme_root\n").unwrap();
        std::fs::write(lvm_dm.join("name"), "vg-crypt_backup\n").unwrap();
        std::fs::write(lvm_dm.join("uuid"), "LVM-abcdef123456\n").unwrap();
        std::fs::write(empty_dm.join("name"), "\n").unwrap();
        std::fs::write(empty_dm.join("uuid"), "CRYPT-LUKS2-empty\n").unwrap();

        let mounts = "\
/dev/nvme0n1p2 / ext4 rw 0 0
/dev/mapper/nvme_root /home ext4 rw 0 0
/dev/mapper/vg-crypt_backup /mnt/backup ext4 rw 0 0
";
        assert_eq!(
            parse_linux_mounts_in(mounts, Path::new("/home/user/kotev"), sys.path()),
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

        let ecrypt = "/home/.ecryptfs /home/user ecryptfs rw 0 0\n";
        assert_eq!(
            parse_linux_mounts_in(ecrypt, Path::new("/home/user/kotev"), sys.path()),
            (true, "linux-ecryptfs".to_owned())
        );
    }

    #[test]
    fn fr_101_detects_windows_bitlocker_protection_on_and_off() {
        assert!(parse_bitlocker_status("Volume C:\n  Protection Status:    Protection On\n"));
        assert!(!parse_bitlocker_status("Volume C:\n  Protection Status:    Protection Off\n"));
    }
}
