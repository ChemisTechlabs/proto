//! Typed theme documents (DTCG subset) and token resolution.
//!
//! A theme is a first-class [`Document`](crate::Document) kind —
//! `{"Theme": {...}}`, externally tagged like every other kind — replacing
//! the raw DTCG file convention (docs/ir-project.md §4). At ingest the file
//! name maps to the document's `(name, mode)`; the token content lives in
//! the typed structs below, so the generated schema covers it.
//!
//! Token content is a DTCG subset: **one level of groups**. Each group
//! carries an optional inherited `$type` and a `tokens` map of name -> leaf;
//! each leaf carries an optional `$type` override, a required `$value` held
//! as [`IrValue`] (scalar, composite map/list, or a DTCG alias string
//! `"{group.name}"`), and an optional `$description`. Nested groups,
//! `$extensions`, and `$root` are outside the subset. The DTCG flat group
//! (where `$type` sits next to the token keys) maps to this typed shape at
//! ingest: serde `flatten` is incompatible with the crate's
//! `deny_unknown_fields` convention, so the leaves live under the `tokens`
//! key while `$type` / `$value` / `$description` keep their DTCG spellings
//! via `serde(rename)`.
//!
//! [`ThemeSet`] indexes the loaded documents by `(name, mode)` and resolves
//! `$group.name` references through the mode cascade — an override mode wins
//! per token over the base document named by its `extends` — following alias
//! strings with cycle detection. This is pipeline step 6 (token resolution),
//! implemented once here so every consumer (canvas, exporters, validator)
//! shares one implementation (docs/ir-styles.md §2-§3).

use crate::document::ThemeRef;
use crate::values::{IrValue, SchemaVersion, TokenRef};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// A typed theme document: one mode of one theme (`{"Theme": {...}}`).
///
/// The base mode document carries `extends: None`; an override mode document
/// names its base theme in `extends`. A [`ThemeRef`] `{ name, mode }`
/// selects exactly one document — the one indexed by that pair; an unknown
/// name or mode is an error, never a silent fallback — which then cascades
/// per token over its `extends` base.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    /// IR dialect version; absent = inherits the project's `schema_version`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_version: Option<SchemaVersion>,
    /// Theme name (`brand`); shared by the base and every override mode.
    pub name: String,
    /// Mode name (`light`, `amoled`); required on every document. The base
    /// mode document is the one with `extends: None`.
    pub mode: String,
    /// Base theme name for an override mode; `None` on the base mode document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extends: Option<String>,
    /// Human-readable description of this theme document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Token content: one level of groups keyed by group name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<String, TokenGroup>,
}

/// One token group: an optional inherited `$type` plus the token leaves.
///
/// The DTCG flat group maps to this typed shape at ingest (see the module
/// docs): `$type` keeps its spelling via rename, the leaves live under
/// `tokens`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TokenGroup {
    /// DTCG `$type` inherited by every leaf without its own `$type`.
    #[serde(rename = "$type", default, skip_serializing_if = "Option::is_none")]
    pub type_: Option<String>,
    /// Token name -> leaf.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tokens: BTreeMap<String, TokenLeaf>,
}

/// One token leaf: optional `$type` override, required `$value`, optional
/// `$description`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TokenLeaf {
    /// Per-leaf `$type` override of the group's `$type`.
    #[serde(rename = "$type", default, skip_serializing_if = "Option::is_none")]
    pub type_: Option<String>,
    /// The token value: a scalar, a composite map/list, or a DTCG alias
    /// string (`"{group.name}"`, followed by [`ThemeSet::resolve_token`]).
    #[serde(rename = "$value")]
    pub value: IrValue,
    /// DTCG `$description`: optional human-readable description of the token.
    #[serde(
        rename = "$description",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub description: Option<String>,
}

/// Structured error of theme-set construction and token resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenError {
    /// Not a `$group.name` token ref: bad shape, or not exactly two segments
    /// (nested groups are outside the subset). Also raised for a malformed
    /// alias string; holds the offending reference.
    MalformedRef(String),
    /// No loaded document carries this theme name.
    UnknownTheme(String),
    /// The theme is loaded but has no document for this mode.
    UnknownMode { theme: String, mode: String },
    /// No document in the mode cascade carries this group.
    UnknownGroup {
        theme: String,
        mode: String,
        group: String,
    },
    /// The group exists in the cascade, but no document in it carries this
    /// token.
    UnknownToken {
        theme: String,
        mode: String,
        group: String,
        token: String,
    },
    /// A DTCG alias chain revisits a token; holds the repeated `group.token`
    /// path.
    AliasCycle(String),
    /// Two documents share the same `(name, mode)`.
    Duplicate { name: String, mode: String },
    /// Two base documents (`extends: None`) share a theme name.
    DuplicateBase(String),
    /// An override mode extends a theme with no loaded base document.
    MissingBase {
        theme: String,
        mode: String,
        extends: String,
    },
}

impl fmt::Display for TokenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TokenError::MalformedRef(r) => {
                write!(
                    f,
                    "malformed token reference `{r}` (expected `$group.name`)"
                )
            }
            TokenError::UnknownTheme(name) => write!(f, "unknown theme `{name}`"),
            TokenError::UnknownMode { theme, mode } => {
                write!(f, "theme `{theme}` has no mode `{mode}`")
            }
            TokenError::UnknownGroup { theme, mode, group } => write!(
                f,
                "theme `{theme}` mode `{mode}`: unknown token group `{group}`"
            ),
            TokenError::UnknownToken {
                theme,
                mode,
                group,
                token,
            } => write!(
                f,
                "theme `{theme}` mode `{mode}`: unknown token `{group}.{token}`"
            ),
            TokenError::AliasCycle(path) => write!(f, "token alias cycle at `{path}`"),
            TokenError::Duplicate { name, mode } => {
                write!(f, "duplicate theme document (`{name}`, `{mode}`)")
            }
            TokenError::DuplicateBase(name) => {
                write!(f, "theme `{name}` has more than one base document")
            }
            TokenError::MissingBase {
                theme,
                mode,
                extends,
            } => write!(
                f,
                "theme `{theme}` mode `{mode}` extends `{extends}`, which has no loaded base document"
            ),
        }
    }
}

impl std::error::Error for TokenError {}

/// The loaded theme documents of a workspace, indexed by `(name, mode)`.
///
/// Built once at load from every [`Theme`] document; consumers resolve token
/// references against it through [`ThemeSet::resolve_token`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ThemeSet {
    by_mode: BTreeMap<(String, String), Theme>,
    /// Theme name -> mode of its base document (the unique `extends: None`
    /// one). The constructor guarantees every theme name in `by_mode` has an
    /// entry here and every `extends` target resolves through it.
    bases: BTreeMap<String, String>,
}

impl ThemeSet {
    /// Index documents by `(name, mode)`.
    ///
    /// Rejects duplicate `(name, mode)` pairs, a second base document for
    /// the same theme name, and an `extends` target with no loaded base
    /// document.
    pub fn new(documents: &[Theme]) -> Result<Self, TokenError> {
        let mut by_mode = BTreeMap::new();
        let mut bases = BTreeMap::new();
        for doc in documents {
            let key = (doc.name.clone(), doc.mode.clone());
            if by_mode.insert(key, doc.clone()).is_some() {
                return Err(TokenError::Duplicate {
                    name: doc.name.clone(),
                    mode: doc.mode.clone(),
                });
            }
            if doc.extends.is_none() && bases.insert(doc.name.clone(), doc.mode.clone()).is_some() {
                return Err(TokenError::DuplicateBase(doc.name.clone()));
            }
        }
        for doc in by_mode.values() {
            if let Some(base) = &doc.extends
                && !bases.contains_key(base)
            {
                return Err(TokenError::MissingBase {
                    theme: doc.name.clone(),
                    mode: doc.mode.clone(),
                    extends: base.clone(),
                });
            }
        }
        Ok(ThemeSet { by_mode, bases })
    }

    /// The document a [`ThemeRef`] selects, before the per-token cascade.
    ///
    /// Unknown theme name vs unknown mode are distinct errors; a missing
    /// mode never falls back silently.
    pub fn document(&self, theme: &ThemeRef) -> Result<&Theme, TokenError> {
        self.by_mode
            .get(&(theme.name.clone(), theme.mode.clone()))
            .ok_or_else(|| {
                if self.bases.contains_key(&theme.name) {
                    TokenError::UnknownMode {
                        theme: theme.name.clone(),
                        mode: theme.mode.clone(),
                    }
                } else {
                    TokenError::UnknownTheme(theme.name.clone())
                }
            })
    }

    /// Resolve a `$group.name` token reference in the given theme mode.
    ///
    /// Cascade: the mode's own document wins per token; a token it does not
    /// carry falls back to the base document named by its `extends`
    /// (recursively). A leaf whose entire `$value` is a DTCG alias string
    /// (`"{group.name}"`) is followed through the same cascade and mode
    /// context, with cycle detection. Composite values are returned
    /// verbatim — aliases nested inside a composite are not expanded
    /// (subset limitation).
    pub fn resolve_token(&self, theme: &ThemeRef, reference: &str) -> Result<IrValue, TokenError> {
        let (group, token) = parse_ref(reference)?;
        self.resolve(theme, group, token, &mut Vec::new())
    }

    fn resolve(
        &self,
        theme: &ThemeRef,
        group: &str,
        token: &str,
        visiting: &mut Vec<String>,
    ) -> Result<IrValue, TokenError> {
        let path = format!("{group}.{token}");
        if visiting.contains(&path) {
            return Err(TokenError::AliasCycle(path));
        }
        visiting.push(path);
        let result = self
            .lookup(theme, group, token)
            .and_then(|leaf| match &leaf.value {
                IrValue::Str(s) if s.starts_with('{') && s.ends_with('}') => {
                    let inner = &s[1..s.len() - 1];
                    // Reuse the TokenRef shape rules for the alias inner path.
                    if !TokenRef::is_valid(&format!("${inner}")) {
                        return Err(TokenError::MalformedRef(s.clone()));
                    }
                    let Some((g, t)) = split_path(inner) else {
                        return Err(TokenError::MalformedRef(s.clone()));
                    };
                    self.resolve(theme, g, t, visiting)
                }
                value => Ok(value.clone()),
            });
        visiting.pop();
        result
    }

    /// Find a leaf through the mode cascade: the mode document first, then
    /// its `extends` base (recursively). Distinguishes an unknown group (no
    /// document in the chain carries it) from an unknown token.
    fn lookup(&self, theme: &ThemeRef, group: &str, token: &str) -> Result<&TokenLeaf, TokenError> {
        let mut current = self.document(theme)?;
        let mut group_seen = false;
        loop {
            if let Some(g) = current.groups.get(group) {
                group_seen = true;
                if let Some(leaf) = g.tokens.get(token) {
                    return Ok(leaf);
                }
            }
            let Some(base_name) = &current.extends else {
                break;
            };
            // The constructor guarantees both lookups succeed.
            let base_mode = &self.bases[base_name];
            current = &self.by_mode[&(base_name.clone(), base_mode.clone())];
        }
        let (theme, mode) = (theme.name.clone(), theme.mode.clone());
        Err(if group_seen {
            TokenError::UnknownToken {
                theme,
                mode,
                group: group.to_string(),
                token: token.to_string(),
            }
        } else {
            TokenError::UnknownGroup {
                theme,
                mode,
                group: group.to_string(),
            }
        })
    }
}

/// Split a `$group.name` reference into `(group, token)`, validating with
/// the [`TokenRef`] shape rules and the one-level-of-groups subset.
fn parse_ref(reference: &str) -> Result<(&str, &str), TokenError> {
    if !TokenRef::is_valid(reference) {
        return Err(TokenError::MalformedRef(reference.to_string()));
    }
    split_path(&reference[1..]).ok_or_else(|| TokenError::MalformedRef(reference.to_string()))
}

/// Split a bare `group.name` path (no prefix) into exactly two non-empty
/// segments.
fn split_path(path: &str) -> Option<(&str, &str)> {
    let (group, token) = path.split_once('.')?;
    if group.is_empty() || token.is_empty() || token.contains('.') {
        return None;
    }
    Some((group, token))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;

    fn example(path: &str) -> String {
        std::fs::read_to_string(format!("{}/examples/{}", env!("CARGO_MANIFEST_DIR"), path))
            .unwrap()
    }

    const BRAND_JSON: &str = r##"{"Theme":{"schema_version":"1.0.0","name":"brand","mode":"light","description":"Base tokens for theme 'brand'. Modes override via brand.<mode>.json (e.g. brand.amoled.json).","groups":{"color":{"$type":"color","tokens":{"surface":{"$value":"#ffffff"},"surface-raised":{"$value":"#fafafa"},"canvas":{"$value":"#f0f0f2"},"on-surface":{"$value":"#1a1a1a"},"primary":{"$value":"#4f46e5"},"primary-hover":{"$value":"#4338ca"},"primary-pressed":{"$value":"#3730a3"},"surface-hover":{"$value":"#f4f4f5"},"on-primary":{"$value":"#ffffff"},"divider":{"$value":"#e4e4e7"},"error":{"$value":"#dc2626"}}},"space":{"$type":"dimension","tokens":{"1":{"$value":"4px"},"2":{"$value":"8px"},"3":{"$value":"12px"},"4":{"$value":"16px"}}},"radius":{"$type":"dimension","tokens":{"md":{"$value":"8px"},"lg":{"$value":"12px"},"full":{"$value":"9999px"}}},"shadow":{"tokens":{"menu":{"$type":"shadow","$value":{"offsetX":"0px","offsetY":"8px","blur":"24px","spread":"0px","color":"#00000033"}}}},"border":{"tokens":{"subtle":{"$type":"border","$value":{"color":"#e4e4e7","width":"1px","style":"solid"}},"radio":{"$type":"border","$value":{"color":"#a1a1aa","width":"2px","style":"solid"}}}},"type":{"tokens":{"body":{"$type":"typography","$value":{"fontFamily":"Inter","fontSize":"14px","fontWeight":400,"lineHeight":"20px"}},"heading-3":{"$type":"typography","$value":{"fontFamily":"Inter","fontSize":"20px","fontWeight":600,"lineHeight":"28px"}}}},"text":{"$type":"dimension","tokens":{"lg":{"$value":"18px"}}},"size":{"$type":"dimension","tokens":{"4":{"$value":"16px"}}}}}}"##;
    const BRAND_AMOLED_JSON: &str = r##"{"Theme":{"schema_version":"1.0.0","name":"brand","mode":"amoled","extends":"brand","description":"Mode 'amoled': pure black surfaces. Cascade: brand.json (base) < this file.","groups":{"color":{"$type":"color","tokens":{"surface":{"$value":"#000000"},"surface-hover":{"$value":"#1a1a1a"},"surface-raised":{"$value":"#0a0a0a"},"canvas":{"$value":"#000000"},"on-surface":{"$value":"#fafafa"},"divider":{"$value":"#27272a"}}}}}}"##;

    fn theme_ref(name: &str, mode: &str) -> ThemeRef {
        ThemeRef {
            name: name.into(),
            mode: mode.into(),
        }
    }

    fn theme(json: &str) -> Theme {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn parses_the_theme_fixtures() {
        let doc = Document::from_json(BRAND_JSON).unwrap();
        let Document::Theme(base) = doc else {
            panic!("expected Theme");
        };
        assert_eq!(base.name, "brand");
        assert_eq!(base.mode, "light");
        assert_eq!(base.extends, None);
        assert_eq!(base.groups.len(), 8);
        let color = &base.groups["color"];
        assert_eq!(color.type_.as_deref(), Some("color"));
        assert_eq!(
            color.tokens["surface"].value,
            IrValue::Str("#ffffff".into())
        );
        // composite payloads parse as maps; the integer fontWeight stays an Int
        let shadow = &base.groups["shadow"].tokens["menu"];
        assert_eq!(shadow.type_.as_deref(), Some("shadow"));
        assert!(matches!(shadow.value, IrValue::Map(_)));
        let body = &base.groups["type"].tokens["body"];
        let IrValue::Map(m) = &body.value else {
            panic!("expected a composite map");
        };
        assert_eq!(m["fontWeight"], IrValue::Int(400));
        assert_eq!(m["fontFamily"], IrValue::Str("Inter".into()));

        let doc = Document::from_json(BRAND_AMOLED_JSON).unwrap();
        let Document::Theme(amoled) = doc else {
            panic!("expected Theme");
        };
        assert_eq!(amoled.name, "brand");
        assert_eq!(amoled.mode, "amoled");
        assert_eq!(amoled.extends.as_deref(), Some("brand"));
        assert_eq!(
            amoled.groups["color"].tokens["surface"].value,
            IrValue::Str("#000000".into())
        );
    }

    #[test]
    fn theme_documents_round_trip() {
        for (path, kind) in crate::EXAMPLE_DOCUMENTS {
            if *kind != "Theme" {
                continue;
            }
            let first = Document::from_json(&example(path)).unwrap();
            let second = Document::from_json(&first.to_json()).unwrap();
            assert_eq!(first, second, "{path} changed across round-trip");
        }
    }

    #[test]
    fn alias_shaped_value_parses_as_a_string() {
        let leaf: TokenLeaf = serde_json::from_str(
            r#"{ "$type": "color", "$value": "{color.primary}",
                 "$description": "Alias of the primary color." }"#,
        )
        .unwrap();
        assert_eq!(leaf.value, IrValue::Str("{color.primary}".into()));
        assert_eq!(leaf.type_.as_deref(), Some("color"));
        assert_eq!(
            leaf.description.as_deref(),
            Some("Alias of the primary color.")
        );
    }

    #[test]
    fn unknown_fields_are_rejected() {
        // Theme level.
        assert!(
            serde_json::from_str::<Theme>(
                r#"{ "schema_version": "1.0.0", "name": "brand", "mode": "light", "bogus": true }"#
            )
            .is_err()
        );
        // Group level.
        assert!(
            serde_json::from_str::<TokenGroup>(r#"{ "$type": "color", "tokens": {}, "bogus": 1 }"#)
                .is_err()
        );
        // Leaf level.
        assert!(
            serde_json::from_str::<TokenLeaf>(r##"{ "$value": "#ffffff", "bogus": 1 }"##).is_err()
        );
        // A leaf without $value is rejected.
        assert!(serde_json::from_str::<TokenLeaf>(r#"{ "$type": "color" }"#).is_err());
    }

    /// Base `light` + override `amoled`, with an alias chain, an alias that
    /// resolves in the mode context, a cycle pair, and a malformed alias.
    fn fixture_set() -> ThemeSet {
        let base = theme(
            r##"{
                "schema_version": "1.0.0", "name": "brand", "mode": "light",
                "groups": {
                    "color": { "$type": "color", "tokens": {
                        "surface":   { "$value": "#ffffff" },
                        "primary":   { "$value": "#4f46e5" },
                        "accent":    { "$value": "{color.primary}" },
                        "highlight": { "$value": "{color.accent}" },
                        "loop-a":    { "$value": "{color.loop-b}" },
                        "loop-b":    { "$value": "{color.loop-a}" },
                        "bad-alias": { "$value": "{color}" }
                    } },
                    "space": { "$type": "dimension", "tokens": {
                        "1": { "$value": "4px" }
                    } }
                }
            }"##,
        );
        let amoled = theme(
            r##"{
                "schema_version": "1.0.0", "name": "brand", "mode": "amoled",
                "extends": "brand",
                "groups": {
                    "color": { "$type": "color", "tokens": {
                        "surface": { "$value": "#000000" },
                        "raised":  { "$value": "{color.surface}" }
                    } }
                }
            }"##,
        );
        ThemeSet::new(&[base, amoled]).unwrap()
    }

    #[test]
    fn resolves_base_tokens() {
        let set = fixture_set();
        let light = theme_ref("brand", "light");
        assert_eq!(
            set.resolve_token(&light, "$color.surface").unwrap(),
            IrValue::Str("#ffffff".into())
        );
        assert_eq!(
            set.resolve_token(&light, "$space.1").unwrap(),
            IrValue::Str("4px".into())
        );
    }

    #[test]
    fn mode_override_wins_per_token_and_falls_back_to_the_base() {
        let set = fixture_set();
        let amoled = theme_ref("brand", "amoled");
        // Overridden in the mode document.
        assert_eq!(
            set.resolve_token(&amoled, "$color.surface").unwrap(),
            IrValue::Str("#000000".into())
        );
        // Not carried by the mode document: falls back to the base.
        assert_eq!(
            set.resolve_token(&amoled, "$color.primary").unwrap(),
            IrValue::Str("#4f46e5".into())
        );
        assert_eq!(
            set.resolve_token(&amoled, "$space.1").unwrap(),
            IrValue::Str("4px".into())
        );
        // An alias in the mode document resolves in the same mode context.
        assert_eq!(
            set.resolve_token(&amoled, "$color.raised").unwrap(),
            IrValue::Str("#000000".into())
        );
    }

    #[test]
    fn alias_chains_resolve() {
        let set = fixture_set();
        let light = theme_ref("brand", "light");
        assert_eq!(
            set.resolve_token(&light, "$color.accent").unwrap(),
            IrValue::Str("#4f46e5".into())
        );
        assert_eq!(
            set.resolve_token(&light, "$color.highlight").unwrap(),
            IrValue::Str("#4f46e5".into())
        );
    }

    #[test]
    fn alias_cycles_are_detected() {
        let set = fixture_set();
        let light = theme_ref("brand", "light");
        assert_eq!(
            set.resolve_token(&light, "$color.loop-a"),
            Err(TokenError::AliasCycle("color.loop-a".into()))
        );
    }

    #[test]
    fn resolution_errors_are_structured() {
        let set = fixture_set();
        let light = theme_ref("brand", "light");
        // Malformed refs: missing prefix, wrong segment count, bad alias.
        assert_eq!(
            set.resolve_token(&light, "color.surface"),
            Err(TokenError::MalformedRef("color.surface".into()))
        );
        assert_eq!(
            set.resolve_token(&light, "$color"),
            Err(TokenError::MalformedRef("$color".into()))
        );
        assert_eq!(
            set.resolve_token(&light, "$color.a.b"),
            Err(TokenError::MalformedRef("$color.a.b".into()))
        );
        assert_eq!(
            set.resolve_token(&light, "$color.bad-alias"),
            Err(TokenError::MalformedRef("{color}".into()))
        );
        // Unknown theme vs unknown mode.
        assert_eq!(
            set.resolve_token(&theme_ref("nope", "light"), "$color.surface"),
            Err(TokenError::UnknownTheme("nope".into()))
        );
        assert_eq!(
            set.resolve_token(&theme_ref("brand", "dark"), "$color.surface"),
            Err(TokenError::UnknownMode {
                theme: "brand".into(),
                mode: "dark".into()
            })
        );
        // Unknown group vs unknown token.
        assert_eq!(
            set.resolve_token(&light, "$bogus.x"),
            Err(TokenError::UnknownGroup {
                theme: "brand".into(),
                mode: "light".into(),
                group: "bogus".into()
            })
        );
        assert_eq!(
            set.resolve_token(&light, "$color.missing"),
            Err(TokenError::UnknownToken {
                theme: "brand".into(),
                mode: "light".into(),
                group: "color".into(),
                token: "missing".into()
            })
        );
        // A token only the override mode carries is unknown in the base mode.
        assert_eq!(
            set.resolve_token(&light, "$color.raised"),
            Err(TokenError::UnknownToken {
                theme: "brand".into(),
                mode: "light".into(),
                group: "color".into(),
                token: "raised".into()
            })
        );
    }

    #[test]
    fn duplicate_name_mode_is_rejected() {
        let base = theme(r#"{ "schema_version": "1.0.0", "name": "brand", "mode": "light" }"#);
        assert_eq!(
            ThemeSet::new(&[base.clone(), base]),
            Err(TokenError::Duplicate {
                name: "brand".into(),
                mode: "light".into()
            })
        );
    }

    #[test]
    fn constructor_rejects_double_bases_and_missing_extends_targets() {
        let light = theme(r#"{ "schema_version": "1.0.0", "name": "brand", "mode": "light" }"#);
        let default = theme(r#"{ "schema_version": "1.0.0", "name": "brand", "mode": "default" }"#);
        assert_eq!(
            ThemeSet::new(&[light, default]),
            Err(TokenError::DuplicateBase("brand".into()))
        );

        let orphan = theme(
            r#"{ "schema_version": "1.0.0", "name": "brand", "mode": "amoled",
                 "extends": "brand" }"#,
        );
        assert_eq!(
            ThemeSet::new(&[orphan]),
            Err(TokenError::MissingBase {
                theme: "brand".into(),
                mode: "amoled".into(),
                extends: "brand".into()
            })
        );
    }

    #[test]
    fn fixture_themes_resolve_through_the_cascade() {
        let doc = Document::from_json(BRAND_JSON).unwrap();
        let Document::Theme(base) = doc else {
            panic!("expected Theme");
        };
        let doc = Document::from_json(BRAND_AMOLED_JSON).unwrap();
        let Document::Theme(amoled) = doc else {
            panic!("expected Theme");
        };
        let set = ThemeSet::new(&[base, amoled]).unwrap();

        let light = theme_ref("brand", "light");
        let amoled = theme_ref("brand", "amoled");
        assert_eq!(
            set.resolve_token(&light, "$color.surface").unwrap(),
            IrValue::Str("#ffffff".into())
        );
        // The amoled mode overrides surface but not primary.
        assert_eq!(
            set.resolve_token(&amoled, "$color.surface").unwrap(),
            IrValue::Str("#000000".into())
        );
        assert_eq!(
            set.resolve_token(&amoled, "$color.primary").unwrap(),
            IrValue::Str("#4f46e5".into())
        );
        // A composite token falls back to the base whole.
        let IrValue::Map(shadow) = set.resolve_token(&amoled, "$shadow.menu").unwrap() else {
            panic!("expected a composite map");
        };
        assert_eq!(shadow["blur"], IrValue::Str("24px".into()));
    }

    /// The real catalog fixture pair — base `light` + override `dark` —
    /// loaded from disk, for end-to-end cascade proofs over the
    /// load-bearing fixtures (the amoled pair above is inline).
    fn catalog_set() -> ThemeSet {
        let doc =
            Document::from_json(&example("component_catalog_proto/catalog.theme.json")).unwrap();
        let Document::Theme(base) = doc else {
            panic!("expected Theme");
        };
        let doc = Document::from_json(&example("component_catalog_proto/catalog.dark.theme.json"))
            .unwrap();
        let Document::Theme(dark) = doc else {
            panic!("expected Theme");
        };
        ThemeSet::new(&[base, dark]).unwrap()
    }

    #[test]
    fn catalog_dark_document_carries_only_the_tokens_that_differ() {
        let doc = Document::from_json(&example("component_catalog_proto/catalog.dark.theme.json"))
            .unwrap();
        let Document::Theme(dark) = doc else {
            panic!("expected Theme");
        };
        let doc =
            Document::from_json(&example("component_catalog_proto/catalog.theme.json")).unwrap();
        let Document::Theme(base) = doc else {
            panic!("expected Theme");
        };

        // Override-mode shape: same theme name, mode `dark`, extends the base.
        assert_eq!(dark.name, "brand");
        assert_eq!(dark.mode, "dark");
        assert_eq!(dark.extends.as_deref(), Some("brand"));
        // Only the color-carrying groups; radius/space/text/type carry no
        // color and stay absent so they fall back through `extends`.
        assert_eq!(dark.groups.len(), 3);
        assert_eq!(dark.groups["color"].tokens.len(), 37);
        assert_eq!(dark.groups["border"].tokens.len(), 16);
        assert_eq!(dark.groups["gradient"].tokens.len(), 1);

        // Every carried color token differs from the base value (no
        // redundant carry), and every carried token name exists in the base.
        for (group_name, group) in &dark.groups {
            for (token_name, leaf) in &group.tokens {
                let base_leaf = &base.groups[group_name].tokens[token_name];
                assert_ne!(
                    leaf.value, base_leaf.value,
                    "{group_name}.{token_name} carries the base value"
                );
            }
        }
        // The one color token dark does NOT carry: $color.accent maps the
        // CSS literal `.avatar.c5` (#7a5af8), not a custom property, so the
        // dark palette never overrides it.
        assert!(!dark.groups["color"].tokens.contains_key("accent"));
        assert_eq!(
            base.groups["color"].tokens["accent"].value,
            IrValue::Str("#7a5af8".into())
        );
        // Spot-check the CSS dark palette values (styles.css dark block).
        let color = &dark.groups["color"].tokens;
        assert_eq!(color["bg"].value, IrValue::Str("#0f141b".into()));
        assert_eq!(color["surface"].value, IrValue::Str("#161d27".into()));
        assert_eq!(color["primary"].value, IrValue::Str("#5b8cff".into()));
        assert_eq!(color["on-accent"].value, IrValue::Str("#0f141b".into()));
        // --modal-overlay rgba(0,0,0,0.65) as #RRGGBBAA (0.65*255 rounded).
        assert_eq!(color["overlay"].value, IrValue::Str("#000000a6".into()));
        // .box.dark tracks --box-dark-bg/--box-dark-text, not --sidebar-bg.
        assert_eq!(color["inverse-bg"].value, IrValue::Str("#232f3e".into()));
        assert_eq!(color["inverse-text"].value, IrValue::Str("#e8edf3".into()));
    }

    #[test]
    fn catalog_dark_mode_wins_per_token_and_keeps_composite_shapes() {
        let set = catalog_set();
        let light = theme_ref("brand", "light");
        let dark = theme_ref("brand", "dark");

        // Scalar color tokens: the mode document wins.
        assert_eq!(
            set.resolve_token(&light, "$color.bg").unwrap(),
            IrValue::Str("#f4f6f9".into())
        );
        assert_eq!(
            set.resolve_token(&dark, "$color.bg").unwrap(),
            IrValue::Str("#0f141b".into())
        );
        assert_eq!(
            set.resolve_token(&dark, "$color.surface").unwrap(),
            IrValue::Str("#161d27".into())
        );
        assert_eq!(
            set.resolve_token(&dark, "$color.text").unwrap(),
            IrValue::Str("#dde4ec".into())
        );

        // Border composites embed literal colors: the dark document carries
        // the whole composite with ONLY the color swapped — width, style and
        // the per-side overrides are identical to the base.
        for token in [
            "subtle",
            "subtle-bottom",
            "subtle-top",
            "accent",
            "dotted-bottom",
        ] {
            let IrValue::Map(light_border) = set
                .resolve_token(&light, &format!("$border.{token}"))
                .unwrap()
            else {
                panic!("expected a composite map");
            };
            let IrValue::Map(dark_border) = set
                .resolve_token(&dark, &format!("$border.{token}"))
                .unwrap()
            else {
                panic!("expected a composite map");
            };
            assert_ne!(dark_border["color"], light_border["color"], "{token}");
            for key in ["width", "style", "sides"] {
                assert_eq!(
                    dark_border.get(key),
                    light_border.get(key),
                    "{token}: {key} must not change"
                );
            }
        }
        let IrValue::Map(dark_subtle) = set.resolve_token(&dark, "$border.subtle").unwrap() else {
            panic!("expected a composite map");
        };
        assert_eq!(dark_subtle["color"], IrValue::Str("#2a3542".into()));

        // The gradient carries both stops: start tracks --primary, end
        // tracks --card-media-end (#3d5a99); angle and positions unchanged.
        let IrValue::Map(light_gradient) =
            set.resolve_token(&light, "$gradient.card-media").unwrap()
        else {
            panic!("expected a composite map");
        };
        let IrValue::Map(dark_gradient) = set.resolve_token(&dark, "$gradient.card-media").unwrap()
        else {
            panic!("expected a composite map");
        };
        assert_eq!(dark_gradient["angle"], light_gradient["angle"]);
        let IrValue::List(light_stops) = &light_gradient["stops"] else {
            panic!("expected a stops list");
        };
        let IrValue::List(dark_stops) = &dark_gradient["stops"] else {
            panic!("expected a stops list");
        };
        assert_eq!(dark_stops.len(), 2);
        for (dark_stop, light_stop) in dark_stops.iter().zip(light_stops.iter()) {
            let IrValue::Map(dark_stop) = dark_stop else {
                panic!("expected a stop map");
            };
            let IrValue::Map(light_stop) = light_stop else {
                panic!("expected a stop map");
            };
            assert_eq!(dark_stop["position"], light_stop["position"]);
        }
        let IrValue::Map(first) = &dark_stops[0] else {
            panic!("expected a stop map");
        };
        let IrValue::Map(second) = &dark_stops[1] else {
            panic!("expected a stop map");
        };
        assert_eq!(first["color"], IrValue::Str("#5b8cff".into()));
        assert_eq!(second["color"], IrValue::Str("#3d5a99".into()));
    }

    #[test]
    fn catalog_dark_absent_tokens_fall_back_through_extends() {
        let set = catalog_set();
        let dark = theme_ref("brand", "dark");

        // $color.accent is absent from the dark document: falls back.
        assert_eq!(
            set.resolve_token(&dark, "$color.accent").unwrap(),
            IrValue::Str("#7a5af8".into())
        );
        // The dimension and typography groups carry no color: absent from
        // the dark document, they fall back whole (composites included).
        assert_eq!(
            set.resolve_token(&dark, "$space.4").unwrap(),
            IrValue::Str("16px".into())
        );
        assert_eq!(
            set.resolve_token(&dark, "$radius.md").unwrap(),
            IrValue::Str("8px".into())
        );
        assert_eq!(
            set.resolve_token(&dark, "$text.lg").unwrap(),
            IrValue::Str("15px".into())
        );
        let IrValue::Map(body) = set.resolve_token(&dark, "$type.body-sm").unwrap() else {
            panic!("expected a composite map");
        };
        assert_eq!(body["fontFamily"], IrValue::Str("Segoe UI".into()));
        assert_eq!(body["fontSize"], IrValue::Str("13px".into()));
        assert_eq!(body["fontWeight"], IrValue::Int(400));
    }

    #[test]
    fn catalog_unknown_mode_or_theme_is_an_error() {
        let set = catalog_set();
        // An unknown mode never falls back silently to the base mode.
        assert_eq!(
            set.resolve_token(&theme_ref("brand", "amoled"), "$color.bg"),
            Err(TokenError::UnknownMode {
                theme: "brand".into(),
                mode: "amoled".into()
            })
        );
        assert_eq!(
            set.resolve_token(&theme_ref("nope", "dark"), "$color.bg"),
            Err(TokenError::UnknownTheme("nope".into()))
        );
    }
}
