//! Smoke CLI: parse one JSON document and report kind + id, export or check
//! the combined IR JSON Schema, or load and validate a whole project directory.
//!
//! - `proto <document.json>` — parse and describe one document.
//! - `proto schema [path]` — print the combined schema, or write it to `path`
//!   (the committed artifact is `schemas/ir.schema.json`).
//! - `proto schema --check` — compare the committed `schemas/ir.schema.json`
//!   against the generated one (semantic JSON comparison); for CI.
//! - `proto validate <project-dir>` — load the project directory and print
//!   every validation finding; exit 0 when no Error-severity finding exists,
//!   1 otherwise, 2 on load errors.

use proto::{Document, IrError, Severity, schema, validate_workspace};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage: proto <document.json> | proto schema [path] | proto schema --check | proto validate <project-dir>";

/// The committed schema artifact, absolute so `--check` works from any cwd.
const COMMITTED_SCHEMA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/schemas/ir.schema.json");

/// One parsed command line.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    /// `proto <document.json>`
    Describe(String),
    /// `proto schema`
    SchemaPrint,
    /// `proto schema <path>`
    SchemaWrite(String),
    /// `proto schema --check`
    SchemaCheck,
    /// `proto validate <project-dir>`
    Validate(String),
}

fn parse_args(args: &[String]) -> Result<Command, &'static str> {
    match args {
        [command] if command == "schema" => Ok(Command::SchemaPrint),
        [command, flag] if command == "schema" && flag == "--check" => Ok(Command::SchemaCheck),
        [command, path] if command == "schema" => Ok(Command::SchemaWrite(path.clone())),
        [command, dir] if command == "validate" => Ok(Command::Validate(dir.clone())),
        [path] if path.ends_with(".json") => Ok(Command::Describe(path.clone())),
        _ => Err(USAGE),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse_args(&args) {
        Ok(Command::Describe(path)) => describe_command(&path),
        Ok(Command::SchemaPrint) => {
            print!("{}", schema::ir_schema_json());
            ExitCode::SUCCESS
        }
        Ok(Command::SchemaWrite(path)) => match std::fs::write(&path, schema::ir_schema_json()) {
            Ok(()) => {
                println!("wrote {path}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: cannot write {path}: {e}");
                ExitCode::FAILURE
            }
        },
        Ok(Command::SchemaCheck) => schema_check_command(),
        Ok(Command::Validate(dir)) => validate_command(&dir),
        Err(usage) => {
            eprintln!("{usage}");
            ExitCode::FAILURE
        }
    }
}

/// `proto <document.json>`: parse and describe one document.
fn describe_command(path: &str) -> ExitCode {
    let Ok(source) = std::fs::read_to_string(path) else {
        eprintln!("error: cannot read {path}");
        return ExitCode::FAILURE;
    };
    match Document::from_json(&source) {
        Ok(doc) => {
            println!("{}", describe(&doc));
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {path}: {err}");
            ExitCode::FAILURE
        }
    }
}

/// `proto schema --check`: the committed artifact must equal the generated
/// schema (semantic JSON comparison, like the lib.rs drift test).
fn schema_check_command() -> ExitCode {
    let Ok(committed) = std::fs::read_to_string(COMMITTED_SCHEMA) else {
        eprintln!("error: cannot read {COMMITTED_SCHEMA}");
        return ExitCode::FAILURE;
    };
    let generated = schema::ir_schema_json();
    let matches = serde_json::from_str::<serde_json::Value>(&committed)
        .ok()
        .zip(serde_json::from_str::<serde_json::Value>(&generated).ok())
        .is_some_and(|(a, b)| a == b);
    if matches {
        println!("{COMMITTED_SCHEMA} matches the generated schema");
        ExitCode::SUCCESS
    } else {
        eprintln!(
            "{COMMITTED_SCHEMA} is stale; regenerate with `proto schema schemas/ir.schema.json`"
        );
        ExitCode::FAILURE
    }
}

/// `proto validate <project-dir>`: load the directory, print every finding as
/// `severity path: [Kind] message`, exit 0/1 on the worst severity, 2 on load
/// errors.
fn validate_command(dir: &str) -> ExitCode {
    let workspace = match proto::load_project(Path::new(dir)) {
        Ok(workspace) => workspace,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let findings = validate_workspace(&workspace);
    let mut errors = 0usize;
    for finding in &findings {
        println!("{}", format_finding(finding));
        if finding.severity == Severity::Error {
            errors += 1;
        }
    }
    if errors == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// One finding line: `severity path: [Kind] message`; warnings carry the
/// distinct `warning` prefix.
fn format_finding(finding: &IrError) -> String {
    let location = if finding.path.is_empty() {
        "[document]".to_string()
    } else {
        finding.path.join("/")
    };
    let severity = match finding.severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
    };
    format!(
        "{severity} {location}: [{:?}] {}",
        finding.kind, finding.message
    )
}

/// One-line summary of a parsed document.
fn describe(doc: &Document) -> String {
    match doc.id() {
        Some(id) => format!("{} \"{}\"", doc.kind(), id),
        None => doc.kind().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn describe_names_kind_and_id() {
        let doc = Document::from_json(
            r#"{ "Frame": { "schema_version": "1.0.0", "id": "login",
                     "theme": { "name": "brand", "mode": "light" },
                     "viewport": { "preset": "desktop" },
                     "root": { "id": "root", "type": "page" } } }"#,
        )
        .unwrap();
        assert_eq!(describe(&doc), "Frame \"login\"");
    }

    #[test]
    fn parses_every_command_form() {
        assert_eq!(
            parse_args(&args(&["document.json"])),
            Ok(Command::Describe("document.json".into()))
        );
        assert_eq!(parse_args(&args(&["schema"])), Ok(Command::SchemaPrint));
        assert_eq!(
            parse_args(&args(&["schema", "schemas/ir.schema.json"])),
            Ok(Command::SchemaWrite("schemas/ir.schema.json".into()))
        );
        assert_eq!(
            parse_args(&args(&["schema", "--check"])),
            Ok(Command::SchemaCheck)
        );
        assert_eq!(
            parse_args(&args(&["validate", "examples/hello_tabs_proto"])),
            Ok(Command::Validate("examples/hello_tabs_proto".into()))
        );
    }

    #[test]
    fn rejects_malformed_command_lines_with_the_usage() {
        for list in [
            &[][..],
            &["schema", "a", "b"][..],
            &["validate"][..],
            &["validate", "a", "b"][..],
            &["bogus"][..],
            &["document.txt"][..],
        ] {
            assert_eq!(parse_args(&args(list)), Err(USAGE), "{list:?}");
        }
    }

    #[test]
    fn finding_lines_carry_severity_path_kind_and_message() {
        let error = IrError::new(
            &["root".into(), "title".into()],
            proto::IrErrorKind::BadData,
            "boom",
        );
        assert_eq!(format_finding(&error), "error root/title: [BadData] boom");
        let warning = IrError::warning(
            &["components".into(), "0".into()],
            proto::IrErrorKind::UnresolvedRef,
            "boom",
        );
        assert_eq!(
            format_finding(&warning),
            "warning components/0: [UnresolvedRef] boom"
        );
        let document_level = IrError::new(&[], proto::IrErrorKind::BadVersion, "boom");
        assert_eq!(
            format_finding(&document_level),
            "error [document]: [BadVersion] boom"
        );
    }
}
