//! Validation pass over the typed structs: the document is accepted or
//! rejected as a whole (docs/ir-lifecycle.md §2).
//!
//! Covered here — pipeline steps 2, 3, 4, 7 and 8:
//!
//! 2. **Type resolution**: `type` is a primitive of the closed vocabulary or a
//!    registered component, resolved frame-local `components` > project
//!    `components_dir` > primitives. Unknown type = error; a component id equal
//!    to a primitive name = error (it would shadow the primitive); an id
//!    declared in two registry files = error; `_`-prefixed registry files are
//!    reserved system files and never scanned as user content.
//! 3. **Props**: checked against the resolved type's prop struct
//!    ([`crate::primitives`]) — unknown prop, wrong value kind, missing
//!    required.
//! 4. **Components**: every `@props.x` in a body declared in `props_schema`;
//!    instance props inside the schema (or placement geometry, see below);
//!    variation props inside the schema.
//! 7. **`states`** only on the 7 interactive primitives, state names valid for
//!    the type.
//! 8. **a11y** `label` present on interactive primitives; leaves reject
//!    non-empty `children`.
//!
//! Also checked because it is pure structure, no external input: binding
//! targets (`style.<key>`, a prop name, or one of the documented two-way
//! combinations), `repeat`/`visible`/`options` reference shape, `options` only
//! on `select`, viewport presets, semver shape of `schema_version`.
//!
//! **Instance geometry.** `class`, `style`, `states` and `bindings` of an
//! instance already merge onto the component root (docs/ir-components.md); the
//! same holds for placement geometry: layout/sizing/spacing props of a
//! component instance apply to the root when the root carries that prop. Every
//! other instance prop must be declared in `props_schema`. Without this rule
//! the two places that place a component in a layout (outer `margin`, an
//! explicit `width`/`height`) would have no expression at all.
//!
//! **Out of scope, deliberately not implemented in this pass:**
//!
//! - token refs (`$...`) are prefix-checked only, never resolved — that needs
//!   the DTCG token reader (pipeline step 6);
//! - event names are not checked against the Rhai host registry, and payload
//!   signatures against the primitive contract are not checked (step 5);
//! - version migration `v1 -> v2 -> ...` (docs/ir-lifecycle.md §3);
//! - SurrealDB ingest (task #3);
//! - node id uniqueness in a document: not part of steps 2/3/4/7/8 and known
//!   to be violated by `component-catalog-ir/catalog.ron`, which reuses ids
//!   across parents. Tracked separately, not enforced here;
//! - design-system `ref` resolution to a component is checked only when the
//!   entry names a component in scope; an unknown `ref` is left to the
//!   design-system page pass (docs/ir-project.md §7).

use crate::component::{Component, ComponentRegistry, Variation};
use crate::document::{Board, DesignSystem, Document, Frame, Project};
use crate::node::{Node, NodeType, SelectOptions};
use crate::primitives::{self, accepted_props, is_geometry_prop};
use crate::values::{EventRef, FnRef, IrValue, SchemaVersion, StateRef, TokenRef, Viewport};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// One validation failure: where it is and what is wrong.
///
/// `path` is the sequence of node ids from the root
/// (`["root", "main", "title"]`). Non-tree failures use the synthetic prefixes
/// documented on [`validate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrError {
    /// Node ids from the root, or a synthetic prefix (`components/<id>`, ...).
    pub path: Vec<String>,
    /// Human-readable reason, stable enough to assert in tests.
    pub message: String,
}

impl IrError {
    /// Build an error at `path`.
    pub fn new(path: &[String], message: impl Into<String>) -> Self {
        IrError {
            path: path.to_vec(),
            message: message.into(),
        }
    }
}

impl fmt::Display for IrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            write!(f, "[document]: {}", self.message)
        } else {
            write!(f, "{}: {}", self.path.join("/"), self.message)
        }
    }
}

impl std::error::Error for IrError {}

/// Project-level component namespace: the `components_dir` of `project.ron`,
/// scanned at import (docs/ir-project.md §6).
///
/// One registry file per `*.ron`; ids are short and un-namespaced, so the scan
/// owns the project-wide uniqueness and the reserved-file rule.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ProjectComponents {
    by_id: BTreeMap<String, Component>,
    origin: BTreeMap<String, String>,
}

impl ProjectComponents {
    /// Empty namespace.
    pub fn new() -> Self {
        ProjectComponents::default()
    }

    /// Number of components in the namespace.
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// True when no registry file contributed a component.
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// Look a component up by id.
    pub fn get(&self, id: &str) -> Option<&Component> {
        self.by_id.get(id)
    }

    /// File the component came from (`components/custom_button.ron`).
    pub fn origin_of(&self, id: &str) -> Option<&str> {
        self.origin.get(id).map(String::as_str)
    }

    /// Scan one registry file of `components_dir`.
    ///
    /// `path` is the file path as declared in the workspace; it decides the
    /// `_` reserved-file rule and appears in duplicate-id errors. Returns the
    /// errors of this file: an id equal to a primitive name, or an id already
    /// contributed by another file. Errors leave the namespace unchanged.
    pub fn add_file(
        &mut self,
        path: &str,
        registry: &ComponentRegistry,
    ) -> Result<(), Vec<IrError>> {
        let file_name = path.rsplit('/').next().unwrap_or(path);
        if file_name.starts_with('_') {
            // Reserved system file: never scanned as user content.
            return Ok(());
        }

        let mut errors = Vec::new();
        let mut accepted: Vec<(String, Component)> = Vec::new();

        for (id, component) in &registry.components {
            if NodeType::try_from(id.as_str()).is_ok() {
                errors.push(IrError::new(
                    &["components".into(), id.clone()],
                    format!("component id `{id}` collides with a primitive name"),
                ));
                continue;
            }
            if let Some(first) = self.origin.get(id) {
                errors.push(IrError::new(
                    &["components".into(), id.clone()],
                    format!("component id `{id}` is declared twice (`{first}` and `{path}`)"),
                ));
                continue;
            }
            accepted.push((id.clone(), component.clone()));
        }

        if !errors.is_empty() {
            return Err(errors);
        }
        for (id, component) in accepted {
            self.origin.insert(id.clone(), path.to_string());
            self.by_id.insert(id, component);
        }
        Ok(())
    }

    /// Scan every registry document of a workspace batch, in the given order.
    ///
    /// A `Document` that is not a [`Document::ComponentRegistry`] is ignored (a
    /// frame-local `components` map is not part of the project namespace).
    pub fn add_document(&mut self, path: &str, document: &Document) -> Result<(), Vec<IrError>> {
        match document {
            Document::ComponentRegistry(registry) => self.add_file(path, registry),
            _ => Ok(()),
        }
    }
}

/// Validate a document without a project component namespace.
///
/// Resolution then only sees the document's own components (a frame's local
/// `components`, a registry file's map) and the primitives.
///
/// # Error paths
///
/// | where | path |
/// |---|---|
/// | a node of a frame | `["root", .., "<node id>"]` |
/// | a node inside a component body | `["components", "<component id>", "self", ..]` |
/// | a variation | `["components", "<component id>", "variations", "<variation id>"]` |
/// | a design-system entry | `["components", "<entry index>"]` |
/// | a board placement | `["frames", "<placement id>"]` |
/// | the document envelope (`schema_version`, `viewport`, ...) | `[]` |
pub fn validate(document: &Document) -> Result<(), Vec<IrError>> {
    validate_in(document, &ProjectComponents::new())
}

/// Validate a document with the project `components_dir` namespace in scope
/// (resolution: local > project > primitives).
pub fn validate_in(document: &Document, project: &ProjectComponents) -> Result<(), Vec<IrError>> {
    let mut errors = Vec::new();
    match document {
        Document::Project(project_doc) => check_project(project_doc, &mut errors),
        Document::Board(board) => check_board(board, &mut errors),
        Document::Frame(frame) => check_frame(frame, project, &mut errors),
        Document::DesignSystem(ds) => check_design_system(ds, project, &mut errors),
        Document::ComponentRegistry(registry) => check_registry(registry, project, &mut errors),
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

// ---------------------------------------------------------------------------
// Resolution
// ---------------------------------------------------------------------------

/// What a `type` string resolved to.
#[derive(Debug, Clone, Copy)]
enum Target<'a> {
    Primitive(NodeType),
    Component(&'a Component),
}

/// Resolution scope: the document's own components, then the project namespace,
/// then the closed vocabulary.
struct Scope<'a> {
    local: &'a BTreeMap<String, Component>,
    project: &'a ProjectComponents,
}

impl<'a> Scope<'a> {
    fn resolve(&self, name: &str) -> Option<Target<'a>> {
        if let Some(component) = self.local.get(name) {
            return Some(Target::Component(component));
        }
        if let Some(component) = self.project.get(name) {
            return Some(Target::Component(component));
        }
        NodeType::try_from(name).ok().map(Target::Primitive)
    }

    /// Primitive contract a `type` ultimately carries: the primitive itself, or
    /// the primitive at the root of a (possibly nested) component.
    ///
    /// Returns the reason when the chain does not terminate on a primitive:
    /// unknown name or component cycle.
    fn contract(&self, name: &str) -> Result<NodeType, String> {
        let mut seen: Vec<String> = Vec::new();
        let mut current = name.to_string();
        loop {
            match self.resolve(&current) {
                Some(Target::Primitive(primitive)) => return Ok(primitive),
                Some(Target::Component(component)) => {
                    if seen.iter().any(|visited| visited == &current) {
                        seen.push(current);
                        return Err(format!("component cycle: {}", seen.join(" -> ")));
                    }
                    seen.push(current);
                    current = component.root.kind.clone();
                }
                None => {
                    return Err(format!(
                        "unknown node type `{current}`: not a primitive and not a registered component"
                    ));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Document checks
// ---------------------------------------------------------------------------

fn check_project(project: &Project, errors: &mut Vec<IrError>) {
    check_schema_version(&project.schema_version, &[], errors);
    if project.components_dir.trim().is_empty() {
        errors.push(IrError::new(
            &[],
            "`components_dir` must name the project component directory",
        ));
    }
    if project.boards.is_empty() {
        errors.push(IrError::new(
            &[],
            "`boards` must list at least one board document",
        ));
    }
    if project.meta.id.trim().is_empty() {
        errors.push(IrError::new(&[], "`meta.id` must not be empty"));
    }
}

fn check_board(board: &Board, errors: &mut Vec<IrError>) {
    check_schema_version(&board.schema_version, &[], errors);
    if let Some(layout) = &board.layout
        && layout != "absolute"
    {
        errors.push(IrError::new(
            &[],
            format!("board `layout` is `{layout}`, only `absolute` is supported"),
        ));
    }
    if let Some(background) = &board.background
        && !TokenRef::is_valid(background)
    {
        errors.push(IrError::new(
            &[],
            format!("board `background` must be a token ref (`$group.name`), found `{background}`"),
        ));
    }

    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for placement in &board.frames {
        let path = vec!["frames".to_string(), placement.id.clone()];
        if !seen.insert(placement.id.as_str()) {
            errors.push(IrError::new(&path, "placement id is repeated in the board"));
        }
        if placement.frame.trim().is_empty() {
            errors.push(IrError::new(&path, "placement needs a `frame` reference"));
        }
        if let Some(viewport) = &placement.viewport {
            check_viewport(viewport, &path, errors);
        }
    }
}

fn check_frame(frame: &Frame, project: &ProjectComponents, errors: &mut Vec<IrError>) {
    check_schema_version(&frame.schema_version, &[], errors);
    check_viewport(&frame.viewport, &[], errors);
    check_component_ids(&frame.components, errors);

    let scope = Scope {
        local: &frame.components,
        project,
    };

    for (id, component) in &frame.components {
        check_component_body(id, component, &scope, errors);
    }

    let mut walker = Walker {
        scope,
        schema: None,
        errors,
    };
    walker.walk_node(&frame.root, &mut Vec::new());
}

fn check_registry(
    registry: &ComponentRegistry,
    project: &ProjectComponents,
    errors: &mut Vec<IrError>,
) {
    check_schema_version(&registry.schema_version, &[], errors);
    check_component_ids(&registry.components, errors);

    let scope = Scope {
        local: &registry.components,
        project,
    };
    for (id, component) in &registry.components {
        check_component_body(id, component, &scope, errors);
    }
}

fn check_design_system(ds: &DesignSystem, project: &ProjectComponents, errors: &mut Vec<IrError>) {
    check_schema_version(&ds.schema_version, &[], errors);
    let empty = BTreeMap::new();
    let scope = Scope {
        local: &empty,
        project,
    };
    for (index, entry) in ds.components.iter().enumerate() {
        let path = vec!["components".to_string(), index.to_string()];
        // `ref` is resolved only when it names a component in scope; primitives
        // are declared by the design system page and unknown refs belong to the
        // page pass (docs/ir-project.md §7).
        let Some(Target::Component(component)) = scope.resolve(&entry.referenced) else {
            continue;
        };
        check_variations(
            &entry.variations,
            &component.props_schema,
            &entry.referenced,
            &path,
            errors,
        );
    }
}

fn check_component_ids(components: &BTreeMap<String, Component>, errors: &mut Vec<IrError>) {
    for id in components.keys() {
        if NodeType::try_from(id.as_str()).is_ok() {
            errors.push(IrError::new(
                &["components".to_string(), id.clone()],
                format!("component id `{id}` collides with a primitive name"),
            ));
        }
    }
}

fn check_component_body(
    id: &str,
    component: &Component,
    scope: &Scope<'_>,
    errors: &mut Vec<IrError>,
) {
    check_variations(
        &component.variations,
        &component.props_schema,
        id,
        &["components".to_string(), id.to_string()],
        errors,
    );

    let mut walker = Walker {
        scope: Scope {
            local: scope.local,
            project: scope.project,
        },
        schema: Some(&component.props_schema),
        errors,
    };

    walker.walk_node(
        &component.root,
        &mut vec!["components".to_string(), id.to_string()],
    );
}

fn check_variations(
    variations: &BTreeMap<String, Variation>,
    schema: &BTreeMap<String, String>,
    component_id: &str,
    prefix: &[String],
    errors: &mut Vec<IrError>,
) {
    for (variation_id, variation) in variations {
        let mut path = prefix.to_vec();
        path.push("variations".to_string());
        path.push(variation_id.clone());
        for name in variation.props.keys() {
            if !schema.contains_key(name) {
                errors.push(IrError::new(
                    &path,
                    format!(
                        "variation sets `{name}`, which is not declared in the props_schema of `{component_id}`"
                    ),
                ));
            }
        }
    }
}

fn check_schema_version(version: &SchemaVersion, path: &[String], errors: &mut Vec<IrError>) {
    if version.semver().is_none() {
        errors.push(IrError::new(
            path,
            format!(
                "`schema_version` must be semver (major.minor.patch), found `{}`",
                version.0
            ),
        ));
    }
}

fn check_viewport(viewport: &Viewport, path: &[String], errors: &mut Vec<IrError>) {
    const PRESETS: &[&str] = &["desktop", "laptop", "tablet", "mobile"];
    match viewport {
        Viewport::Preset { preset } if !PRESETS.contains(&preset.as_str()) => {
            errors.push(IrError::new(
                path,
                format!("unknown viewport preset `{preset}` (desktop, laptop, tablet, mobile)"),
            ));
        }
        Viewport::Size { width, height } if *width == 0 || *height == 0 => {
            errors.push(IrError::new(path, "viewport size must be non-zero"));
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Node walk
// ---------------------------------------------------------------------------

struct Walker<'a, 'e> {
    scope: Scope<'a>,
    /// Set while walking a component body: `@props.x` refs must be declared.
    schema: Option<&'a BTreeMap<String, String>>,
    errors: &'e mut Vec<IrError>,
}

impl<'a, 'e> Walker<'a, 'e> {
    fn error(&mut self, path: &[String], message: impl Into<String>) {
        self.errors.push(IrError::new(path, message));
    }

    fn walk_node(&mut self, node: &Node, path: &mut Vec<String>) {
        path.push(node.id.clone());

        if node.id.trim().is_empty() {
            self.error(path, "node id must not be empty");
        }

        match self.scope.resolve(&node.kind) {
            None => {
                let message = format!(
                    "unknown node type `{}`: not a primitive and not a registered component",
                    node.kind
                );
                self.error(path, message);
            }
            Some(Target::Primitive(primitive)) => {
                if self.schema.is_some() {
                    // Inside a component body the values are `@props.x` holes the
                    // instance fills, so only the prop names are checked here;
                    // value kinds and requiredness are deferred to the instance.
                    let accepted = accepted_props(primitive);
                    for name in node.props.keys() {
                        if !accepted.contains(&name.as_str()) {
                            self.error(
                                path,
                                format!(
                                    "props: unknown field `{name}` for `{}`",
                                    primitive.as_str()
                                ),
                            );
                        }
                    }
                } else if let Err(message) = primitives::check_props(primitive, &node.props) {
                    self.error(path, format!("props: {message}"));
                }
                self.check_contract(node, primitive, path);
                self.check_instance_only_fields(node, path, primitive);
                // Only interactive primitives owe a label (docs/ir-data-events.md §3).
                let requires_label = primitive.is_interactive();
                self.check_a11y(node, path, requires_label);
            }
            Some(Target::Component(component)) => {
                self.check_instance(node, component, path);
                match self.scope.contract(&node.kind) {
                    Ok(contract) => {
                        self.check_contract(node, contract, path);
                        self.check_instance_only_fields(node, path, contract);
                    }
                    Err(message) => self.error(path, message),
                }
                // The instance forwards a11y to the component root, which
                // carries the requirement (checked in its own body).
                self.check_a11y(node, path, false);
            }
        }

        self.check_refs(node, path);
        self.check_props_refs(node, path);
        self.check_options(node, path);

        for child in &node.children {
            self.walk_node(child, path);
        }

        path.pop();
    }

    /// Instance props: declared in `props_schema`, or placement geometry the
    /// component root itself accepts.
    fn check_instance(&mut self, node: &Node, component: &Component, path: &[String]) {
        let root_contract = self.scope.contract(&node.kind).ok();
        for name in node.props.keys() {
            if component.props_schema.contains_key(name) {
                continue;
            }
            let accepted_here = root_contract
                .map(|contract| {
                    is_geometry_prop(name) && accepted_props(contract).contains(&name.as_str())
                })
                .unwrap_or(false);
            if !accepted_here {
                let root = match root_contract {
                    Some(contract) => contract.as_str(),
                    None => "unknown",
                };
                self.error(
                    path,
                    format!(
                        "instance prop `{name}` is not declared in the props_schema of `{}` and is not placement geometry of its root `{root}`",
                        node.kind
                    ),
                );
            }
        }
    }

    /// Checks shared by a primitive and a component instance (through its root
    /// contract).
    fn check_contract(&mut self, node: &Node, contract: NodeType, path: &[String]) {
        if contract.is_leaf() && !node.children.is_empty() {
            self.error(
                path,
                format!(
                    "`{}` is a leaf and cannot have children (found {})",
                    contract.as_str(),
                    node.children.len()
                ),
            );
        }

        if !node.states.is_empty() {
            if !contract.is_interactive() {
                self.error(
                    path,
                    format!(
                        "`states` is only allowed on interactive primitives, `{}` is not one",
                        contract.as_str()
                    ),
                );
            } else {
                let valid = contract.state_names();
                for name in node.states.keys() {
                    if !valid.contains(&name.as_str()) {
                        self.error(
                            path,
                            format!(
                                "state `{name}` is not exposed by `{}` (valid: {})",
                                contract.as_str(),
                                valid.join(", ")
                            ),
                        );
                    }
                }
            }
        }

        self.check_bindings(node, contract, path);
    }

    fn check_bindings(&mut self, node: &Node, contract: NodeType, path: &[String]) {
        for (name, value) in &node.bindings {
            if !(StateRef::is_valid(value) || value.starts_with("@props.")) {
                self.error(
                    path,
                    format!("binding `{name}` must be a `@path` state ref, found `{value}`"),
                );
            }

            // A `style.<key>` binding is the data-driven style channel (repeat
            // aliases, data rows); the style vocabulary itself is not closed here.
            if name.starts_with("style.") {
                continue;
            }
            if contract.two_way_bindings().contains(&name.as_str()) {
                continue;
            }
            if accepted_props(contract).contains(&name.as_str()) {
                // One-way binding into a prop (state -> UI).
                continue;
            }
            if name == "value" || name == "checked" {
                self.error(
                    path,
                    format!(
                        "`{name}` is not a two-way binding of `{}` (two-way: {})",
                        contract.as_str(),
                        if contract.two_way_bindings().is_empty() {
                            "none".to_string()
                        } else {
                            contract.two_way_bindings().join(", ")
                        }
                    ),
                );
            } else {
                self.error(
                    path,
                    format!(
                        "unknown binding target `{name}`: not a `{}` prop, not `style.<key>`, not a two-way binding",
                        contract.as_str()
                    ),
                );
            }
        }
    }

    /// Fields that only make sense on one primitive (`options` of a `select`).
    fn check_instance_only_fields(&mut self, node: &Node, path: &[String], contract: NodeType) {
        if node.options.is_some() && contract != NodeType::Select {
            self.error(
                path,
                format!(
                    "`options` is a `select` field, `{}` does not take it",
                    contract.as_str()
                ),
            );
        }
    }

    fn check_a11y(&mut self, node: &Node, path: &[String], required: bool) {
        match &node.a11y {
            Some(a11y) if a11y.label.trim().is_empty() => {
                self.error(path, "`a11y.label` must not be empty");
            }
            None if required => {
                self.error(path, format!("`{}` requires `a11y.label`", node.kind));
            }
            _ => {}
        }
    }

    /// `visible`, `repeat`, `events` and binding values are references,
    /// never expressions.
    fn check_refs(&mut self, node: &Node, path: &[String]) {
        if let Some(visible) = &node.visible
            && !(StateRef::is_valid(visible) || FnRef::is_valid(visible))
        {
            self.error(
                path,
                format!("`visible` must be a `@path` state ref or `fn:name`, found `{visible}`"),
            );
        }

        for (name, value) in &node.events {
            if !EventRef::is_valid(value) {
                self.error(
                    path,
                    format!(
                        "event `{name}` must be a Rhai fn name or an `@events.x` hole, found `{value}`"
                    ),
                );
            }
        }

        if let Some(repeat) = &node.repeat {
            if !(StateRef::is_valid(&repeat.over) || repeat.over.starts_with("@props.")) {
                self.error(
                    path,
                    format!(
                        "`repeat.over` must be a `@path` data ref, found `{}`",
                        repeat.over
                    ),
                );
            }
            if repeat.alias.trim().is_empty() {
                self.error(path, "`repeat.as` must name the loop variable");
            }
        }

        if let Some(a11y) = &node.a11y
            && let Some(role) = &a11y.role
            && role.trim().is_empty()
        {
            self.error(path, "`a11y.role` must not be empty when present");
        }
    }

    /// Every `@props.x` inside a component body must be declared in the schema.
    fn check_props_refs(&mut self, node: &Node, path: &[String]) {
        let Some(schema) = self.schema else {
            return;
        };

        let mut refs = Vec::new();
        for value in node.props.values() {
            collect_props_refs(value, &mut refs);
        }
        for value in node.style.values() {
            collect_props_refs(value, &mut refs);
        }
        if let Some(a11y) = &node.a11y {
            collect_from_str(&a11y.label, &mut refs);
        }
        if let Some(visible) = &node.visible {
            collect_from_str(visible, &mut refs);
        }
        if let Some(repeat) = &node.repeat {
            collect_from_str(&repeat.over, &mut refs);
        }
        if let Some(options) = &node.options {
            match options {
                SelectOptions::Ref(source) => collect_from_str(source, &mut refs),
                SelectOptions::Inline { items } => {
                    for item in items {
                        collect_props_refs(&item.value, &mut refs);
                    }
                }
                SelectOptions::Mapped {
                    over,
                    items,
                    value,
                    label,
                    disabled,
                    ..
                } => {
                    for source in [over.as_ref(), Some(value), Some(label), disabled.as_ref()]
                        .into_iter()
                        .flatten()
                    {
                        collect_from_str(source, &mut refs);
                    }
                    if let Some(items) = items {
                        for item in items {
                            collect_props_refs(&item.value, &mut refs);
                        }
                    }
                    // Template nodes are walked separately; their own
                    // `@props.x` refs are collected by their visit.
                }
            }
        }

        for name in refs {
            if !schema.contains_key(&name) {
                self.error(
                    path,
                    format!("`@props.{name}` is not declared in props_schema"),
                );
            }
        }
    }

    fn check_options(&mut self, node: &Node, path: &mut Vec<String>) {
        let Some(options) = &node.options else {
            return;
        };

        match options {
            SelectOptions::Ref(source) => {
                if !(StateRef::is_valid(source) || source.starts_with("@props.")) {
                    self.error(
                        path,
                        format!("`options` must be a `@path` data ref, found `{source}`"),
                    );
                }
            }
            SelectOptions::Inline { items } => {
                if items.is_empty() {
                    self.error(path, "`options.items` must not be empty");
                }
            }
            SelectOptions::Mapped {
                over,
                items,
                alias,
                value,
                label,
                disabled,
                template,
            } => {
                if over.is_some() == items.is_some() {
                    self.error(path, "`options` needs exactly one of `over` or `items`");
                }
                if let Some(source) = over
                    && !(StateRef::is_valid(source) || source.starts_with("@props."))
                {
                    self.error(
                        path,
                        format!("`options.over` must be a `@path` data ref, found `{source}`"),
                    );
                }
                if alias.trim().is_empty() {
                    self.error(path, "`options.as` must name the loop variable");
                }
                for (field, mapping) in [
                    ("value", Some(value)),
                    ("label", Some(label)),
                    ("disabled", disabled.as_ref()),
                ] {
                    if let Some(mapping) = mapping
                        && !(StateRef::is_valid(mapping) || mapping.starts_with("@props."))
                    {
                        self.error(
                            path,
                            format!("`options.{field}` must be a `@path` ref, found `{mapping}`"),
                        );
                    }
                }

                if let Some(nodes) = template {
                    path.push("options.template".to_string());
                    for template_node in nodes {
                        if !template_node.events.is_empty() {
                            let mut node_path = path.clone();
                            node_path.push(template_node.id.clone());
                            self.error(
                                &node_path,
                                "`options.template` nodes cannot declare `events`",
                            );
                        }
                        if template_node.repeat.is_some() {
                            let mut node_path = path.clone();
                            node_path.push(template_node.id.clone());
                            self.error(
                                &node_path,
                                "`options.template` nodes cannot declare `repeat`",
                            );
                        }
                        self.walk_node(template_node, path);
                    }
                    path.pop();
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn collect_props_refs(value: &IrValue, out: &mut Vec<String>) {
    match value {
        IrValue::Str(text) => collect_from_str(text, out),
        IrValue::Map(entries) => {
            for nested in entries.values() {
                collect_props_refs(nested, out);
            }
        }
        IrValue::List(items) => {
            for nested in items {
                collect_props_refs(nested, out);
            }
        }
        _ => {}
    }
}

fn collect_from_str(text: &str, out: &mut Vec<String>) {
    if let Some(rest) = text.strip_prefix("@props.") {
        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if !name.is_empty() {
            out.push(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example(path: &str) -> String {
        std::fs::read_to_string(format!("{}/examples/{}", env!("CARGO_MANIFEST_DIR"), path))
            .unwrap()
    }

    fn parse(path: &str) -> Document {
        Document::from_ron(&example(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    /// The project namespace of `examples/full-project/components/`.
    fn full_project_components() -> ProjectComponents {
        let mut project = ProjectComponents::new();
        for file in ["custom_button.ron", "radio_option.ron"] {
            let doc = parse(&format!("full-project/components/{file}"));
            project
                .add_document(&format!("components/{file}"), &doc)
                .unwrap_or_else(|e| panic!("{file}: {e:?}"));
        }
        project
    }

    fn messages(errors: &[IrError]) -> Vec<String> {
        errors.iter().map(|e| e.message.clone()).collect()
    }

    fn assert_message(errors: &[IrError], needle: &str) {
        assert!(
            errors.iter().any(|e| e.message.contains(needle)),
            "no error containing {needle:?} in {:#?}",
            messages(errors)
        );
    }

    // -- positive: every example validates -------------------------------

    #[test]
    fn full_project_documents_validate() {
        let project = full_project_components();
        for file in [
            "full-project/project.ron",
            "full-project/boards/main.ron",
            "full-project/design_system.ron",
            "full-project/frames/login.ron",
            "full-project/frames/settings.ron",
            "full-project/frames/signup.ron",
            "full-project/components/custom_button.ron",
            "full-project/components/radio_option.ron",
        ] {
            let doc = parse(file);
            validate_in(&doc, &project).unwrap_or_else(|e| panic!("{file}: {e:#?}"));
        }
    }

    #[test]
    fn catalog_and_registry_examples_validate() {
        // Frame-local components resolve inside the frame itself.
        validate(&parse("component-catalog-ir/catalog.ron"))
            .unwrap_or_else(|e| panic!("catalog.ron: {e:#?}"));

        // The JSON storage twin carries the same document.
        let json = example("component-catalog-ir/catalog.json");
        let doc = Document::from_json(&json).unwrap();
        validate(&doc).unwrap_or_else(|e| panic!("catalog.json: {e:#?}"));
    }

    #[test]
    fn frame_without_the_project_registry_cannot_resolve_project_components() {
        // Resolution order is local > project > primitives: without the
        // project namespace `custom_button` is unknown.
        let errors = validate(&parse("full-project/frames/login.ron")).unwrap_err();
        assert_message(&errors, "unknown node type `custom_button`");
    }

    // -- step 2: type resolution ----------------------------------------

    fn frame_with_root(root_ron: &str) -> Document {
        let source = format!(
            r#"Frame(
                schema_version: "1.0.0",
                id: "probe",
                theme: ( name: "brand", mode: "light" ),
                viewport: ( preset: "desktop" ),
                root: {root_ron},
            )"#
        );
        Document::from_ron(&source).unwrap()
    }

    #[test]
    fn unknown_type_is_an_error_with_the_node_path() {
        let doc = frame_with_root(
            r#"( id: "root", type: "page", children: [ ( id: "nope", type: "date_picker" ) ] )"#,
        );
        let errors = validate(&doc).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:#?}");
        assert_eq!(errors[0].path, vec!["root", "nope"]);
        assert_message(&errors, "unknown node type `date_picker`");
    }

    #[test]
    fn component_id_equal_to_a_primitive_is_an_error() {
        let source = r#"ComponentRegistry(
            schema_version: "1.0.0",
            components: {
                "text": ( props_schema: {}, root: ( id: "self", type: "container" ) ),
            },
        )"#;
        let doc = Document::from_ron(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "collides with a primitive name");
    }

    #[test]
    fn duplicate_component_id_across_files_is_an_error() {
        let source = r#"ComponentRegistry(
            schema_version: "1.0.0",
            components: {
                "card": ( props_schema: {}, root: ( id: "self", type: "container" ) ),
            },
        )"#;
        let doc = Document::from_ron(source).unwrap();
        let mut project = ProjectComponents::new();
        project.add_document("components/a.ron", &doc).unwrap();
        let errors = project.add_document("components/b.ron", &doc).unwrap_err();
        assert_message(
            &errors,
            "declared twice (`components/a.ron` and `components/b.ron`)",
        );
        // The namespace kept the first declaration.
        assert_eq!(project.len(), 1);
        assert_eq!(project.origin_of("card"), Some("components/a.ron"));
    }

    #[test]
    fn reserved_files_are_never_scanned() {
        let source = r#"ComponentRegistry(
            schema_version: "1.0.0",
            components: {
                "internal_card": ( props_schema: {}, root: ( id: "self", type: "container" ) ),
            },
        )"#;
        let doc = Document::from_ron(source).unwrap();
        let mut project = ProjectComponents::new();
        // Two reserved files must not collide with each other.
        project
            .add_document("components/_internal.ron", &doc)
            .unwrap();
        project.add_document("components/_other.ron", &doc).unwrap();
        assert!(project.is_empty());
    }

    #[test]
    fn resolution_prefers_local_then_project() {
        let project_doc = r#"ComponentRegistry(
            schema_version: "1.0.0",
            components: {
                "badge": ( props_schema: { "label": "string" },
                           root: ( id: "self", type: "container" ) ),
            },
        )"#;
        let mut project = ProjectComponents::new();
        project
            .add_document(
                "components/badge.ron",
                &Document::from_ron(project_doc).unwrap(),
            )
            .unwrap();

        // The project component resolves from a frame...
        let with_project = frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "b", type: "badge", props: { "label": "New" } ),
               ] )"#,
        );
        validate_in(&with_project, &project).unwrap();

        // ... and a frame-local component of the same id wins over it.
        let local = r#"Frame(
            schema_version: "1.0.0",
            id: "probe",
            theme: ( name: "brand", mode: "light" ),
            viewport: ( preset: "desktop" ),
            components: {
                "badge": ( props_schema: { "tag": "string" },
                           root: ( id: "self", type: "container" ) ),
            },
            root: ( id: "root", type: "page", children: [
                        ( id: "b", type: "badge", props: { "tag": "New" } ),
                    ] ),
        )"#;
        let doc = Document::from_ron(local).unwrap();
        validate_in(&doc, &project).unwrap();
    }

    // -- step 3: props ---------------------------------------------------

    #[test]
    fn props_are_checked_against_the_type_struct() {
        let doc = frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "title", type: "text", props: { "contnet": "Typo" } ),
                    ( id: "city", type: "select", props: { "placeholder": 5 },
                      a11y: ( label: "City" ) ),
                    ( id: "img", type: "image", props: { "fit": "cover" } ),
               ] )"#,
        );
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "unknown field `contnet`");
        assert_message(&errors, "invalid type");
        assert_message(&errors, "missing field `src`");
        assert_eq!(
            errors
                .iter()
                .map(|e| e.path.last().unwrap().as_str())
                .collect::<Vec<_>>(),
            vec!["title", "city", "img"]
        );
    }

    #[test]
    fn leaf_geometry_is_accepted_but_box_layout_is_not() {
        // Sizing on a leaf: allowed by the model (documented gap).
        validate(&frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "s", type: "slider", props: { "width": ( mode: "fill" ), "max": 10 },
                      a11y: ( label: "Volume" ) ),
               ] )"#,
        ))
        .unwrap();

        // Layout/spacing on a leaf: rejected.
        let errors = validate(&frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "t", type: "text", props: { "content": "x", "padding": "$space.2" } ),
               ] )"#,
        ))
        .unwrap_err();
        assert_message(&errors, "unknown field `padding`");
    }

    // -- step 4: components ---------------------------------------------

    #[test]
    fn undeclared_props_hole_in_a_body_is_an_error() {
        let source = r#"ComponentRegistry(
            schema_version: "1.0.0",
            components: {
                "tag": (
                    props_schema: { "label": "string" },
                    root: ( id: "self", type: "container", children: [
                        ( id: "l", type: "text", props: { "content": "@props.lable" } ),
                    ] ),
                ),
            },
        )"#;
        let doc = Document::from_ron(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert!(
            errors.iter().any(|e| {
                e.path == vec!["components", "tag", "self", "l"]
                    && e.message.contains("`@props.lable` is not declared")
            }),
            "{errors:#?}"
        );
    }

    #[test]
    fn instance_props_must_be_in_the_schema_or_placement_geometry() {
        let source = r#"Frame(
            schema_version: "1.0.0",
            id: "probe",
            theme: ( name: "brand", mode: "light" ),
            viewport: ( preset: "desktop" ),
            components: {
                "tag": ( props_schema: { "label": "string" },
                         root: ( id: "self", type: "container" ) ),
            },
            root: ( id: "root", type: "page", children: [
                ( id: "ok", type: "tag", props: { "label": "a", "margin": "$space.1" } ),
                ( id: "bad", type: "tag", props: { "lable": "b" } ),
            ] ),
        )"#;
        let doc = Document::from_ron(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:#?}");
        assert_eq!(errors[0].path, vec!["root", "bad"]);
        assert_message(&errors, "instance prop `lable`");
    }

    #[test]
    fn variation_props_must_be_in_the_schema() {
        let source = r#"ComponentRegistry(
            schema_version: "1.0.0",
            components: {
                "tag": (
                    props_schema: { "label": "string" },
                    variations: {
                        "on": ( props: { "label": "a" } ),
                        "off": ( props: { "colour": "red" } ),
                    },
                    root: ( id: "self", type: "container" ),
                ),
            },
        )"#;
        let doc = Document::from_ron(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:#?}");
        assert_eq!(
            errors[0].path,
            vec!["components", "tag", "variations", "off"]
        );
        assert_message(&errors, "variation sets `colour`");
    }

    #[test]
    fn component_cycle_is_reported() {
        let source = r#"ComponentRegistry(
            schema_version: "1.0.0",
            components: {
                "a": ( props_schema: {},
                       root: ( id: "self", type: "b" ) ),
                "b": ( props_schema: {},
                       root: ( id: "self", type: "a" ) ),
            },
        )"#;
        let doc = Document::from_ron(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "component cycle: a -> b -> a");
    }

    // -- step 7: states --------------------------------------------------

    #[test]
    fn states_are_interactive_only_and_names_must_match_the_type() {
        let errors = validate(&frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "box", type: "container", states: { "hover": { "background": "$color.a" } } ),
                    ( id: "input", type: "text_input", states: { "pressed": { "background": "$color.a" } },
                      a11y: ( label: "Email" ) ),
               ] )"#,
        ))
        .unwrap_err();
        assert_message(
            &errors,
            "`states` is only allowed on interactive primitives",
        );
        assert_message(&errors, "state `pressed` is not exposed by `text_input`");
    }

    // -- step 8: a11y and leaves ----------------------------------------

    #[test]
    fn interactive_primitives_require_an_a11y_label() {
        let errors = validate(&frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "b", type: "button", props: { "label": "Save" } ),
                    ( id: "c", type: "checkbox", props: { "label": "News" },
                      a11y: ( label: " " ) ),
               ] )"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`button` requires `a11y.label`");
        assert_message(&errors, "`a11y.label` must not be empty");
    }

    #[test]
    fn leaves_reject_children() {
        let errors = validate(&frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "t", type: "text", props: { "content": "x" },
                      children: [ ( id: "inner", type: "text", props: { "content": "y" } ) ] ),
               ] )"#,
        ))
        .unwrap_err();
        assert_message(
            &errors,
            "`text` is a leaf and cannot have children (found 1)",
        );
    }

    // -- bindings, refs, options ----------------------------------------

    #[test]
    fn two_way_bindings_are_the_documented_combinations() {
        let source = r#"Frame(
            schema_version: "1.0.0",
            id: "probe",
            theme: ( name: "brand", mode: "light" ),
            viewport: ( preset: "desktop" ),
            state: { "form.email": ( type: "string", default: "" ) },
            root: ( id: "root", type: "page", children: [
                ( id: "e", type: "text_input", bindings: { "value": "@form.email" },
                  a11y: ( label: "Email" ) ),
            ] ),
        )"#;
        let doc = Document::from_ron(source).unwrap();
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));

        let errors = validate(&frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "b", type: "button", bindings: { "value": "@form.x" },
                      a11y: ( label: "Save" ) ),
                    ( id: "c", type: "container", bindings: { "colour": "@form.x" } ),
               ] )"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`value` is not a two-way binding of `button`");
        assert_message(&errors, "unknown binding target `colour`");
    }

    #[test]
    fn style_bindings_carry_data_driven_paint() {
        // The shape used by catalog.ron rows: data alias -> style entry.
        validate(&frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "row", type: "container",
                      bindings: { "style.background": "@r.bg", "style.color": "@r.fg" },
                      repeat: ( over: "@data.rows", as: "r" ) ),
               ] )"#,
        ))
        .unwrap_or_else(|e| panic!("{e:#?}"));

        let errors = validate(&frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "row", type: "container", bindings: { "value": "@form.x" },
                      repeat: ( over: "data.rows", as: "r" ), visible: "maybe" ),
               ] )"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`repeat.over` must be a `@path` data ref");
        assert_message(
            &errors,
            "`visible` must be a `@path` state ref or `fn:name`",
        );
    }

    #[test]
    fn options_belong_to_select_and_are_shape_checked() {
        let errors = validate(&frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "box", type: "container", options: ( items: [ ( value: "a", label: "A" ) ] ) ),
                    ( id: "empty", type: "select", options: ( items: [] ), a11y: ( label: "Pick" ) ),
                    ( id: "ref", type: "select", options: "plans", a11y: ( label: "Pick" ) ),
                    ( id: "both", type: "select", a11y: ( label: "Pick" ),
                      options: ( over: "@data.x", items: [ ( value: "a", label: "A" ) ],
                                 as: "c", value: "@c.code", label: "@c.name" ) ),
               ] )"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`options` is a `select` field");
        assert_message(&errors, "`options.items` must not be empty");
        assert_message(&errors, "`options` must be a `@path` data ref");
        assert_message(&errors, "`options` needs exactly one of `over` or `items`");
    }

    #[test]
    fn options_template_nodes_are_validated() {
        let errors = validate(&frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "sel", type: "select", a11y: ( label: "Country" ),
                      options: ( over: "@data.countries", as: "c",
                                 value: "@c.code", label: "@c.name",
                                 template: [
                                    ( id: "row", type: "text", props: { "content": "@c.name" },
                                      events: { "on_press": "x" } ),
                                 ] ) ),
               ] )"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`options.template` nodes cannot declare `events`");
    }

    // -- envelope checks -------------------------------------------------

    #[test]
    fn schema_version_and_viewport_presets_are_checked() {
        let source = r#"Frame(
            schema_version: "1.0",
            id: "probe",
            theme: ( name: "brand", mode: "light" ),
            viewport: ( preset: "watch" ),
            root: ( id: "root", type: "page" ),
        )"#;
        let doc = Document::from_ron(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "`schema_version` must be semver");
        assert_message(&errors, "unknown viewport preset `watch`");
    }

    #[test]
    fn board_placements_are_checked() {
        let source = r#"Board(
            schema_version: "1.0.0",
            meta: ( id: "main" ),
            parent: ( project: "app" ),
            layout: "flex",
            frames: [
                ( id: "one", frame: "frames/a.ron", position: ( x: 0, y: 0 ) ),
                ( id: "one", frame: "", position: ( x: 0, y: 0 ), viewport: ( preset: "tv" ) ),
            ],
        )"#;
        let doc = Document::from_ron(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "only `absolute` is supported");
        assert_message(&errors, "placement id is repeated");
        assert_message(&errors, "placement needs a `frame` reference");
        assert_message(&errors, "unknown viewport preset `tv`");
    }

    #[test]
    fn project_envelope_fields_are_checked() {
        let source = r#"Project(
            schema_version: "1.0.0",
            meta: ( id: "  ", name: "App", author: "a", created: "c", updated: "u" ),
            defaults: ( theme: "brand", mode: "light" ),
            boards: [],
            components_dir: "  ",
            assets_root: "assets",
        )"#;
        let doc = Document::from_ron(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(
            &errors,
            "`components_dir` must name the project component directory",
        );
        assert_message(&errors, "`boards` must list at least one board document");
        assert_message(&errors, "`meta.id` must not be empty");
    }

    #[test]
    fn zero_size_viewport_is_rejected() {
        let source = r#"Frame(
            schema_version: "1.0.0",
            id: "probe",
            theme: ( name: "brand", mode: "light" ),
            viewport: ( width: 0, height: 900 ),
            root: ( id: "root", type: "page" ),
        )"#;
        let doc = Document::from_ron(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "viewport size must be non-zero");
    }

    #[test]
    fn board_background_must_be_a_token_ref() {
        let source = r#"Board(
            schema_version: "1.0.0",
            meta: ( id: "main" ),
            parent: ( project: "app" ),
            background: "white",
            frames: [],
        )"#;
        let doc = Document::from_ron(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "board `background` must be a token ref");
    }

    #[test]
    fn node_envelope_shape_errors_carry_the_node_path() {
        let errors = validate(&frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "  ", type: "container",
                      repeat: ( over: "@data.rows", as: "  " ),
                      a11y: ( label: "Rows", role: "  " ) ),
               ] )"#,
        ))
        .unwrap_err();
        assert_message(&errors, "node id must not be empty");
        assert_message(&errors, "`repeat.as` must name the loop variable");
        assert_message(&errors, "`a11y.role` must not be empty when present");
    }

    #[test]
    fn event_values_are_fn_names_or_component_holes() {
        // Bare fn names and `@events.x` holes validate.
        validate(&frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "b", type: "button", props: { "label": "Save" },
                      a11y: ( label: "Save" ), events: { "on_press": "save_form" } ),
                    ( id: "c", type: "checkbox", props: { "label": "News" },
                      a11y: ( label: "News" ), events: { "on_change": "@events.on_change" } ),
               ] )"#,
        ))
        .unwrap();

        let errors = validate(&frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "b", type: "button", props: { "label": "Save" },
                      a11y: ( label: "Save" ), events: { "on_press": "fn:save_form" } ),
               ] )"#,
        ))
        .unwrap_err();
        assert_message(
            &errors,
            "event `on_press` must be a Rhai fn name or an `@events.x` hole",
        );
    }

    #[test]
    fn options_mappings_must_be_refs() {
        let errors = validate(&frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "sel", type: "select", a11y: ( label: "Pick" ),
                      options: ( over: "@data.x", as: "c", value: "c.code", label: "@c.name" ) ),
                    ( id: "sel2", type: "select", a11y: ( label: "Pick" ),
                      options: ( over: "@data.x", as: "  ", value: "@c.code", label: "@c.name" ) ),
               ] )"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`options.value` must be a `@path` ref");
        assert_message(&errors, "`options.as` must name the loop variable");
    }

    #[test]
    fn options_template_nodes_reject_repeat() {
        let errors = validate(&frame_with_root(
            r#"( id: "root", type: "page", children: [
                    ( id: "sel", type: "select", a11y: ( label: "Country" ),
                      options: ( over: "@data.countries", as: "c", value: "@c.code", label: "@c.name",
                                 template: [
                                    ( id: "row", type: "text", props: { "content": "@c.name" },
                                      repeat: ( over: "@data.x", as: "r" ) ),
                                 ] ) ),
               ] )"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`options.template` nodes cannot declare `repeat`");
    }

    #[test]
    fn error_display_uses_the_path() {
        let error = IrError::new(&["root".into(), "title".into()], "boom");
        assert_eq!(error.to_string(), "root/title: boom");
        assert_eq!(IrError::new(&[], "boom").to_string(), "[document]: boom");
    }
}
