//! The `props_schema` type-expression grammar (docs/ir-components.md).
//!
//! A component's public API is a map `prop name -> type expression`. The
//! documented forms are exactly three:
//!
//! - a scalar name: `string`, `number`, `bool` (the same vocabulary as state
//!   vars);
//! - an enum of literals: `enum(primary, secondary, ghost)`;
//! - a list of records with named typed fields: `list<{ label: string }>`.
//!
//! Field types recurse (a record field may itself be an enum or a list), and
//! whitespace around tokens is ignored, so `list<{label:string}>` and
//! `list<{ label: string }>` parse identically. Anything else is malformed
//! and a load error at registry scan ([`crate::validate::ProjectComponents`])
//! and at component validation.
//!
//! This module derives nothing schemars-related: a type expression is not an
//! IR document type, it is validated grammar over the `props_schema` strings.
//!
//! Reference: docs/ir-components.md ("Def rules"), docs/ir.md §3.

use crate::values::{IrValue, classify_ref};
use std::collections::BTreeMap;
use std::fmt;

/// The scalar kinds of the documented vocabulary (docs/ir-components.md:
/// "the same vocabulary as state vars").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScalarKind {
    String,
    Number,
    Bool,
}

impl ScalarKind {
    fn as_str(self) -> &'static str {
        match self {
            ScalarKind::String => "string",
            ScalarKind::Number => "number",
            ScalarKind::Bool => "bool",
        }
    }
}

/// A parsed type expression of one `props_schema` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeExpr {
    /// `string` | `number` | `bool`.
    Scalar(ScalarKind),
    /// `enum(a, b, ...)` — a closed set of string literals.
    Enum(Vec<String>),
    /// `list<{ field: type, ... }>` — a list of closed records.
    List(RecordShape),
}

/// The record shape of a `list<{ ... }>` expression: named, typed fields.
///
/// Records are closed, matching the crate's `deny_unknown_fields` convention:
/// every declared field must be present in each item, and undeclared fields
/// are rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordShape {
    pub fields: BTreeMap<String, TypeExpr>,
}

/// A malformed type expression. The message names the offending position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaError(pub String);

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SchemaError {}

/// Shape of an `IrValue`, for error messages.
fn value_shape(value: &IrValue) -> &'static str {
    match value {
        IrValue::Str(_) => "a string",
        IrValue::Int(_) => "an integer",
        IrValue::Float(_) => "a float",
        IrValue::Bool(_) => "a boolean",
        IrValue::Map(_) => "a map",
        IrValue::List(_) => "a list",
    }
}

/// Whether a string value is a runtime-resolved reference (token, fn, or any
/// `@` scope). Reference values skip type-checking: their type is only known
/// at runtime.
fn is_runtime_ref(s: &str) -> bool {
    classify_ref(s).is_some()
}

impl TypeExpr {
    /// Parse one `props_schema` type expression. Accepts exactly the
    /// documented forms; anything else is a [`SchemaError`].
    pub fn parse(source: &str) -> Result<TypeExpr, SchemaError> {
        let mut parser = Parser {
            chars: source.chars().collect(),
            pos: 0,
            source,
        };
        let expr = parser.parse_expr()?;
        parser.skip_ws();
        if parser.pos < parser.chars.len() {
            return Err(parser.error("unexpected trailing characters"));
        }
        Ok(expr)
    }

    /// Human-readable form of the expression, for error messages.
    pub fn describe(&self) -> String {
        match self {
            TypeExpr::Scalar(kind) => kind.as_str().to_string(),
            TypeExpr::Enum(members) => format!("enum({})", members.join(", ")),
            TypeExpr::List(shape) => {
                let fields = shape
                    .fields
                    .iter()
                    .map(|(name, expr)| format!("{name}: {}", expr.describe()))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("list<{{ {fields} }}>")
            }
        }
    }

    /// Type-check a literal instance or variation prop value against the
    /// expression. Runtime references (token/fn/`@` strings) skip the check —
    /// their type is only known when resolved. Returns a clear message on
    /// mismatch.
    pub fn check_value(&self, value: &IrValue) -> Result<(), String> {
        if let IrValue::Str(s) = value
            && is_runtime_ref(s)
        {
            return Ok(());
        }
        match self {
            TypeExpr::Scalar(kind) => match (kind, value) {
                (ScalarKind::String, IrValue::Str(_)) => Ok(()),
                (ScalarKind::Number, IrValue::Int(_) | IrValue::Float(_)) => Ok(()),
                (ScalarKind::Bool, IrValue::Bool(_)) => Ok(()),
                _ => Err(format!(
                    "expected {}, found {}",
                    kind.as_str(),
                    value_shape(value)
                )),
            },
            TypeExpr::Enum(members) => match value {
                IrValue::Str(s) if members.iter().any(|m| m == s) => Ok(()),
                IrValue::Str(s) => Err(format!(
                    "`{s}` is not one of the enum members ({})",
                    members.join(", ")
                )),
                _ => Err(format!(
                    "expected one of ({}), found {}",
                    members.join(", "),
                    value_shape(value)
                )),
            },
            TypeExpr::List(shape) => match value {
                IrValue::List(items) => {
                    for (index, item) in items.iter().enumerate() {
                        shape
                            .check_record(item)
                            .map_err(|e| format!("item {index}: {e}"))?;
                    }
                    Ok(())
                }
                _ => Err(format!(
                    "expected a list of records, found {}",
                    value_shape(value)
                )),
            },
        }
    }
}

impl RecordShape {
    /// Type-check one record item: a map holding every declared field with a
    /// matching value and no undeclared fields.
    fn check_record(&self, item: &IrValue) -> Result<(), String> {
        let IrValue::Map(entries) = item else {
            return Err(format!(
                "expected a record map, found {}",
                value_shape(item)
            ));
        };
        for (name, expr) in &self.fields {
            match entries.get(name) {
                Some(value) => expr
                    .check_value(value)
                    .map_err(|e| format!("field `{name}`: {e}"))?,
                None => return Err(format!("missing field `{name}`")),
            }
        }
        for key in entries.keys() {
            if !self.fields.contains_key(key) {
                return Err(format!("unknown field `{key}`"));
            }
        }
        Ok(())
    }
}

/// Recursive-descent parser over the character vector.
struct Parser<'a> {
    chars: Vec<char>,
    pos: usize,
    source: &'a str,
}

impl<'a> Parser<'a> {
    fn error(&self, message: &str) -> SchemaError {
        SchemaError(format!(
            "malformed type expression `{}` at char {}: {message}",
            self.source, self.pos
        ))
    }

    fn skip_ws(&mut self) {
        while self.pos < self.chars.len() && self.chars[self.pos].is_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn expect(&mut self, expected: char) -> Result<(), SchemaError> {
        self.skip_ws();
        match self.peek() {
            Some(c) if c == expected => {
                self.pos += 1;
                Ok(())
            }
            _ => Err(self.error(&format!("expected `{expected}`"))),
        }
    }

    /// Read a run of characters until one of `stop` (or whitespace when
    /// `stop` is empty), trimmed. Used for enum members.
    fn read_token(&mut self, stop: &[char]) -> String {
        self.skip_ws();
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c.is_whitespace() || stop.contains(&c) {
                break;
            }
            self.pos += 1;
        }
        self.chars[start..self.pos].iter().collect()
    }

    fn read_ident(&mut self) -> Result<String, SchemaError> {
        self.skip_ws();
        let start = self.pos;
        match self.peek() {
            Some(c) if c.is_ascii_alphabetic() || c == '_' => {
                self.pos += 1;
            }
            _ => return Err(self.error("expected a field name")),
        }
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == '_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        Ok(self.chars[start..self.pos].iter().collect())
    }

    /// Read a keyword and confirm it is not a prefix of a longer identifier
    /// (`stringy` is not the `string` scalar).
    fn read_keyword(&mut self, keyword: &str) -> Result<bool, SchemaError> {
        self.skip_ws();
        let end = self.pos + keyword.chars().count();
        if end > self.chars.len() {
            return Ok(false);
        }
        let candidate: String = self.chars[self.pos..end].iter().collect();
        if candidate != keyword {
            return Ok(false);
        }
        // The next char must not continue an identifier.
        if let Some(c) = self.chars.get(end)
            && (c.is_ascii_alphanumeric() || *c == '_')
        {
            return Ok(false);
        }
        self.pos = end;
        Ok(true)
    }

    fn parse_expr(&mut self) -> Result<TypeExpr, SchemaError> {
        self.skip_ws();
        if self.read_keyword("string")? {
            return Ok(TypeExpr::Scalar(ScalarKind::String));
        }
        if self.read_keyword("number")? {
            return Ok(TypeExpr::Scalar(ScalarKind::Number));
        }
        if self.read_keyword("bool")? {
            return Ok(TypeExpr::Scalar(ScalarKind::Bool));
        }
        if self.read_keyword("enum")? {
            return self.parse_enum();
        }
        if self.read_keyword("list")? {
            return self.parse_list();
        }
        Err(self.error("expected `string`, `number`, `bool`, `enum(...)` or `list<{...}>`"))
    }

    fn parse_enum(&mut self) -> Result<TypeExpr, SchemaError> {
        self.expect('(')?;
        let mut members = Vec::new();
        loop {
            let member = self.read_token(&[',', ')']);
            if member.is_empty() {
                return Err(self.error("expected an enum member"));
            }
            members.push(member);
            self.skip_ws();
            match self.peek() {
                Some(',') => {
                    self.pos += 1;
                }
                Some(')') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err(self.error("expected `,` or `)` in enum")),
            }
        }
        Ok(TypeExpr::Enum(members))
    }

    fn parse_list(&mut self) -> Result<TypeExpr, SchemaError> {
        self.expect('<')?;
        self.expect('{')?;
        let mut fields = BTreeMap::new();
        loop {
            self.skip_ws();
            if self.peek() == Some('}') {
                self.pos += 1;
                break;
            }
            let name = self.read_ident()?;
            self.expect(':')?;
            let expr = self.parse_expr()?;
            if fields.insert(name.clone(), expr).is_some() {
                return Err(self.error(&format!("duplicate field `{name}`")));
            }
            self.skip_ws();
            match self.peek() {
                Some(',') => {
                    self.pos += 1;
                }
                Some('}') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err(self.error("expected `,` or `}` in list record")),
            }
        }
        if fields.is_empty() {
            return Err(self.error("`list<{...}>` needs at least one field"));
        }
        self.expect('>')?;
        Ok(TypeExpr::List(RecordShape { fields }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> TypeExpr {
        TypeExpr::parse(source).unwrap_or_else(|e| panic!("`{source}` should parse: {e}"))
    }

    #[test]
    fn parses_every_documented_form() {
        // Scalars.
        assert_eq!(parse("string"), TypeExpr::Scalar(ScalarKind::String));
        assert_eq!(parse("number"), TypeExpr::Scalar(ScalarKind::Number));
        assert_eq!(parse("bool"), TypeExpr::Scalar(ScalarKind::Bool));

        // Enum, with and without whitespace (fixture spelling included).
        assert_eq!(
            parse("enum(primary, secondary, ghost)"),
            TypeExpr::Enum(vec!["primary".into(), "secondary".into(), "ghost".into()])
        );
        assert_eq!(
            parse("enum(a,b)"),
            TypeExpr::Enum(vec!["a".into(), "b".into()])
        );

        // List of records (fixture spelling included).
        let TypeExpr::List(shape) = parse("list<{ label: string }>") else {
            panic!("expected a list expression");
        };
        assert_eq!(
            shape.fields.get("label"),
            Some(&TypeExpr::Scalar(ScalarKind::String))
        );
        let TypeExpr::List(shape) = parse("list<{label:string, count: number}>") else {
            panic!("expected a list expression");
        };
        assert_eq!(shape.fields.len(), 2);
        assert_eq!(
            shape.fields.get("count"),
            Some(&TypeExpr::Scalar(ScalarKind::Number))
        );

        // Field types recurse.
        let TypeExpr::List(shape) =
            parse("list<{ kind: enum(a, b), tags: list<{ name: string }> }>")
        else {
            panic!("expected a list expression");
        };
        assert_eq!(
            shape.fields.get("kind"),
            Some(&TypeExpr::Enum(vec!["a".into(), "b".into()]))
        );
        assert!(matches!(shape.fields.get("tags"), Some(TypeExpr::List(_))));
    }

    #[test]
    fn rejects_malformed_expressions() {
        for source in [
            "",
            "  ",
            "text",                                   // unknown scalar
            "stringy",                                // keyword prefix of a longer identifier
            "enum",                                   // missing parentheses
            "enum()",                                 // empty member list
            "enum(a,)",                               // trailing comma
            "enum(a",                                 // unclosed
            "enum(a) extra",                          // trailing characters
            "enum(a, b",                              // unclosed enum
            "list",                                   // missing shape
            "list<{}>",                               // empty record
            "list<{ label }",                         // missing colon and type
            "list<{ label: }",                        // missing field type
            "list<{ label: string",                   // unclosed
            "list<{ 1label: string }>",               // bad field name
            "list<{ label: string, label: number }>", // duplicate field
        ] {
            assert!(
                TypeExpr::parse(source).is_err(),
                "`{source}` should not parse"
            );
        }
        // Whitespace before the closing `>` is accepted.
        assert!(TypeExpr::parse("list<{ label: string } >").is_ok());
    }

    #[test]
    fn checker_accepts_matching_values() {
        let string = parse("string");
        assert!(string.check_value(&IrValue::Str("hello".into())).is_ok());
        let number = parse("number");
        assert!(number.check_value(&IrValue::Int(3)).is_ok());
        assert!(number.check_value(&IrValue::Float(1.5)).is_ok());
        let bool_ = parse("bool");
        assert!(bool_.check_value(&IrValue::Bool(true)).is_ok());

        let enum_ = parse("enum(primary, secondary, ghost)");
        assert!(enum_.check_value(&IrValue::Str("primary".into())).is_ok());

        let list = parse("list<{ label: string }>");
        let value = IrValue::List(vec![
            IrValue::Map(BTreeMap::from([(
                "label".into(),
                IrValue::Str("Name".into()),
            )])),
            IrValue::Map(BTreeMap::from([(
                "label".into(),
                IrValue::Str("Role".into()),
            )])),
        ]);
        assert!(list.check_value(&value).is_ok());
        assert!(list.check_value(&IrValue::List(vec![])).is_ok());
    }

    #[test]
    fn checker_skips_runtime_references() {
        // Ref-shaped strings are resolved at runtime; their type is unknown
        // at validation time, so every expression accepts them.
        for source in [
            "string",
            "number",
            "bool",
            "enum(a, b)",
            "list<{ label: string }>",
        ] {
            let expr = parse(source);
            for reference in [
                "@form.email",
                "@g.title",
                "@data.users",
                "$color.primary",
                "fn:pick",
            ] {
                assert!(
                    expr.check_value(&IrValue::Str(reference.into())).is_ok(),
                    "{source} should skip `{reference}`"
                );
            }
        }
    }

    #[test]
    fn checker_rejects_mismatches_with_clear_messages() {
        let string = parse("string");
        let err = string.check_value(&IrValue::Int(3)).unwrap_err();
        assert!(err.contains("expected string"), "got: {err}");

        let number = parse("number");
        assert!(number.check_value(&IrValue::Bool(true)).is_err());
        let bool_ = parse("bool");
        assert!(bool_.check_value(&IrValue::Str("yes".into())).is_err());

        let enum_ = parse("enum(primary, secondary, ghost)");
        let err = enum_
            .check_value(&IrValue::Str("danger".into()))
            .unwrap_err();
        assert!(
            err.contains("danger") && err.contains("primary"),
            "got: {err}"
        );
        assert!(enum_.check_value(&IrValue::Int(1)).is_err());

        let list = parse("list<{ label: string }>");
        // Not a list.
        assert!(list.check_value(&IrValue::Str("label".into())).is_err());
        // Item not a record.
        let err = list
            .check_value(&IrValue::List(vec![IrValue::Str("x".into())]))
            .unwrap_err();
        assert!(err.contains("item 0"), "got: {err}");
        // Missing declared field.
        let err = list
            .check_value(&IrValue::List(vec![IrValue::Map(BTreeMap::new())]))
            .unwrap_err();
        assert!(err.contains("missing field `label`"), "got: {err}");
        // Wrong field type.
        let err = list
            .check_value(&IrValue::List(vec![IrValue::Map(BTreeMap::from([(
                "label".into(),
                IrValue::Int(1),
            )]))]))
            .unwrap_err();
        assert!(err.contains("field `label`"), "got: {err}");
        // Undeclared field (closed record).
        let err = list
            .check_value(&IrValue::List(vec![IrValue::Map(BTreeMap::from([
                ("label".into(), IrValue::Str("Name".into())),
                ("extra".into(), IrValue::Int(1)),
            ]))]))
            .unwrap_err();
        assert!(err.contains("unknown field `extra`"), "got: {err}");
    }

    #[test]
    fn describe_round_trips_the_source_forms() {
        assert_eq!(parse("string").describe(), "string");
        assert_eq!(
            parse("enum(primary, secondary, ghost)").describe(),
            "enum(primary, secondary, ghost)"
        );
        assert_eq!(
            parse("list<{ label: string }>").describe(),
            "list<{ label: string }>"
        );
    }
}
