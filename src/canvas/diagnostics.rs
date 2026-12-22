//! Structured render diagnostics for the wave-8 evaluation/presentation
//! foundation (`super::eval`, `super::presentation`).
//!
//! The IR is validated as a whole document at load; a partially valid IR
//! never renders (docs/ir-lifecycle.md §2). Render-time diagnostics are
//! therefore **defense in depth**, not a validation replacement: they cover
//! inputs that validation cannot see (unresolved runtime refs, `fn:` refs
//! that need the Rhai host, unsupported data sources, malformed composite
//! shapes) and they tell the Wave 9 renderer exactly which fallback to
//! paint. Every diagnostic carries a stable node path (slash-joined node
//! ids, repeat items keyed by their `repeat.key` value) and, when one
//! applies, the offending reference — never a panic and never a silent
//! arbitrary value.
//!
//! All diagnostics are render **warnings**: the load-time validator owns
//! Error severity. Ownership of each fallback is documented at the site
//! that produces the diagnostic (`super::eval`, `super::presentation`).

/// Kind of a render diagnostic. Stable, machine-checkable categories so
/// the Wave 9 renderer can switch on the fallback policy per kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticKind {
    /// An `@...` reference could not be resolved in the current scope.
    UnresolvedReference,
    /// A `fn:...` reference: Rhai is not executed by the static foundation.
    UnsupportedFunction,
    /// The frame declares `mock`/`api` data; only `inline` data is readable.
    UnsupportedDataSource,
    /// `@option.*` select-option template reference (Wave 12).
    UnsupportedOptionRef,
    /// `@events.x` component hole (events are not executed).
    UnsupportedEventsHole,
    /// `@props.x` hole outside a component instance expansion.
    MissingHoleContext,
    /// A component instance whose expansion would recurse into itself
    /// (the component is already on the expansion chain): identified
    /// placeholder, never a hang (Wave 11).
    ComponentCycle,
    /// A node class name not declared in the frame's `classes`.
    UnknownClass,
    /// A `$group.name` token ref the theme set cannot resolve.
    UnknownToken,
    /// A `style.<key>` binding name outside the closed style vocabulary
    /// (src/style.rs); the load-time validator accepts any `style.*` key,
    /// so the canvas identifies the unknown key here and leaves the
    /// previous cascade value in place.
    UnknownStyleKey,
    /// A token resolved to a value shape the style key does not accept.
    InvalidTokenValue,
    /// A color value that is neither a hex literal nor a resolvable token.
    InvalidColor,
    /// A dimension value that is not a finite `Npx` string or number.
    InvalidDimension,
    /// A numeric value that is invalid for its key: non-finite, the wrong
    /// shape (e.g. an `Npx` string for `opacity`), or outside the key's
    /// documented range (e.g. `opacity` outside 0.0..=1.0).
    InvalidNumber,
    /// A composite map missing a documented field or holding a bad one.
    InvalidComposite,
    /// A gradient `type` other than the documented `linear`.
    UnsupportedGradientType,
    /// `@`-based `visible` resolved to a non-boolean value.
    InvalidVisibility,
    /// `visible: "fn:..."`: an identified placeholder replaces the node.
    FnVisibilityPlaceholder,
    /// A repeat item does not carry the `repeat.key` field.
    MissingRepeatKey,
    /// A repeat key value is not a stable scalar.
    InvalidRepeatKey,
    /// Two repeat items share one domain key; the duplicate is skipped.
    DuplicateRepeatKey,
    /// A repeat `over` source did not resolve to a list.
    NonListRepeatSource,
    /// A binding target could not be read (unresolved ref or wrong type).
    InvalidBinding,
    /// A reference resolved, but the typed read of the value failed.
    TypeMismatch,
    /// A style value of the wrong shape for its key (bad enum literal).
    InvalidEnumValue,
    /// A node type with no renderer (an unknown component name; every
    /// primitive paints since the image step).
    UnsupportedNodeType,
    /// An `image.src` that does not resolve against the project's
    /// `assets_root`: an absolute path, a URL, a path escaping the root,
    /// an empty src, or no assets root available for the open project.
    /// Identified placeholder, never a fetch (issue #36).
    InvalidImageSrc,
    /// An `image.src` that resolves inside `assets_root` but names no
    /// readable file. Identified placeholder (issue #36).
    MissingImageAsset,
    /// An `image.src` whose file is not PNG/JPEG (the only formats this
    /// implementation paints). Identified placeholder (issue #36).
    UnsupportedImageFormat,
    /// An `image.src` whose bytes fail to decode as their format.
    /// Identified placeholder (issue #36).
    ImageDecodeFailed,
    /// An `image.crop` rect the renderer altered: clamped to the image
    /// bounds or ignored (empty/degenerate intersection). The image still
    /// paints — declared values are never altered silently (issue #36).
    InvalidImageCrop,
    /// A stack child `position.anchor` naming anything other than the
    /// stack node itself: identified and the default center anchor applies
    /// (the maintainer-approved Wave 9 policy; sibling anchoring is not
    /// implemented).
    UnsupportedStackAnchor,
    /// An `overlay` node declares the `anchor` prop (popover-style
    /// anchoring to a trigger node): anchoring is future work, so the
    /// overlay is identified and falls back to placement-relative
    /// covering (the static overlay paint, `frame_plan::plan_overlay`).
    UnsupportedOverlayAnchor,
    /// A stack child `position` prop outside a `layout: "stack"` parent
    /// (a validation Error; the renderer ignores it).
    MisplacedPosition,
    /// A grid child `span` the renderer cannot honor: outside a
    /// declaration-authoritative grid (an auto-fit grid resolves its column
    /// count at layout time), or a cell/row/column conflict the load-time
    /// validator could not see (a hole/ref span resolved at render time).
    /// Load validation rejects literal-span conflicts as hard errors; the
    /// renderer stays total, diagnoses here and auto-places the child.
    InvalidGridSpan,
    /// A `dotted` border: GPUI paints solid and dashed borders only; the
    /// border renders dashed.
    UnsupportedBorderStyle,
    /// A resolved `linear` gradient whose stop count or stop positions
    /// GPUI cannot represent (exactly two stops, positions 0..=1); the
    /// first stop color paints instead, without clamping declared values.
    UnsupportedGradientPaint,
    /// A layout prop with no meaning on the node's layout (`align`/
    /// `justify` on a `grid` container): identified instead of silently
    /// ignored; the normative grid documentation is unchanged.
    UnsupportedLayoutProp,
    /// An interactive primitive misses its required content: it declares
    /// neither children nor its convenience `label` prop (it paints the
    /// indicator/chrome only), or a required prop is absent entirely
    /// (radio `group`/`value` — it paints unchecked). The label-vs-
    /// children semantics are recorded at the planner, e.g.
    /// `frame_plan::plan_button`.
    MissingPrimitiveContent,
    /// DEFENSIVE totality guard of the custom canvas engine (the sole
    /// canvas content engine since the legacy Div emitter was removed):
    /// plan-to-canvas conversion is total — the only `None` conversion
    /// result is `NodePlan::Hidden`, which the planner filters out of
    /// child lists and the placement builder handles separately — so no
    /// real input produces this diagnostic. Kept so a future conversion
    /// change fails loudly (identified fallback plus this diagnostic)
    /// instead of panicking or silently dropping the placement.
    PrototypeUnsupported,
}

impl DiagnosticKind {
    /// Short stable name, for logs and tests.
    pub fn as_str(self) -> &'static str {
        match self {
            DiagnosticKind::UnresolvedReference => "unresolved-reference",
            DiagnosticKind::UnsupportedFunction => "unsupported-function",
            DiagnosticKind::UnsupportedDataSource => "unsupported-data-source",
            DiagnosticKind::UnsupportedOptionRef => "unsupported-option-ref",
            DiagnosticKind::UnsupportedEventsHole => "unsupported-events-hole",
            DiagnosticKind::MissingHoleContext => "missing-hole-context",
            DiagnosticKind::ComponentCycle => "component-cycle",
            DiagnosticKind::UnknownClass => "unknown-class",
            DiagnosticKind::UnknownToken => "unknown-token",
            DiagnosticKind::UnknownStyleKey => "unknown-style-key",
            DiagnosticKind::InvalidTokenValue => "invalid-token-value",
            DiagnosticKind::InvalidColor => "invalid-color",
            DiagnosticKind::InvalidDimension => "invalid-dimension",
            DiagnosticKind::InvalidNumber => "invalid-number",
            DiagnosticKind::InvalidComposite => "invalid-composite",
            DiagnosticKind::UnsupportedGradientType => "unsupported-gradient-type",
            DiagnosticKind::InvalidVisibility => "invalid-visibility",
            DiagnosticKind::FnVisibilityPlaceholder => "fn-visibility-placeholder",
            DiagnosticKind::MissingRepeatKey => "missing-repeat-key",
            DiagnosticKind::InvalidRepeatKey => "invalid-repeat-key",
            DiagnosticKind::DuplicateRepeatKey => "duplicate-repeat-key",
            DiagnosticKind::NonListRepeatSource => "non-list-repeat-source",
            DiagnosticKind::InvalidBinding => "invalid-binding",
            DiagnosticKind::TypeMismatch => "type-mismatch",
            DiagnosticKind::InvalidEnumValue => "invalid-enum-value",
            DiagnosticKind::UnsupportedNodeType => "unsupported-node-type",
            DiagnosticKind::InvalidImageSrc => "invalid-image-src",
            DiagnosticKind::MissingImageAsset => "missing-image-asset",
            DiagnosticKind::UnsupportedImageFormat => "unsupported-image-format",
            DiagnosticKind::ImageDecodeFailed => "image-decode-failed",
            DiagnosticKind::InvalidImageCrop => "invalid-image-crop",
            DiagnosticKind::UnsupportedStackAnchor => "unsupported-stack-anchor",
            DiagnosticKind::UnsupportedOverlayAnchor => "unsupported-overlay-anchor",
            DiagnosticKind::MisplacedPosition => "misplaced-position",
            DiagnosticKind::InvalidGridSpan => "invalid-grid-span",
            DiagnosticKind::UnsupportedBorderStyle => "unsupported-border-style",
            DiagnosticKind::UnsupportedGradientPaint => "unsupported-gradient-paint",
            DiagnosticKind::UnsupportedLayoutProp => "unsupported-layout-prop",
            DiagnosticKind::MissingPrimitiveContent => "missing-primitive-content",
            DiagnosticKind::PrototypeUnsupported => "unsupported-placement-root",
        }
    }
}

/// One render warning: where it happened, what was referenced, why it
/// fell back. Record-like: crate-visible fields, readers for consumers
/// that only inspect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderDiagnostic {
    /// Stable node path, e.g. `root/sidebar/nav-group/nav-link`.
    pub(crate) node_path: String,
    /// The offending reference/class/token when one applies.
    pub(crate) reference: Option<String>,
    /// Machine-checkable category.
    pub(crate) kind: DiagnosticKind,
    /// Human-readable reason, ready for a log line or an unresolved
    /// indicator tooltip.
    pub(crate) message: String,
}

impl RenderDiagnostic {
    /// Create a diagnostic.
    pub(crate) fn new(
        node_path: impl Into<String>,
        reference: Option<String>,
        kind: DiagnosticKind,
        message: impl Into<String>,
    ) -> Self {
        Self {
            node_path: node_path.into(),
            reference,
            kind,
            message: message.into(),
        }
    }

    /// Stable node path of the diagnostic.
    pub fn node_path(&self) -> &str {
        &self.node_path
    }

    /// The offending reference, when one applies.
    pub fn reference(&self) -> Option<&str> {
        self.reference.as_deref()
    }

    /// The diagnostic category.
    pub fn kind(&self) -> DiagnosticKind {
        self.kind
    }

    /// Human-readable reason.
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// Collector for the diagnostics of one evaluation/presentation pass.
///
/// Pure record: callers own the vec and read it after the pass. Wave 9
/// renders an identified placeholder or unresolved indicator per diagnostic
/// instead of crashing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RenderDiagnostics {
    items: Vec<RenderDiagnostic>,
}

impl RenderDiagnostics {
    /// Empty collector.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one diagnostic.
    pub fn push(&mut self, diagnostic: RenderDiagnostic) {
        self.items.push(diagnostic);
    }

    /// All recorded diagnostics, in record order.
    pub fn items(&self) -> &[RenderDiagnostic] {
        &self.items
    }

    /// Whether any diagnostic was recorded.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Count of recorded diagnostics.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Diagnostics of one kind.
    pub fn of_kind(&self, kind: DiagnosticKind) -> Vec<&RenderDiagnostic> {
        self.items.iter().filter(|d| d.kind == kind).collect()
    }

    /// Consume the collector into the underlying vec.
    pub fn into_vec(self) -> Vec<RenderDiagnostic> {
        self.items
    }
}

/// Join a child node id onto a parent path: `root` + `sidebar` ->
/// `root/sidebar`. Shared by the eval/presentation passes so every
/// diagnostic agrees on path spelling.
pub fn join_node_path(parent: &str, id: &str) -> String {
    if parent.is_empty() {
        id.to_string()
    } else {
        format!("{parent}/{id}")
    }
}

/// Path of one repeat item: the declaring node's path plus the typed,
/// escaped domain key in brackets, e.g. `root/list/item[int:3]` or
/// `root/list/item[str:abc]`. The key comes from `repeat.key`, never from
/// the list index, so paths stay stable across reordering.
///
/// Encoding ([`encode_repeat_key`]): `[<type>:<payload>]` with the type tag
/// `int`/`float`/`bool`/`str`, so `Int(1)` and `Str("1")` never collide.
/// String payloads escape `\`, `[`, `]` and `:` so distinct strings always
/// produce distinct paths.
pub fn join_repeat_path(parent: &str, key: &crate::IrValue) -> String {
    format!("{parent}[{}]", encode_repeat_key(key))
}

/// Typed, escaped encoding of a repeat domain key: `[type:payload]` without
/// the surrounding brackets (the caller adds them). Every scalar type is
/// distinguishable (`int:1` != `str:1` != `float:1` != `bool:true`), and
/// string payloads escape the separator and bracket characters so encoding
/// is injective. Composite keys are rejected before encoding
/// ([`super::eval_nodes::EvalContext::expand_repeat`]); the fallback keeps
/// the encoding total without panicking.
pub fn encode_repeat_key(key: &crate::IrValue) -> String {
    use crate::IrValue;
    match key {
        IrValue::Int(i) => format!("int:{i}"),
        IrValue::Float(f) => format!("float:{f}"),
        IrValue::Bool(b) => format!("bool:{b}"),
        IrValue::Str(s) => format!("str:{}", escape_key_payload(s)),
        other => format!("invalid:{other:?}"),
    }
}

/// Escape a string key payload: `\\` -> `\\\\`, `[` -> `\[`, `]` -> `\]`,
/// `:` -> `\:`. Escaping `\\` first keeps `\]` (escaped bracket) distinct
/// from a literal backslash followed by `]`.
fn escape_key_payload(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '[' => out.push_str("\\["),
            ']' => out.push_str("\\]"),
            ':' => out.push_str("\\:"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::IrValue;

    #[test]
    fn diagnostic_kind_names_are_stable_and_unique() {
        let kinds = [
            DiagnosticKind::UnresolvedReference,
            DiagnosticKind::UnsupportedFunction,
            DiagnosticKind::UnsupportedDataSource,
            DiagnosticKind::UnsupportedOptionRef,
            DiagnosticKind::UnsupportedEventsHole,
            DiagnosticKind::MissingHoleContext,
            DiagnosticKind::ComponentCycle,
            DiagnosticKind::UnknownClass,
            DiagnosticKind::UnknownToken,
            DiagnosticKind::UnknownStyleKey,
            DiagnosticKind::InvalidTokenValue,
            DiagnosticKind::InvalidColor,
            DiagnosticKind::InvalidDimension,
            DiagnosticKind::InvalidNumber,
            DiagnosticKind::InvalidComposite,
            DiagnosticKind::UnsupportedGradientType,
            DiagnosticKind::InvalidVisibility,
            DiagnosticKind::FnVisibilityPlaceholder,
            DiagnosticKind::MissingRepeatKey,
            DiagnosticKind::InvalidRepeatKey,
            DiagnosticKind::DuplicateRepeatKey,
            DiagnosticKind::NonListRepeatSource,
            DiagnosticKind::InvalidBinding,
            DiagnosticKind::TypeMismatch,
            DiagnosticKind::InvalidEnumValue,
            DiagnosticKind::UnsupportedNodeType,
            DiagnosticKind::UnsupportedStackAnchor,
            DiagnosticKind::UnsupportedOverlayAnchor,
            DiagnosticKind::MisplacedPosition,
            DiagnosticKind::UnsupportedBorderStyle,
            DiagnosticKind::UnsupportedGradientPaint,
            DiagnosticKind::PrototypeUnsupported,
            DiagnosticKind::InvalidImageSrc,
            DiagnosticKind::MissingImageAsset,
            DiagnosticKind::UnsupportedImageFormat,
            DiagnosticKind::ImageDecodeFailed,
            DiagnosticKind::InvalidImageCrop,
        ];
        let mut names: Vec<&str> = kinds.iter().map(|k| k.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(names.len(), sorted.len(), "kind names must be unique");
        names.sort_unstable();
        assert_eq!(names, sorted);
    }

    #[test]
    fn diagnostic_carries_path_reference_kind_and_message() {
        let d = RenderDiagnostic::new(
            "root/list/item",
            Some("@row.missing".to_string()),
            DiagnosticKind::UnresolvedReference,
            "cannot resolve `@row.missing`",
        );
        assert_eq!(d.node_path(), "root/list/item");
        assert_eq!(d.reference(), Some("@row.missing"));
        assert_eq!(d.kind(), DiagnosticKind::UnresolvedReference);
        assert_eq!(d.message(), "cannot resolve `@row.missing`");

        let no_ref = RenderDiagnostic::new(
            "root",
            None,
            DiagnosticKind::UnknownClass,
            "unknown class `card`",
        );
        assert_eq!(no_ref.reference(), None);
    }

    #[test]
    fn collector_records_in_order_and_filters_by_kind() {
        let mut diags = RenderDiagnostics::new();
        assert!(diags.is_empty());
        diags.push(RenderDiagnostic::new(
            "root/a",
            None,
            DiagnosticKind::UnknownClass,
            "unknown class `x`",
        ));
        diags.push(RenderDiagnostic::new(
            "root/b",
            Some("$color.nope".to_string()),
            DiagnosticKind::UnknownToken,
            "unknown token",
        ));
        assert_eq!(diags.len(), 2);
        assert!(!diags.is_empty());
        assert_eq!(diags.items()[0].node_path(), "root/a");
        assert_eq!(diags.items()[1].node_path(), "root/b");
        let unknown = diags.of_kind(DiagnosticKind::UnknownToken);
        assert_eq!(unknown.len(), 1);
        assert_eq!(unknown[0].node_path(), "root/b");
        assert!(diags.of_kind(DiagnosticKind::InvalidColor).is_empty());
        let vec = diags.into_vec();
        assert_eq!(vec.len(), 2);
    }

    #[test]
    fn node_paths_join_and_repeat_paths_use_the_domain_key() {
        assert_eq!(join_node_path("", "root"), "root");
        assert_eq!(join_node_path("root", "sidebar"), "root/sidebar");
        assert_eq!(
            join_repeat_path("root/list/item", &IrValue::Int(3)),
            "root/list/item[int:3]"
        );
        assert_eq!(
            join_repeat_path("root/list/item", &IrValue::Str("abc".into())),
            "root/list/item[str:abc]"
        );
        assert_eq!(
            join_repeat_path("root/list/item", &IrValue::Bool(false)),
            "root/list/item[bool:false]"
        );
        assert_eq!(
            join_repeat_path("root/list/item", &IrValue::Float(2.5)),
            "root/list/item[float:2.5]"
        );
    }

    #[test]
    fn repeat_key_encoding_distinguishes_every_scalar_type() {
        // Same payload, different types: never collide.
        let int = encode_repeat_key(&IrValue::Int(1));
        let float = encode_repeat_key(&IrValue::Float(1.0));
        let string = encode_repeat_key(&IrValue::Str("1".into()));
        let bool_key = encode_repeat_key(&IrValue::Bool(true));
        assert_eq!(int, "int:1");
        assert_eq!(float, "float:1");
        assert_eq!(string, "str:1");
        assert_eq!(bool_key, "bool:true");
        let all = [int, float, string, bool_key];
        for (i, a) in all.iter().enumerate() {
            for b in all.iter().skip(i + 1) {
                assert_ne!(a, b, "key encodings must be unique per type");
            }
        }
        // Paths inherit the distinction.
        assert_ne!(
            join_repeat_path("p", &IrValue::Int(1)),
            join_repeat_path("p", &IrValue::Str("1".into()))
        );
    }

    #[test]
    fn repeat_key_encoding_escapes_brackets_separators_and_backslashes() {
        // Brackets and the separator are escaped, so the path cannot be
        // misparsed and distinct strings stay distinct.
        assert_eq!(
            encode_repeat_key(&IrValue::Str("a[b]".into())),
            "str:a\\[b\\]"
        );
        assert_eq!(encode_repeat_key(&IrValue::Str("a:b".into())), "str:a\\:b");
        assert_eq!(
            encode_repeat_key(&IrValue::Str("a\\b".into())),
            "str:a\\\\b"
        );
        // A literal backslash-bracket sequence is distinct from an escaped
        // bracket: escaping is injective.
        assert_ne!(
            encode_repeat_key(&IrValue::Str("a]b".into())),
            encode_repeat_key(&IrValue::Str("a\\]b".into()))
        );
        assert_eq!(
            join_repeat_path("p/item", &IrValue::Str("x[y]:z\\w".into())),
            "p/item[str:x\\[y\\]\\:z\\\\w]"
        );
        // Plain strings pass through unchanged.
        assert_eq!(
            encode_repeat_key(&IrValue::Str("abc-123".into())),
            "str:abc-123"
        );
    }
}
