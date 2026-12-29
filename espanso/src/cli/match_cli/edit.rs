/*
 * This file is part of espanso.
 *
 * Copyright (C) 2019-2026 Federico Terzi and the espanso contributors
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

use std::fs::{File, OpenOptions};
use std::path::{Component, Path, PathBuf};

use anyhow::{ensure, Context, Result};
use clap::{App, Arg, ArgMatches, SubCommand};
use espanso_config::edit::{add_match, remove_match_at, remove_matches_with_rev, NewMatch};
use fs2::FileExt;

use crate::path::Paths;

struct MatchEditLock(File);

impl Drop for MatchEditLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn acquire_edit_lock(paths: &Paths) -> Result<MatchEditLock> {
    std::fs::create_dir_all(&paths.runtime)?;
    let lock_path = paths.runtime.join("espanso-match-edit.lock");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .with_context(|| format!("failed to open lock file {}", lock_path.display()))?;
    file.lock_exclusive()
        .with_context(|| format!("failed to lock {}", lock_path.display()))?;
    Ok(MatchEditLock(file))
}

fn flag(name: &'static str, short: Option<char>, help: &'static str) -> Arg<'static> {
    let arg = Arg::with_name(name).long(name).help(help);
    if let Some(ch) = short {
        arg.short(ch)
    } else {
        arg
    }
}

fn file_arg() -> Arg<'static> {
    flag(
        "file",
        Some('f'),
        "Match file under match/ (default: base.yml)",
    )
    .takes_value(true)
}

pub(crate) fn add_subcommand() -> App<'static> {
    SubCommand::with_name("add")
        .about("Add a new match to a match file")
        .arg(
            flag("trigger", Some('t'), "Trigger string (repeatable)")
                .takes_value(true)
                .multiple(true)
                .number_of_values(1),
        )
        .arg(flag("regex", None, "Regular expression trigger").takes_value(true))
        .arg(
            flag("replace", Some('r'), "Replacement text")
                .required(true)
                .takes_value(true),
        )
        .arg(file_arg())
        .arg(flag("label", Some('l'), "Optional label").takes_value(true))
        .arg(flag("word", Some('w'), "Only trigger on word boundaries"))
        .arg(flag("propagate-case", None, "Propagate trigger casing"))
        .arg(flag(
            "force",
            None,
            "Add even if the trigger or regex already exists in the file",
        ))
}

pub(crate) fn remove_subcommand() -> App<'static> {
    SubCommand::with_name("remove")
        .about("Remove a trigger or match from a match file")
        .arg(
            flag("trigger", Some('t'), "Trigger or regex to remove")
                .required_unless("index")
                .conflicts_with("index")
                .takes_value(true),
        )
        .arg(
            flag(
                "index",
                None,
                "0-based match index from 'espanso match list -f <file> --json' (requires --rev)",
            )
            .conflicts_with_all(&["trigger", "all"])
            .requires("rev")
            .takes_value(true),
        )
        .arg(
            flag(
                "rev",
                None,
                "Expected file revision from 'espanso match list -f <file> --json'",
            )
            .takes_value(true),
        )
        .arg(file_arg())
        .arg(flag(
            "all",
            None,
            "Remove the trigger from all matching entries",
        ))
}

pub fn add_main(cli_args: &ArgMatches, paths: &Paths) -> Result<()> {
    let (target, _) = resolve_match_file(paths, cli_args.value_of("file"), false)?;
    let _lock = acquire_edit_lock(paths)?;
    let entry = NewMatch {
        label: cli_args.value_of("label").map(ToString::to_string),
        triggers: cli_args
            .values_of("trigger")
            .map_or_default(|v| v.map(ToString::to_string).collect()),
        regex: cli_args.value_of("regex").map(ToString::to_string),
        replace: cli_args
            .value_of("replace")
            .context("--replace is required")?
            .to_string(),
        word: cli_args.is_present("word"),
        propagate_case: cli_args.is_present("propagate-case"),
    };
    add_match(&target, &entry, cli_args.is_present("force"))?;
    println!("Added match to {}", target.display());
    Ok(())
}

pub fn remove_main(cli_args: &ArgMatches, paths: &Paths) -> Result<()> {
    let (target, _) = resolve_match_file(paths, cli_args.value_of("file"), false)?;
    let _lock = acquire_edit_lock(paths)?;
    if let Some(raw_index) = cli_args.value_of("index") {
        let index: usize = raw_index.parse().with_context(|| {
            format!("invalid --index '{raw_index}': expected a non-negative integer")
        })?;
        let rev = cli_args
            .value_of("rev")
            .context("--rev is required with --index")?;
        remove_match_at(&target, index, rev)?;
        println!("Removed match at index {index} from {}", target.display());
        return Ok(());
    }

    let needle = cli_args
        .value_of("trigger")
        .context("--trigger or --index is required")?;
    let removed = remove_matches_with_rev(
        &target,
        needle,
        cli_args.is_present("all"),
        cli_args.value_of("rev"),
    )?;
    println!(
        "Removed '{needle}' from {removed} match entry(ies) in {}",
        target.display()
    );
    Ok(())
}

pub(crate) fn resolve_match_file(
    paths: &Paths,
    target: Option<&str>,
    allow_readonly: bool,
) -> Result<(PathBuf, bool)> {
    let match_dir = normalize_dir(&paths.config.join("match"));
    let default_pkg_dir = match_dir.join("packages");
    let pkg_dir = normalize_dir(&paths.packages);

    let (raw_label, path) = match target {
        None => ("base.yml", match_dir.join("base.yml")),
        Some(raw) => {
            let trimmed = raw.trim();
            ensure!(
                !trimmed.is_empty()
                    && trimmed != "default"
                    && !trimmed.ends_with('/')
                    && !trimmed.ends_with('\\'),
                "invalid match file '{}': must stay inside match/",
                raw
            );

            let candidate = Path::new(trimmed);
            let path = if candidate.is_absolute() {
                ensure!(
                    !candidate
                        .components()
                        .any(|c| matches!(c, Component::ParentDir)),
                    "invalid match file '{}': must stay inside match/",
                    raw
                );
                let abs = normalize_dir(candidate);
                let in_match = is_strictly_inside(&abs, &abs_base(&match_dir)?);
                let in_pkg = is_apparent_in_packages(&abs, &default_pkg_dir, &pkg_dir)?;
                ensure!(
                    in_match || in_pkg,
                    "invalid match file '{}': must stay inside match/",
                    raw
                );
                ensure!(
                    has_yaml_ext(&abs),
                    "invalid match file '{}': must have a .yml or .yaml extension",
                    raw
                );
                abs
            } else {
                ensure!(
                    candidate
                        .components()
                        .all(|c| matches!(c, Component::Normal(_))),
                    "invalid match file '{}': must stay inside match/",
                    raw
                );
                let stripped = candidate.strip_prefix("match").unwrap_or(candidate);
                ensure!(
                    !stripped.as_os_str().is_empty() && !stripped.starts_with("config"),
                    "invalid match file '{}': must stay inside match/",
                    raw
                );
                if has_yaml_ext(stripped) {
                    match_dir.join(stripped)
                } else {
                    match_dir.join(format!("{}.yml", stripped.display()))
                }
            };
            (raw, path)
        }
    };

    let readonly = is_apparent_in_packages(&path, &default_pkg_dir, &pkg_dir)?
        || is_canonical_in_packages(&path, &default_pkg_dir, &pkg_dir);
    ensure!(
        allow_readonly || !readonly,
        "cannot modify read-only package match file '{}'",
        raw_label
    );
    Ok((path, readonly))
}

fn has_yaml_ext(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("yml") || e.eq_ignore_ascii_case("yaml"))
}

fn normalize_dir(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir
                if matches!(out.components().next_back(), Some(Component::Normal(_))) =>
            {
                out.pop();
            }
            Component::ParentDir
                if !out.as_os_str().is_empty()
                    && !matches!(out.components().next_back(), Some(Component::ParentDir)) => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub(crate) fn abs_base(path: &Path) -> Result<PathBuf> {
    Ok(if path.is_absolute() {
        path.to_path_buf()
    } else {
        normalize_dir(&std::env::current_dir()?.join(path))
    })
}

fn is_apparent_in_packages(path: &Path, default_pkg_dir: &Path, pkg_dir: &Path) -> Result<bool> {
    let check = |dir: &Path| -> Result<bool> {
        if path.is_absolute() == dir.is_absolute() {
            Ok(is_strictly_inside(path, dir))
        } else {
            Ok(is_strictly_inside(&abs_base(path)?, &abs_base(dir)?))
        }
    };
    Ok(check(default_pkg_dir)? || check(pkg_dir)?)
}

fn canonical_nearest(path: &Path) -> Option<PathBuf> {
    let mut tail = Vec::new();
    let mut cur = path;
    loop {
        if let Ok(mut canon) = std::fs::canonicalize(cur) {
            for part in tail.into_iter().rev() {
                canon.push(part);
            }
            return Some(canon);
        }
        tail.push(cur.file_name()?.to_os_string());
        cur = cur.parent()?;
    }
}

fn is_canonical_in_packages(path: &Path, default_pkg_dir: &Path, pkg_dir: &Path) -> bool {
    let Some(canon_target) = canonical_nearest(path) else {
        return false;
    };
    [default_pkg_dir, pkg_dir].into_iter().any(|dir| {
        std::fs::canonicalize(dir).is_ok_and(|cd| is_strictly_inside(&canon_target, &cd))
    })
}

fn component_eq(a: Component<'_>, b: Component<'_>) -> bool {
    #[cfg(windows)]
    {
        use std::path::Prefix;
        match (a, b) {
            (Component::Prefix(pa), Component::Prefix(pb)) => match (pa.kind(), pb.kind()) {
                (
                    Prefix::Disk(da) | Prefix::VerbatimDisk(da),
                    Prefix::Disk(db) | Prefix::VerbatimDisk(db),
                ) => da.eq_ignore_ascii_case(&db),
                _ => pa.as_os_str().eq_ignore_ascii_case(pb.as_os_str()),
            },
            _ => a.as_os_str().eq_ignore_ascii_case(b.as_os_str()),
        }
    }
    #[cfg(target_os = "macos")]
    {
        a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        a == b
    }
}

fn is_strictly_inside(path: &Path, dir: &Path) -> bool {
    let mut p = path.components();
    dir.components()
        .all(|dc| p.next().is_some_and(|pc| component_eq(pc, dc)))
        && p.next().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempdir::TempDir;

    fn test_paths(dir: &Path) -> Paths {
        Paths {
            config: dir.to_path_buf(),
            runtime: dir.join("runtime"),
            packages: dir.join("match").join("packages"),
            is_portable_mode: false,
        }
    }

    #[test]
    fn cli_add_remove_and_validation() {
        let dir = TempDir::new("cli_match_edit").unwrap();
        let paths = test_paths(dir.path());
        let args = "add -t :ty -t :thanks -r hello -w --propagate-case -l Thanks -f custom";
        let add = add_subcommand().get_matches_from(args.split_whitespace());
        add_main(&add, &paths).unwrap();

        let file = dir.path().join("match").join("custom.yml");
        let text = std::fs::read_to_string(&file).unwrap();
        for expected in [
            ":ty",
            ":thanks",
            "hello",
            "word: true",
            "propagate_case: true",
            "Thanks",
        ] {
            assert!(text.contains(expected), "missing {expected} in:\n{text}");
        }

        let dup =
            add_subcommand().get_matches_from(["add", "-t", ":ty", "-r", "again", "-f", "custom"]);
        assert!(add_main(&dup, &paths).is_err());

        let forced = add_subcommand()
            .get_matches_from(["add", "-t", ":ty", "-r", "again", "-f", "custom", "--force"]);
        add_main(&forced, &paths).unwrap();
        let text_forced = std::fs::read_to_string(&file).unwrap();
        assert!(
            text_forced.contains("hello") && text_forced.contains("again"),
            "{text_forced}"
        );

        let rem = remove_subcommand().get_matches_from([
            "remove",
            "-t",
            ":ty",
            "-f",
            "custom.yml",
            "--all",
        ]);
        remove_main(&rem, &paths).unwrap();
        let after = std::fs::read_to_string(&file).unwrap();
        assert!(
            !after.contains(":ty")
                && !after.contains("again")
                && after.contains(":thanks")
                && after.contains("hello"),
            "{after}"
        );

        let rem_last =
            remove_subcommand().get_matches_from(["remove", "-t", ":thanks", "-f", "custom.yml"]);
        remove_main(&rem_last, &paths).unwrap();
        let after_last = std::fs::read_to_string(&file).unwrap();
        assert!(
            !after_last.contains(":thanks") && !after_last.contains("hello"),
            "{after_last}"
        );

        let both =
            add_subcommand().get_matches_from(["add", "-t", ":a", "--regex", "b", "-r", "c"]);
        assert!(add_main(&both, &paths).is_err());

        let res = |s: &str, ro| resolve_match_file(&paths, Some(s), ro);
        for bad in "default config/default.yml match/ ../escape.yml /etc/passwd packages/p/package.yml match/packages/p/package.yml"
            .split_whitespace()
        {
            assert!(res(bad, false).is_err(), "{bad}");
        }
        assert_eq!(
            res("match/sub.yml", false).unwrap(),
            (dir.path().join("match/sub.yml"), false)
        );

        let abs_ok = dir.path().join("match/sub/notes.yaml");
        assert_eq!(
            res(abs_ok.to_str().unwrap(), false).unwrap(),
            (abs_ok, false)
        );

        let abs_pkg = paths.packages.join("demo/package.yml");
        assert!(res(abs_pkg.to_str().unwrap(), false).is_err());
        assert_eq!(
            res(abs_pkg.to_str().unwrap(), true).unwrap(),
            (abs_pkg, true)
        );

        for bad_abs in [
            dir.path().join("config/default.yml"),
            dir.path().join("match/readme.txt"),
            dir.path().join("match/../config/default.yml"),
        ] {
            assert!(
                res(bad_abs.to_str().unwrap(), true).is_err(),
                "{}",
                bad_abs.display()
            );
        }

        #[cfg(target_os = "macos")]
        {
            assert!(res("Packages/demo/package.yml", false).is_err());
            assert!(res("Packages/demo/package.yml", true).unwrap().1);
        }

        #[cfg(unix)]
        {
            // Symlink inside match/ (explicit or default base.yml) into packages/ is read-only
            let pkg_file = paths.packages.join("demo/package.yml");
            std::fs::create_dir_all(pkg_file.parent().unwrap()).unwrap();
            std::fs::write(&pkg_file, "matches: []\n").unwrap();
            let alias = dir.path().join("match/alias.yml");
            std::os::unix::fs::symlink(&pkg_file, &alias).unwrap();
            assert!(res("alias.yml", false).is_err());
            assert!(res("alias.yml", true).unwrap().1);
            let default_link = dir.path().join("match/base.yml");
            std::os::unix::fs::symlink(&pkg_file, &default_link).unwrap();
            assert!(resolve_match_file(&paths, None, false).is_err());
            assert!(resolve_match_file(&paths, None, true).unwrap().1);

            let ext = TempDir::new("cli_match_symlink_target").unwrap();
            let synced = ext.path().join("synced");
            std::fs::create_dir_all(&synced).unwrap();
            let cfg = TempDir::new("cli_match_symlink_cfg").unwrap();
            let link_match = cfg.path().join("match");
            std::os::unix::fs::symlink(&synced, &link_match).unwrap();
            let link_paths = test_paths(cfg.path());
            let apparent = link_match.join("base.yml");
            assert_eq!(
                resolve_match_file(&link_paths, Some(apparent.to_str().unwrap()), false).unwrap(),
                (apparent, false)
            );
            assert!(resolve_match_file(
                &link_paths,
                Some(synced.join("base.yml").to_str().unwrap()),
                true
            )
            .is_err());
        }
    }

    #[test]
    fn cli_remove_by_index_and_rev_flags() {
        use espanso_config::edit::{file_rev, RevConflictError};

        let dir = TempDir::new("cli_match_remove_index").unwrap();
        let paths = test_paths(dir.path());
        let file = dir.path().join("match").join("base.yml");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let yaml = "matches:\n  - trigger: \":dup\"\n    replace: \"first\"\n  - trigger: \":dup\"\n    replace: \"second\"\n";
        std::fs::write(&file, yaml).unwrap();
        let run = |cmd: &str| {
            let m = remove_subcommand().get_matches_from(cmd.split_whitespace());
            remove_main(&m, &paths)
        };
        let is_conflict = |r: &Result<()>| {
            r.as_ref()
                .err()
                .is_some_and(|e| e.downcast_ref::<RevConflictError>().is_some())
        };

        for bad in [
            "remove",
            "remove --index 0",
            "remove --index 0 --rev sha256:aa -t :dup",
            "remove --index 0 --rev sha256:aa --all",
        ] {
            assert!(remove_subcommand()
                .try_get_matches_from(bad.split_whitespace())
                .is_err());
        }

        let rev0 = file_rev(yaml.as_bytes());
        assert!(run(&format!("remove -f base.yml --index abc --rev {rev0}")).is_err());
        run(&format!("remove -f base.yml --index 0 --rev {rev0}")).unwrap();
        let after = std::fs::read_to_string(&file).unwrap();
        assert!(
            !after.contains("first") && after.contains("second"),
            "{after}"
        );

        // Stale rev fails with RevConflictError; read-only package fails before rev check
        assert!(is_conflict(&run(&format!(
            "remove -f base.yml --index 0 --rev {rev0}"
        ))));
        let pkg = paths.packages.join("demo").join("package.yml");
        std::fs::create_dir_all(pkg.parent().unwrap()).unwrap();
        std::fs::write(&pkg, yaml).unwrap();
        let pkg_args = remove_subcommand().get_matches_from([
            "remove",
            "-f",
            pkg.to_str().unwrap(),
            "--index",
            "0",
            "--rev",
            "sha256:0000000000000000000000000000000000000000000000000000000000000000",
        ]);
        let pkg_res = remove_main(&pkg_args, &paths);
        assert!(pkg_res.is_err() && !is_conflict(&pkg_res));

        // Concurrent removals with the same rev serialize: one succeeds, the rest conflict
        let race = dir.path().join("match").join("race.yml");
        let race_yaml = "matches:\n  - trigger: \":a\"\n    replace: \"1\"\n  - trigger: \":b\"\n    replace: \"2\"\n  - trigger: \":c\"\n    replace: \"3\"\n";
        std::fs::write(&race, race_yaml).unwrap();
        let race_rev = file_rev(race_yaml.as_bytes());
        let results: Vec<_> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..3)
                .map(|i| {
                    let (paths, rev) = (paths.clone(), race_rev.clone());
                    s.spawn(move || {
                        let cmd = format!("remove -f race.yml --index {i} --rev {rev}");
                        let m = remove_subcommand().get_matches_from(cmd.split_whitespace());
                        remove_main(&m, &paths)
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        assert_eq!(results.iter().filter(|r| is_conflict(r)).count(), 2);
    }
}
