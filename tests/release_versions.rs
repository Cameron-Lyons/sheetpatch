//! Keep release and README version strings aligned with Cargo.toml.
//!
//! Release preparation commits (16d03cd, 241d8a0, 7bf59ce) rewrote RELEASE.md
//! version numbers by hand. After 1.2.0 shipped, the intro still said
//! "The next release is 1.2.0, which adds …", so the checklist described an
//! already-published release. These tests require publication/command versions
//! to match Cargo.toml and forbid that stale "next release" phrasing.

use std::fs;
use std::path::PathBuf;

const CARGO_TOML: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));
const RELEASE_MD: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/RELEASE.md"));
const README_MD: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/README.md"));

fn normalize(text: &str) -> String {
    // Windows checkouts may use CRLF; normalize before newline-sensitive checks.
    text.replace("\r\n", "\n")
}

fn cargo_toml() -> String {
    // Prefer the authored manifest when `cargo package` rewrote Cargo.toml.
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let orig = dir.join("Cargo.toml.orig");
    if orig.is_file() {
        return normalize(
            &fs::read_to_string(&orig)
                .unwrap_or_else(|error| panic!("failed to read {}: {error}", orig.display())),
        );
    }
    normalize(CARGO_TOML)
}

fn release_md() -> String {
    normalize(RELEASE_MD)
}

fn readme_md() -> String {
    normalize(README_MD)
}

fn fuzz_lock() -> Option<String> {
    // fuzz/ is a separate workspace and is not included in the published
    // package, so this check runs only in a full source checkout.
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fuzz/Cargo.lock");
    path.is_file()
        .then(|| {
            fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()))
        })
        .map(|text| normalize(&text))
}

#[test]
fn release_notes_match_cargo_toml_versions() {
    assert_eq!(check_release_notes(&cargo_toml(), &release_md()), Ok(()));
}

#[test]
fn readme_dependency_line_matches_package_version() {
    assert_eq!(check_readme_dependency(&cargo_toml(), &readme_md()), Ok(()));
}

#[test]
fn fuzz_lock_sheetpatch_version_matches_package() {
    let Some(lock) = fuzz_lock() else {
        return;
    };
    assert_eq!(check_fuzz_lock(&cargo_toml(), &lock), Ok(()));
}

#[test]
fn stale_next_release_blurb_is_rejected() {
    // Reproduces the post-1.2.0 RELEASE.md intro that still advertised 1.2.0
    // as "the next release" after that version had already shipped.
    let stale = concat!(
        "# Releasing sheetpatch\n\n",
        "The next release is 1.2.0, which adds cell iterators and a\n",
        "compression thread limit.\n",
    );
    let error = check_release_notes(&cargo_toml(), stale).expect_err("stale next-release blurb");
    assert!(
        error.contains("next release"),
        "error should name the forbidden phrasing: {error}"
    );
}

#[test]
fn mismatched_publication_version_is_rejected() {
    let version = package_version(&cargo_toml()).expect("package version");
    let wrong = release_md().replace(&version, "0.0.0");
    let error = check_release_notes(&cargo_toml(), &wrong).expect_err("mismatched version");
    assert!(
        error.contains("0.0.0") || error.contains(&version),
        "error should name the version drift: {error}"
    );
}

fn check_release_notes(cargo_toml: &str, release: &str) -> Result<(), String> {
    if release.to_ascii_lowercase().contains("the next release is") {
        return Err(
            "RELEASE.md must not say \"The next release is …\"; that blurb goes stale after the version ships. Describe release contents in CHANGELOG.md and keep version numbers only in the commands/publication steps"
                .into(),
        );
    }

    let version = package_version(cargo_toml)?;
    let rust_version = rust_version(cargo_toml)?;
    let required = [
        format!("sheetpatch-{version}"),
        format!("`{version}`"),
        format!("`v{version}`"),
        format!("--version {version}"),
        format!("sheetpatch {version}"),
        format!("cargo +{rust_version}.0"),
        format!("Rust {rust_version}.0"),
    ];
    for needle in required {
        if !release.contains(&needle) {
            return Err(format!(
                "RELEASE.md is missing {needle:?}; update the release checklist to match Cargo.toml (version {version}, rust-version {rust_version})"
            ));
        }
    }
    Ok(())
}

fn check_readme_dependency(cargo_toml: &str, readme: &str) -> Result<(), String> {
    let version = package_version(cargo_toml)?;
    let (major, minor, _) = split_semver(&version)?;
    let expected = format!("sheetpatch = \"{major}.{minor}\"");
    if !readme.contains(&expected) {
        return Err(format!(
            "README.md must show `{expected}` for the current Cargo.toml version {version}"
        ));
    }
    Ok(())
}

fn check_fuzz_lock(cargo_toml: &str, lock: &str) -> Result<(), String> {
    let version = package_version(cargo_toml)?;
    let block = format!("name = \"sheetpatch\"\nversion = \"{version}\"");
    if !lock.contains(&block) {
        return Err(format!(
            "fuzz/Cargo.lock must list sheetpatch at version {version}, matching Cargo.toml"
        ));
    }
    Ok(())
}

fn package_version(cargo_toml: &str) -> Result<String, String> {
    string_field(cargo_toml, "version")
}

fn rust_version(cargo_toml: &str) -> Result<String, String> {
    string_field(cargo_toml, "rust-version")
}

fn string_field(cargo_toml: &str, field: &str) -> Result<String, String> {
    let prefix = format!("{field} = \"");
    for line in cargo_toml.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix(&prefix)
            && let Some(end) = rest.find('"')
        {
            return Ok(rest[..end].to_owned());
        }
    }
    Err(format!("Cargo.toml is missing {field}"))
}

fn split_semver(version: &str) -> Result<(&str, &str, &str), String> {
    let mut parts = version.split('.');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(major), Some(minor), Some(patch), None) => Ok((major, minor, patch)),
        _ => Err(format!(
            "Cargo.toml version {version:?} is not major.minor.patch"
        )),
    }
}
