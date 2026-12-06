//! Direct-dependency budget for the published crate.
//!
//! The library started with two direct dependencies (`quick-xml`, `flate2`).
//! Feature work later added `crc32fast`, Linux-only `rustix`, and `memchr`
//! inside ordinary improvement commits, so the surface grew without a gate.
//! This test freezes the intentional set and the feature pins that keep
//! compression pure-Rust and XML/ACL crates from pulling default features.
//!
//! To add a dependency on purpose: update [`ALLOWED_DEPENDENCIES`] or
//! [`ALLOWED_LINUX_DEPENDENCIES`], keep the feature pins below, and update the
//! "Dependencies and checks" section of README.md.

use std::fs;
use std::path::PathBuf;

const LINUX_DEPENDENCIES: &str = "[target.'cfg(target_os = \"linux\")'.dependencies]";

/// Host-independent direct dependencies of the published crate.
const ALLOWED_DEPENDENCIES: &[&str] = &["crc32fast", "flate2", "memchr", "quick-xml"];

/// Linux-only direct dependencies (`target.'cfg(target_os = "linux")'`).
const ALLOWED_LINUX_DEPENDENCIES: &[&str] = &["rustix"];

fn manifest() -> String {
    // `cargo package` rewrites Cargo.toml into [dependencies.name] tables.
    // Prefer Cargo.toml.orig when present so the budget sees the authored form.
    // Normalize CRLF so Windows checkouts and fixtures share one parser.
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let path = {
        let orig = dir.join("Cargo.toml.orig");
        if orig.is_file() {
            orig
        } else {
            dir.join("Cargo.toml")
        }
    };
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()))
        .replace("\r\n", "\n")
}

#[test]
fn direct_dependencies_match_the_allowlist() {
    assert_eq!(check_dependency_budget(&manifest()), Ok(()));
}

#[test]
fn dependency_feature_pins_stay_minimal() {
    assert_eq!(check_feature_pins(&manifest()), Ok(()));
}

#[test]
fn allowlist_rejects_an_extra_direct_dependency() {
    // Reproduces the class of mistake in 0b098fb / 1ed086d / 5784cd3: a new
    // crate appears in [dependencies] inside a feature commit, with no budget.
    let source = manifest();
    let mutated = source.replacen("memchr = \"2.8\"\n", "memchr = \"2.8\"\nserde = \"1\"\n", 1);
    assert_ne!(
        mutated, source,
        "the serde insertion must change the manifest"
    );
    let error = check_dependency_budget(&mutated).expect_err("extra root dependency");
    assert!(
        error.contains("root [dependencies]"),
        "error should name the drifted table: {error}"
    );
    assert!(
        error.contains("serde") || error.contains("dependency budget"),
        "error should make the allowlist miss obvious: {error}"
    );
}

#[test]
fn feature_pins_reject_unpinned_flate2() {
    // Reproduces dropping the pure-Rust compression pin (default flate2 can
    // select a C zlib backend through its default features).
    let mutated = manifest().replace(
        "flate2 = { version = \"1.1\", default-features = false, features = [\"rust_backend\"] }",
        "flate2 = \"1.1\"",
    );
    let error = check_feature_pins(&mutated).expect_err("unpinned flate2");
    assert!(
        error.contains("flate2"),
        "error should name flate2: {error}"
    );
}

#[test]
fn budget_rejects_dev_dependencies() {
    let mutated = format!("{}\n[dev-dependencies]\nserde = \"1\"\n", manifest());
    let error = check_dependency_budget(&mutated).expect_err("dev-dependencies");
    assert!(
        error.contains("[dev-dependencies]"),
        "error should name the forbidden table: {error}"
    );
}

#[test]
fn crlf_manifests_still_reject_an_extra_dependency() {
    // Build a CRLF fixture from LF text so the probe works on Windows checkouts
    // whose on-disk Cargo.toml is already CRLF.
    let lf = manifest();
    let crlf = lf.replace('\n', "\r\n");
    let normalized = crlf.replace("\r\n", "\n");
    assert_eq!(normalized, lf, "CRLF normalization must round-trip to LF");
    let mutated = normalized.replacen("memchr = \"2.8\"\n", "memchr = \"2.8\"\nserde = \"1\"\n", 1);
    assert_ne!(mutated, normalized, "CRLF fixtures must still be mutable");
    check_dependency_budget(&mutated).expect_err("extra root dependency under CRLF");
}

fn check_dependency_budget(manifest: &str) -> Result<(), String> {
    let root = table_body(manifest, "[dependencies]")?;
    let linux = table_body(manifest, LINUX_DEPENDENCIES)?;
    assert_deps(
        root,
        ALLOWED_DEPENDENCIES,
        "root [dependencies]",
        "update ALLOWED_DEPENDENCIES in tests/dependency_budget.rs and README.md's Dependencies section",
    )?;
    assert_deps(
        linux,
        ALLOWED_LINUX_DEPENDENCIES,
        "Linux [dependencies]",
        "update ALLOWED_LINUX_DEPENDENCIES in tests/dependency_budget.rs and README.md's Dependencies section",
    )?;
    for forbidden in ["[dev-dependencies]", "[build-dependencies]"] {
        if manifest.contains(forbidden) {
            return Err(format!(
                "{forbidden} would add crate-level dependencies the CLI and tests must not introduce; remove it or move the tool to a separate workspace"
            ));
        }
    }
    Ok(())
}

fn check_feature_pins(manifest: &str) -> Result<(), String> {
    let root = table_body(manifest, "[dependencies]")?;
    let linux = table_body(manifest, LINUX_DEPENDENCIES)?;
    for name in ["quick-xml", "flate2"] {
        let line = dependency_line(root, name)?;
        if !line.contains("default-features = false") {
            return Err(format!(
                "{name} must set default-features = false so another crate's features cannot widen what this build accepts; restore the pin in Cargo.toml"
            ));
        }
    }
    let flate2 = dependency_line(root, "flate2")?;
    if !flate2.contains("\"rust_backend\"") {
        return Err(
            "flate2 must keep features = [\"rust_backend\"] so compression stays pure Rust; restore the pin in Cargo.toml"
                .into(),
        );
    }
    let rustix = dependency_line(linux, "rustix")?;
    if !rustix.contains("default-features = false") {
        return Err(
            "rustix must set default-features = false; restore the pin in Cargo.toml".into(),
        );
    }
    if !(rustix.contains("\"fs\"") && rustix.contains("\"std\"")) {
        return Err(
            "rustix must keep features = [\"fs\", \"std\"] for ACL reads without unsafe code; restore the pin in Cargo.toml"
                .into(),
        );
    }
    Ok(())
}

fn table_body<'a>(manifest: &'a str, header: &str) -> Result<&'a str, String> {
    let start = manifest
        .find(header)
        .ok_or_else(|| format!("Cargo.toml is missing {header}"))?;
    let after = &manifest[start + header.len()..];
    let end = after
        .find("\n[")
        .map(|index| index + 1)
        .unwrap_or(after.len());
    Ok(after[..end].trim())
}

fn dependency_names(table: &str) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for line in table.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let name = line
            .split_once('=')
            .map(|(name, _)| name.trim())
            .unwrap_or(line);
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(format!(
                "could not parse dependency name from {line:?}; keep Cargo.toml entries as `name = ...`"
            ));
        }
        names.push(name.to_owned());
    }
    names.sort();
    names.dedup();
    Ok(names)
}

fn dependency_line<'a>(table: &'a str, name: &str) -> Result<&'a str, String> {
    table
        .lines()
        .map(str::trim)
        .find(|line| {
            line.split_once('=')
                .is_some_and(|(key, _)| key.trim() == name)
        })
        .ok_or_else(|| format!("Cargo.toml is missing dependency {name}"))
}

fn assert_deps(table: &str, allowed: &[&str], label: &str, fix: &str) -> Result<(), String> {
    let mut expected: Vec<_> = allowed.iter().map(|name| (*name).to_owned()).collect();
    expected.sort();
    let actual = dependency_names(table)?;
    if actual != expected {
        return Err(format!(
            "{label} drifted from the dependency budget ({fix}): left={actual:?} right={expected:?}",
            fix = fix
        ));
    }
    Ok(())
}
