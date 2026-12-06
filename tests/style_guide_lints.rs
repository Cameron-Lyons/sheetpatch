//! Keep the Google Rust Style Guide checks that Clippy can enforce.
//!
//! Commit 27d325f turned the guide's checkable rules into Cargo.toml and
//! crate-root lint configuration. Cleanup in #40 deleted the adjacent
//! rationale comments; nothing stopped a later cleanup from deleting the
//! lint entries themselves. These tests require the configured set to stay.

const CARGO_TOML: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));
const LIB_RS: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs"));
const MAIN_RS: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/main.rs"));

/// Clippy lints configured for every target in Cargo.toml (27d325f).
const CARGO_CLIPPY_WARNS: &[&str] = &[
    "absolute_paths",
    "enum_glob_use",
    "wildcard_imports",
    "format_push_string",
    "missing_assert_message",
    "needless_for_each",
    "undocumented_unsafe_blocks",
];

/// Library API lints configured in src/lib.rs (27d325f).
const LIB_WARNS: &[&str] = &[
    "clippy::exhaustive_enums",
    "clippy::exhaustive_structs",
    "clippy::missing_errors_doc",
    "clippy::missing_panics_doc",
    "clippy::must_use_candidate",
    "clippy::return_self_not_must_use",
    "clippy::unwrap_used",
    "missing_debug_implementations",
];

fn cargo_toml() -> String {
    // Windows checkouts may use CRLF; normalize so fixtures and parsers agree.
    CARGO_TOML.replace("\r\n", "\n")
}

fn lib_rs() -> String {
    LIB_RS.replace("\r\n", "\n")
}

fn main_rs() -> String {
    MAIN_RS.replace("\r\n", "\n")
}

#[test]
fn cargo_toml_keeps_the_style_guide_clippy_table() {
    assert_eq!(check_cargo_clippy_table(&cargo_toml()), Ok(()));
}

#[test]
fn library_and_binary_keep_their_api_lints() {
    assert_eq!(check_lib_lints(&lib_rs()), Ok(()));
    assert_eq!(check_main_lints(&main_rs()), Ok(()));
}

#[test]
fn missing_cargo_clippy_lint_is_rejected() {
    // Reproduces deleting a style-guide lint entry during "cleanup", the
    // same class of edit that removed the table's rationale comments in #40.
    let source = cargo_toml();
    let table = clippy_table(&source).expect("clippy table");
    let mutated = source.replacen(table, &table.replace("absolute_paths = \"warn\"\n", ""), 1);
    assert_ne!(
        mutated, source,
        "removing absolute_paths must change Cargo.toml"
    );
    let error = check_cargo_clippy_table(&mutated).expect_err("removed absolute_paths");
    assert!(
        error.contains("absolute_paths"),
        "error should name the missing lint: {error}"
    );
}

#[test]
fn missing_forbid_unsafe_is_rejected() {
    let source = lib_rs();
    let mutated = source.replace("#![forbid(unsafe_code)]\n", "");
    assert_ne!(
        mutated, source,
        "removing forbid(unsafe_code) must change lib.rs"
    );
    let error = check_lib_lints(&mutated).expect_err("removed forbid(unsafe_code)");
    assert!(
        error.contains("forbid(unsafe_code)"),
        "error should name the missing lint: {error}"
    );
}

fn check_cargo_clippy_table(manifest: &str) -> Result<(), String> {
    let table = clippy_table(manifest)?;
    for lint in CARGO_CLIPPY_WARNS {
        let entry = format!("{lint} = \"warn\"");
        if !table.contains(&entry) {
            return Err(format!(
                "Cargo.toml [lints.clippy] is missing `{entry}`; restore it so the Google Rust Style Guide rule stays checked (see commit 27d325f)"
            ));
        }
    }
    Ok(())
}

fn check_lib_lints(source: &str) -> Result<(), String> {
    for attr in ["#![forbid(unsafe_code)]", "#![deny(missing_docs)]"] {
        if !source.contains(attr) {
            return Err(format!(
                "src/lib.rs is missing `{attr}`; restore it so the crate's safety and docs policy stays enforced"
            ));
        }
    }
    let warn = warn_attribute(source, "src/lib.rs")?;
    for lint in LIB_WARNS {
        if !warn.contains(lint) {
            return Err(format!(
                "src/lib.rs #![warn(...)] is missing `{lint}`; restore it so the API style-guide checks stay enforced (see commit 27d325f)"
            ));
        }
    }
    Ok(())
}

fn check_main_lints(source: &str) -> Result<(), String> {
    for attr in ["#![forbid(unsafe_code)]", "#![warn(clippy::unwrap_used)]"] {
        if !source.contains(attr) {
            return Err(format!(
                "src/main.rs is missing `{attr}`; restore it so the binary matches the library's unwrap and safety policy"
            ));
        }
    }
    Ok(())
}

fn clippy_table(manifest: &str) -> Result<&str, String> {
    table_body(manifest, "[lints.clippy]")
}

fn table_body<'a>(manifest: &'a str, header: &str) -> Result<&'a str, String> {
    let start = manifest.find(header).ok_or_else(|| {
        format!(
            "Cargo.toml is missing {header}; restore the style-guide Clippy table from commit 27d325f"
        )
    })?;
    let after = &manifest[start + header.len()..];
    let end = after
        .find("\n[")
        .map(|index| index + 1)
        .unwrap_or(after.len());
    Ok(after[..end].trim())
}

fn warn_attribute<'a>(source: &'a str, path: &str) -> Result<&'a str, String> {
    let start = source.find("#![warn(").ok_or_else(|| {
        format!(
            "{path} is missing a #![warn(...)] attribute; restore the API lint list from commit 27d325f"
        )
    })?;
    let after = &source[start..];
    let end = after.find(")]").ok_or_else(|| {
        format!("{path} #![warn(...)] is unclosed; restore the API lint list from commit 27d325f")
    })?;
    Ok(&after[..=end + 1])
}
