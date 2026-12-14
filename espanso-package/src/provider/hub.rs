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

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::UNIX_EPOCH,
};

use super::PackageProvider;
use crate::{
    package::DefaultPackage, resolver::resolve_package, util::download::read_string_from_url,
    Package, PackageSpecifier,
};
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};

pub const ESPANSO_HUB_PACKAGE_INDEX_URL: &str =
    "https://github.com/espanso/hub/releases/latest/download/package_index.json";

const PACKAGE_INDEX_CACHE_FILE: &str = "package_index_cache.json";
const PACKAGE_INDEX_CACHE_INVALIDATION_SECONDS: u64 = 60 * 60;
static TEMP_CACHE_COUNTER: AtomicU64 = AtomicU64::new(0);

pub struct EspansoHubPackageProvider {
    runtime_dir: PathBuf,
    force_index_update: bool,
}

impl EspansoHubPackageProvider {
    pub fn new(runtime_dir: &Path, force_index_update: bool) -> Self {
        Self {
            runtime_dir: runtime_dir.to_path_buf(),
            force_index_update,
        }
    }
}

impl PackageProvider for EspansoHubPackageProvider {
    fn name(&self) -> String {
        "espanso-hub".to_string()
    }

    fn download(&self, package: &PackageSpecifier) -> Result<Box<dyn Package>> {
        let index = self
            .get_index(self.force_index_update)
            .context("unable to get package index from espanso hub")?;

        let package_info = index
            .get_package(&package.name, package.version.as_deref())
            .ok_or_else(|| {
                anyhow!(
                    "unable to find package '{}@{}' in the espanso hub",
                    package.name,
                    package.version.as_deref().unwrap_or("latest")
                )
            })?;

        let archive_sha256 = read_string_from_url(&package_info.archive_sha256_url)
            .context("unable to read archive sha256 signature")?;

        let temp_dir = tempdir::TempDir::new("espanso-package-download")?;

        crate::util::download::download_and_extract_zip_verify_sha256(
            &package_info.archive_url,
            temp_dir.path(),
            Some(&archive_sha256),
        )?;

        let resolved_package =
            resolve_package(temp_dir.path(), &package.name, package.version.as_deref())?;

        let package = DefaultPackage::new(
            resolved_package.manifest,
            temp_dir,
            resolved_package.base_dir,
        );

        Ok(Box::new(package))
    }
}

impl EspansoHubPackageProvider {
    /// Returns the Hub package index, using the cached copy in `runtime_dir`
    /// unless `force_update` is true or the cache is older than 1 hour.
    pub fn get_index(&self, force_update: bool) -> Result<HubPackageIndex> {
        self.get_index_with(force_update, Self::download_index)
    }

    fn get_index_with<F>(&self, force_update: bool, download_fn: F) -> Result<HubPackageIndex>
    where
        F: FnOnce() -> Result<HubPackageIndex>,
    {
        if !force_update {
            match self.get_index_from_cache() {
                Ok(Some(old_index)) => {
                    let current_time = std::time::SystemTime::now().duration_since(UNIX_EPOCH)?;
                    let current_unix = current_time.as_secs();
                    if is_cache_valid(old_index.cached_at, current_unix) {
                        log::info!("using cached package index");
                        return Ok(old_index.index);
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    log::warn!("ignoring corrupt package index cache: {err}");
                }
            }
        }

        let new_index = download_fn()?;
        if let Err(err) = self.save_index_to_cache(&new_index) {
            log::warn!("unable to save package index cache: {err}");
        }
        Ok(new_index)
    }

    fn download_index() -> Result<HubPackageIndex> {
        log::info!("fetching package index...");
        let json_body = read_string_from_url(ESPANSO_HUB_PACKAGE_INDEX_URL)?;

        let index: HubPackageIndex = serde_json::from_str(&json_body)?;

        Ok(index)
    }

    fn get_index_from_cache(&self) -> Result<Option<CachedPackageIndex>> {
        let target_file = self.runtime_dir.join(PACKAGE_INDEX_CACHE_FILE);
        if !target_file.is_file() {
            return Ok(None);
        }

        let content =
            std::fs::read_to_string(&target_file).context("unable to read package index cache")?;
        let index: CachedPackageIndex = serde_json::from_str(&content)?;
        Ok(Some(index))
    }

    fn save_index_to_cache(&self, index: &HubPackageIndex) -> Result<()> {
        std::fs::create_dir_all(&self.runtime_dir)
            .context("unable to create runtime directory for package index cache")?;

        let target_file = self.runtime_dir.join(PACKAGE_INDEX_CACHE_FILE);
        let current_time = std::time::SystemTime::now().duration_since(UNIX_EPOCH)?;
        let current_unix = current_time.as_secs();
        let cached_index = CachedPackageIndexRef {
            cached_at: current_unix,
            index,
        };
        let serialized = serde_json::to_string(&cached_index)?;

        let unique_id = TEMP_CACHE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_file = self.runtime_dir.join(format!(
            "{PACKAGE_INDEX_CACHE_FILE}.{}.{unique_id}.tmp",
            std::process::id()
        ));

        if let Err(err) = write_and_rename(&temp_file, &target_file, serialized.as_bytes()) {
            let _ = std::fs::remove_file(&temp_file);
            return Err(err);
        }

        Ok(())
    }
}

fn write_and_rename(temp_file: &Path, target_file: &Path, contents: &[u8]) -> Result<()> {
    std::fs::write(temp_file, contents)?;
    rename_replacing(temp_file, target_file)?;
    Ok(())
}

#[cfg(not(windows))]
fn rename_replacing(temp_file: &Path, target_file: &Path) -> std::io::Result<()> {
    std::fs::rename(temp_file, target_file)
}

#[cfg(windows)]
fn rename_replacing(temp_file: &Path, target_file: &Path) -> std::io::Result<()> {
    match std::fs::rename(temp_file, target_file) {
        Ok(()) => Ok(()),
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::PermissionDenied
            ) && target_file.exists() =>
        {
            let backup = temp_file.with_extension("bak");
            let _ = std::fs::remove_file(&backup);
            std::fs::rename(target_file, &backup)?;
            if let Err(rename_err) = std::fs::rename(temp_file, target_file) {
                let _ = std::fs::rename(&backup, target_file);
                return Err(rename_err);
            }
            let _ = std::fs::remove_file(&backup);
            Ok(())
        }
        Err(err) => Err(err),
    }
}

fn is_cache_valid(cached_at: u64, current_unix: u64) -> bool {
    current_unix
        .checked_sub(cached_at)
        .is_some_and(|age| age <= PACKAGE_INDEX_CACHE_INVALIDATION_SECONDS)
}

#[derive(Debug, Deserialize)]
struct CachedPackageIndex {
    cached_at: u64,
    index: HubPackageIndex,
}

#[derive(Serialize)]
struct CachedPackageIndexRef<'a> {
    cached_at: u64,
    index: &'a HubPackageIndex,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubPackageIndex {
    pub last_update: u64,
    pub packages: Vec<HubPackageInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubPackageInfo {
    pub name: String,
    pub title: String,
    pub author: String,
    pub description: String,
    pub version: String,

    pub archive_url: String,
    pub archive_sha256_url: String,
}

impl HubPackageIndex {
    pub fn get_package(&self, name: &str, version: Option<&str>) -> Option<HubPackageInfo> {
        let mut matching = self.packages.iter().filter(|package| package.name == name);

        if let Some(explicit_version) = version {
            matching
                .find(|package| package.version == explicit_version)
                .cloned()
        } else {
            matching
                .max_by(|a, b| natord::compare(&a.version, &b.version))
                .cloned()
        }
    }

    /// Deduplicates packages by `name`, keeping only the highest version per package
    /// (compared with `natord::compare`), sorted alphabetically by `name`.
    pub fn latest_packages(&self) -> Vec<HubPackageInfo> {
        let mut latest_by_name: BTreeMap<&str, &HubPackageInfo> = BTreeMap::new();

        for package in &self.packages {
            latest_by_name
                .entry(package.name.as_str())
                .and_modify(|existing| {
                    if natord::compare(&package.version, &existing.version).is_gt() {
                        *existing = package;
                    }
                })
                .or_insert(package);
        }

        latest_by_name.into_values().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        is_cache_valid, EspansoHubPackageProvider, HubPackageIndex, HubPackageInfo,
        PACKAGE_INDEX_CACHE_FILE, PACKAGE_INDEX_CACHE_INVALIDATION_SECONDS,
    };
    use crate::tests::run_with_temp_dir;

    fn make_pkg(name: &str, version: &str) -> HubPackageInfo {
        HubPackageInfo {
            name: name.to_string(),
            title: format!("Title for {name}"),
            author: "tester".to_string(),
            description: format!("Description for {name} {version}"),
            version: version.to_string(),
            archive_url: format!("https://example.com/{name}/{version}.zip"),
            archive_sha256_url: format!("https://example.com/{name}/{version}.zip.sha256"),
        }
    }

    fn sample_index() -> HubPackageIndex {
        HubPackageIndex {
            last_update: 1_700_000_000,
            packages: vec![
                make_pkg("zeta-pkg", "1.0.0"),
                make_pkg("alpha-pkg", "0.2.0"),
                make_pkg("alpha-pkg", "0.10.0"),
                make_pkg("alpha-pkg", "0.1.0"),
                make_pkg("beta-pkg", "2.0.0"),
                make_pkg("beta-pkg", "1.9.0"),
            ],
        }
    }

    #[test]
    fn get_package_latest_and_explicit_version() {
        let index = sample_index();

        let latest = index.get_package("alpha-pkg", None).unwrap();
        assert_eq!(latest.version, "0.10.0");

        let explicit = index.get_package("alpha-pkg", Some("0.2.0")).unwrap();
        assert_eq!(explicit.version, "0.2.0");

        assert!(index.get_package("alpha-pkg", Some("9.9.9")).is_none());
        assert!(index.get_package("nonexistent", None).is_none());
    }

    #[test]
    fn latest_packages_deduplicates_and_sorts_alphabetically() {
        let index = sample_index();
        let latest = index.latest_packages();

        let names_and_versions: Vec<(&str, &str)> = latest
            .iter()
            .map(|p| (p.name.as_str(), p.version.as_str()))
            .collect();

        assert_eq!(
            names_and_versions,
            vec![
                ("alpha-pkg", "0.10.0"),
                ("beta-pkg", "2.0.0"),
                ("zeta-pkg", "1.0.0"),
            ]
        );
    }

    #[test]
    fn latest_packages_empty_index() {
        let index = HubPackageIndex {
            last_update: 0,
            packages: Vec::new(),
        };
        assert_eq!(index.latest_packages(), Vec::new());
    }

    #[test]
    fn cache_roundtrip_and_get_index_uses_fresh_cache() {
        run_with_temp_dir(|runtime_dir| {
            let provider = EspansoHubPackageProvider::new(runtime_dir, false);
            assert!(provider.get_index_from_cache().unwrap().is_none());

            let index = sample_index();
            provider.save_index_to_cache(&index).unwrap();

            let cache_path = runtime_dir.join(PACKAGE_INDEX_CACHE_FILE);
            assert!(cache_path.is_file());

            let cached = provider.get_index_from_cache().unwrap().unwrap();
            assert_eq!(cached.index, index);

            let loaded = provider.get_index(false).unwrap();
            assert_eq!(loaded, index);

            let via_top_level = crate::fetch_hub_index(runtime_dir, false).unwrap();
            assert_eq!(via_top_level, index);
        });
    }

    #[test]
    fn cache_read_rejects_invalid_json() {
        run_with_temp_dir(|runtime_dir| {
            std::fs::write(
                runtime_dir.join(PACKAGE_INDEX_CACHE_FILE),
                "{not valid json",
            )
            .unwrap();
            let provider = EspansoHubPackageProvider::new(runtime_dir, false);
            assert!(provider.get_index_from_cache().is_err());
        });
    }

    #[test]
    fn force_update_ignores_corrupt_and_valid_cache() {
        run_with_temp_dir(|runtime_dir| {
            let cache_path = runtime_dir.join(PACKAGE_INDEX_CACHE_FILE);
            std::fs::write(&cache_path, "{not valid json").unwrap();

            let provider = EspansoHubPackageProvider::new(runtime_dir, true);
            let fresh_index = sample_index();
            let loaded = provider
                .get_index_with(true, || Ok(fresh_index.clone()))
                .unwrap();
            assert_eq!(loaded, fresh_index);

            // Cache should now be repaired with valid JSON.
            let cached = provider.get_index_from_cache().unwrap().unwrap();
            assert_eq!(cached.index, fresh_index);

            // `force_update: true` also bypasses a valid fresh cache.
            let mut newer_index = sample_index();
            newer_index.last_update = 2_000_000_000;
            let loaded_newer = provider
                .get_index_with(true, || Ok(newer_index.clone()))
                .unwrap();
            assert_eq!(loaded_newer, newer_index);
        });
    }

    #[test]
    fn corrupt_cache_falls_back_to_download_when_not_forced() {
        run_with_temp_dir(|runtime_dir| {
            std::fs::write(
                runtime_dir.join(PACKAGE_INDEX_CACHE_FILE),
                "{not valid json",
            )
            .unwrap();

            let provider = EspansoHubPackageProvider::new(runtime_dir, false);
            let fresh_index = sample_index();
            let loaded = provider
                .get_index_with(false, || Ok(fresh_index.clone()))
                .unwrap();
            assert_eq!(loaded, fresh_index);

            let cached = provider.get_index_from_cache().unwrap().unwrap();
            assert_eq!(cached.index, fresh_index);
        });
    }

    #[test]
    fn cache_validity_handles_boundaries_and_underflow() {
        let now = 10_000;
        assert!(is_cache_valid(now, now));
        assert!(is_cache_valid(
            now - PACKAGE_INDEX_CACHE_INVALIDATION_SECONDS,
            now
        ));
        assert!(!is_cache_valid(
            now - PACKAGE_INDEX_CACHE_INVALIDATION_SECONDS - 1,
            now
        ));

        // Guard against underflow when current_unix < PACKAGE_INDEX_CACHE_INVALIDATION_SECONDS
        assert!(is_cache_valid(0, 100));
        assert!(is_cache_valid(50, 100));

        // Reject future timestamps caused by backwards clock skew
        assert!(!is_cache_valid(now + 1, now));
        assert!(!is_cache_valid(now + 3600, now));
    }

    #[test]
    fn save_index_to_cache_creates_missing_runtime_dir_atomically() {
        run_with_temp_dir(|base| {
            let nested_runtime_dir = base.join("nested").join("runtime");
            assert!(!nested_runtime_dir.exists());

            let provider = EspansoHubPackageProvider::new(&nested_runtime_dir, false);
            let index = sample_index();
            provider.save_index_to_cache(&index).unwrap();

            assert!(nested_runtime_dir.join(PACKAGE_INDEX_CACHE_FILE).is_file());
            // Ensure no leftover temp files remain in runtime_dir
            let entries: Vec<_> = std::fs::read_dir(&nested_runtime_dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
                .collect();
            assert_eq!(entries, vec![PACKAGE_INDEX_CACHE_FILE]);
        });
    }

    #[test]
    fn get_index_with_returns_downloaded_index_even_when_cache_write_fails() {
        run_with_temp_dir(|base| {
            // Point runtime_dir at a regular file so create_dir_all fails on cache write
            let blocking_file = base.join("not_a_dir");
            std::fs::write(&blocking_file, "occupied").unwrap();

            let provider = EspansoHubPackageProvider::new(&blocking_file, false);
            let fresh_index = sample_index();
            let loaded = provider
                .get_index_with(true, || Ok(fresh_index.clone()))
                .unwrap();
            assert_eq!(loaded, fresh_index);
        });
    }
}
