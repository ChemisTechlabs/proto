//! Smoke CLI: parse one document file (RON or JSON) and report kind + id.

use proto::Document;
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: proto <document.ron|document.json>");
        return ExitCode::FAILURE;
    };
    let Ok(source) = std::fs::read_to_string(&path) else {
        eprintln!("error: cannot read {path}");
        return ExitCode::FAILURE;
    };

    let parsed = if path.ends_with(".json") {
        Document::from_json(&source).map_err(|e| e.to_string())
    } else {
        Document::from_ron(&source).map_err(|e| e.to_string())
    };

    match parsed {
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

    #[test]
    fn describe_names_kind_and_id() {
        let doc = Document::from_ron(
            r#"Frame( schema_version: "1.0.0", id: "login",
                     theme: ( name: "brand", mode: "light" ),
                     viewport: ( preset: "desktop" ),
                     root: ( id: "root", type: "page" ) )"#,
        )
        .unwrap();
        assert_eq!(describe(&doc), "Frame \"login\"");
    }
}
