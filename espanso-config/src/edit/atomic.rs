/*
 * This file is part of espanso.
 *
 * Copyright (C) 2019-2021 Federico Terzi
 *
 * espanso is free software: you can redistribute it and/or modify
 * it under the terms of the GNU General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * espanso is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU General Public License for more details.
 *
 * You should have received a copy of the GNU General Public License
 * along with espanso.  If not, see <https://www.gnu.org/licenses/>.
 */

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::ConfigEditError;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Validate `new_content` before touching disk, then atomically write it to `path`
/// using a hidden sibling temp file (`sync_all` + rename). If `path` is a symlink,
/// writes atomically to the canonicalized target so the symlink itself is preserved.
pub fn write_validated_atomic<F>(
    path: &Path,
    new_content: &str,
    validator: F,
) -> Result<(), ConfigEditError>
where
    F: FnOnce(&str) -> Result<(), ConfigEditError>,
{
    validator(new_content)?;

    let resolved_target;
    let dest = if path
        .symlink_metadata()
        .is_ok_and(|meta| meta.file_type().is_symlink())
    {
        resolved_target = std::fs::canonicalize(path)?;
        resolved_target.as_path()
    } else {
        path
    };

    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;

    let tmp_path = hidden_temp_path(parent, dest);

    let write_res = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        file.write_all(new_content.as_bytes())?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(ConfigEditError::Io(err));
    }

    // Best-effort permission preservation if the destination already exists.
    if let Ok(meta) = std::fs::metadata(dest) {
        let _ = std::fs::set_permissions(&tmp_path, meta.permissions());
    }

    if let Err(err) = rename_replacing(&tmp_path, dest) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(ConfigEditError::Io(err));
    }

    Ok(())
}

fn hidden_temp_path(parent: &Path, target: &Path) -> PathBuf {
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config.yml");
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    parent.join(format!(".{file_name}.{pid}.{seq}.espanso-tmp"))
}

#[cfg(not(windows))]
fn rename_replacing(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    std::fs::rename(tmp, dest)
}

#[cfg(windows)]
fn rename_replacing(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    use std::io::ErrorKind;

    match std::fs::rename(tmp, dest) {
        Ok(()) => Ok(()),
        Err(err)
            if matches!(
                err.kind(),
                ErrorKind::AlreadyExists | ErrorKind::PermissionDenied
            ) && dest.exists() =>
        {
            let backup = tmp.with_extension("espanso-bak");
            let _ = std::fs::remove_file(&backup);
            std::fs::rename(dest, &backup)?;
            if let Err(rename_err) = std::fs::rename(tmp, dest) {
                let _ = std::fs::rename(&backup, dest);
                return Err(rename_err);
            }
            let _ = std::fs::remove_file(&backup);
            Ok(())
        }
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::{hidden_temp_path, write_validated_atomic};
    use crate::edit::ConfigEditError;
    use std::path::Path;
    use tempdir::TempDir;

    #[test]
    fn atomic_write_creates_parents_and_replaces_existing() {
        let dir = TempDir::new("atomic_test").unwrap();
        let target = dir.path().join("nested").join("match").join("base.yml");

        write_validated_atomic(
            &target,
            "matches:\n  - trigger: a\n    replace: b\n",
            |_| Ok(()),
        )
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "matches:\n  - trigger: a\n    replace: b\n"
        );

        write_validated_atomic(
            &target,
            "matches:\n  - trigger: a\n    replace: updated\n",
            |_| Ok(()),
        )
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "matches:\n  - trigger: a\n    replace: updated\n"
        );

        // No leftover temp files in directory.
        let entries: Vec<_> = std::fs::read_dir(target.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(entries, vec!["base.yml"]);
    }

    #[test]
    fn validation_failure_leaves_disk_untouched() {
        let dir = TempDir::new("atomic_fail_test").unwrap();
        let target = dir.path().join("base.yml");
        let original = "matches:\n  - trigger: a\n    replace: b\n";
        std::fs::write(&target, original).unwrap();

        let err = write_validated_atomic(&target, "invalid: [", |_| {
            Err(ConfigEditError::ValidationFailed("bad yaml".to_string()))
        })
        .unwrap_err();
        assert!(matches!(err, ConfigEditError::ValidationFailed(_)));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), original);

        // Also ensure non-existent parent dir is NOT created when validation fails.
        let uncreated = dir.path().join("should_not_exist").join("base.yml");
        let err = write_validated_atomic(&uncreated, "bad", |_| {
            Err(ConfigEditError::ValidationFailed("bad yaml".to_string()))
        })
        .unwrap_err();
        assert!(matches!(err, ConfigEditError::ValidationFailed(_)));
        assert!(!uncreated.parent().unwrap().exists());
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_preserves_symlink_and_updates_target() {
        let dir = TempDir::new("atomic_symlink").unwrap();
        let dotfiles_dir = dir.path().join("dotfiles");
        let config_dir = dir.path().join("config");
        std::fs::create_dir_all(&dotfiles_dir).unwrap();
        std::fs::create_dir_all(&config_dir).unwrap();

        let real_file = dotfiles_dir.join("base.yml");
        std::fs::write(&real_file, "matches: []\n").unwrap();

        let symlink_path = config_dir.join("base.yml");
        std::os::unix::fs::symlink(&real_file, &symlink_path).unwrap();

        let updated = "matches:\n  - trigger: \":hi\"\n    replace: \"hello\"\n";
        write_validated_atomic(&symlink_path, updated, |_| Ok(())).unwrap();

        assert!(symlink_path
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(std::fs::read_to_string(&real_file).unwrap(), updated);
        assert_eq!(std::fs::read_to_string(&symlink_path).unwrap(), updated);
    }

    #[test]
    fn temp_filename_is_hidden_for_watcher() {
        let dir = TempDir::new("atomic_hidden").unwrap();
        let tmp = hidden_temp_path(dir.path(), Path::new(&dir.path().join("base.yml")));
        let name = tmp.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with('.'));
        assert!(name.ends_with(".espanso-tmp"));
    }
}
