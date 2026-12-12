//! `.mscn` scene files (`docs/mscn.md`): parsing into a [`SceneDesc`] (pure data, no
//! registry needed) and the canonical writer.

use murka_i18n::t;
use std::collections::HashSet;

use murka_lang::ast::MAX_NESTING;
use murka_lang::token::TokenKind;
use murka_lang::{Diagnostic, SourceId, Span};

use super::syntax::{
    Cursor, PResult, Pos, inline, name_or_quoted, quote, write_assignment, write_indent,
    write_value,
};
use crate::classdb::{ClassKind, ClassRegistry};
use crate::value::DataValue;
use crate::vfs::ResPath;

/// The format version this engine writes and the newest it reads.
pub const MSCN_VERSION: u32 = 1;

/// A parsed scene file.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneDesc {
    /// The version in the file's header.
    pub version: u32,
    pub resources: Vec<ResourceDecl>,
    pub root: NodeDesc,
}

/// `resource name = value`.
#[derive(Clone, Debug, PartialEq)]
pub struct ResourceDecl {
    pub name: String,
    pub value: DataValue,
    pub pos: Pos,
}

/// Where a node block comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum NodeSource {
    /// `node Name: Type`.
    Type(String),
    /// `instance Name: res("scene.mscn")`.
    Instance(ResPath),
}

/// A `node` or `instance` block.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeDesc {
    pub name: String,
    pub source: NodeSource,
    /// Engine properties; for instances, overrides on the instanced root.
    pub properties: Vec<PropertyDesc>,
    /// `script = res(...)` (node blocks only).
    pub script: Option<ResPath>,
    /// `class = "Name"` (node blocks only, needs `script`).
    pub class: Option<String>,
    /// The `fields ... end` block.
    pub fields: Vec<PropertyDesc>,
    /// `override "path" ... end` blocks (instance blocks only).
    pub overrides: Vec<OverrideDesc>,
    pub children: Vec<NodeDesc>,
    pub pos: Pos,
}

impl NodeDesc {
    /// A node block without properties or children.
    pub fn new(name: impl Into<String>, type_name: impl Into<String>) -> Self {
        NodeDesc {
            name: name.into(),
            source: NodeSource::Type(type_name.into()),
            properties: Vec::new(),
            script: None,
            class: None,
            fields: Vec::new(),
            overrides: Vec::new(),
            children: Vec::new(),
            pos: Pos::default(),
        }
    }

    /// Adds a property (builder style, for tests and the editor).
    pub fn with(mut self, name: &str, value: DataValue) -> Self {
        self.properties.push(PropertyDesc::new(name, value));
        self
    }

    pub fn child(mut self, child: NodeDesc) -> Self {
        self.children.push(child);
        self
    }

    fn has_nested_blocks(&self) -> bool {
        !self.children.is_empty() || !self.overrides.is_empty()
    }
}

/// `name = value` (properties and script fields).
#[derive(Clone, Debug, PartialEq)]
pub struct PropertyDesc {
    /// Parts are dotted: `texture.scale`.
    pub name: String,
    pub value: DataValue,
    pub pos: Pos,
}

impl PropertyDesc {
    pub fn new(name: impl Into<String>, value: DataValue) -> Self {
        PropertyDesc {
            name: name.into(),
            value,
            pos: Pos::default(),
        }
    }
}

/// `override "relative/path" ... end` inside an instance block.
#[derive(Clone, Debug, PartialEq)]
pub struct OverrideDesc {
    pub path: String,
    pub properties: Vec<PropertyDesc>,
    pub fields: Vec<PropertyDesc>,
    pub pos: Pos,
}

/// Why a node name is invalid (`docs/mscn.md` §3.1), or `None` if it is fine.
pub fn node_name_error(name: &str) -> Option<String> {
    if name.is_empty() {
        Some(t!(SceneNodeNameEmpty))
    } else if name.contains(['/', ':', '"', '$']) {
        Some(t!(SceneNodeNameBadChars))
    } else if name.chars().any(char::is_control) {
        Some(t!(SceneNodeNameControlChars))
    } else {
        None
    }
}

/// Parses a scene file. Errors carry `line:col` positions in `source`.
pub fn parse_scene(source: SourceId, text: &str) -> Result<SceneDesc, Vec<Diagnostic>> {
    let cursor = Cursor::new(source, text)?;
    let mut p = SceneParser {
        c: cursor,
        locals: Vec::new(),
        errors: Vec::new(),
    };
    match p.scene() {
        Ok(desc) if p.errors.is_empty() => Ok(desc),
        Ok(_) => Err(p.errors),
        Err(fatal) => {
            p.errors.push(fatal);
            p.errors.sort_by_key(|d| (d.loc.line, d.loc.col));
            Err(p.errors)
        }
    }
}

/// Reads `<word> <version>` at the start of a data file.
pub(crate) fn header(c: &mut Cursor, word: &str, max_version: u32) -> PResult<u32> {
    if !c.is_ident(word) {
        return Err(c.error(
            c.span(),
            t!(SceneHeaderMissing, word = word, max = max_version),
        ));
    }
    c.bump();
    let span = c.span();
    let TokenKind::Int(version) = *c.peek() else {
        return Err(c.expected(&t!(SceneExpectFormatVersion)));
    };
    c.bump();
    if version == 0 {
        return Err(c.error(span, t!(SceneHeaderVersionZero)));
    }
    if version > u64::from(max_version) {
        return Err(c.error(
            span,
            t!(SceneHeaderTooNew, version = version, max = max_version),
        ));
    }
    c.expect_line_end()?;
    // `version <= max_version`, a `u32`.
    Ok(version as u32)
}

/// What a duplicate-name message calls the duplicated thing.
#[derive(Clone, Copy)]
enum Kind {
    Property,
    Field,
}

struct SceneParser {
    c: Cursor,
    locals: Vec<String>,
    /// Non-fatal errors (duplicates, bad names); parsing continues after them.
    errors: Vec<Diagnostic>,
}

impl SceneParser {
    fn error(&mut self, span: Span, message: impl Into<String>) {
        let d = self.c.error(span, message);
        self.errors.push(d);
    }

    fn scene(&mut self) -> PResult<SceneDesc> {
        let version = header(&mut self.c, "mscn", MSCN_VERSION)?;
        let mut resources: Vec<ResourceDecl> = Vec::new();
        // Duplicate checks use sets: a hostile file with many entries must not cost O(n²).
        let mut seen: HashSet<String> = HashSet::new();
        while self.c.is_ident("resource") && matches!(self.c.peek_at(1), TokenKind::Ident(_)) {
            self.c.bump();
            let (name, span) = self.c.expect_ident(&t!(SceneExpectResourceName))?;
            self.c.expect(&TokenKind::Assign)?;
            let (value, _) = self.c.value(Some(&self.locals))?;
            self.c.expect_line_end()?;
            if !seen.insert(name.clone()) {
                self.error(span, t!(SceneMscnDuplicateResource, name = &name));
            }
            self.locals.push(name.clone());
            resources.push(ResourceDecl {
                name,
                value,
                pos: Pos(span),
            });
        }
        if self.c.at(&TokenKind::Eof) {
            return Err(self.c.error(self.c.span(), t!(SceneMscnRootNeeded)));
        }
        let root = self.block(0)?;
        if !self.c.at(&TokenKind::Eof) {
            return Err(self.c.error(self.c.span(), t!(SceneMscnOneRoot)));
        }
        Ok(SceneDesc {
            version,
            resources,
            root,
        })
    }

    fn node_name(&mut self) -> PResult<(String, Span)> {
        let span = self.c.span();
        let name = match self.c.peek().clone() {
            TokenKind::Ident(n) | TokenKind::Str(n) => {
                self.c.bump();
                n
            }
            _ => return Err(self.c.expected(&t!(SceneExpectNodeName))),
        };
        if let Some(problem) = node_name_error(&name) {
            self.error(span, problem);
        }
        Ok((name, span))
    }

    fn block(&mut self, depth: u32) -> PResult<NodeDesc> {
        let start = self.c.span();
        if depth >= MAX_NESTING {
            return Err(self
                .c
                .error(start, t!(SceneMscnNestedTooDeep, limit = MAX_NESTING)));
        }
        let is_instance = if self.c.is_ident("node") {
            false
        } else if self.c.is_ident("instance") {
            true
        } else {
            return Err(self.c.expected(&t!(SceneExpectNodeOrInstance)));
        };
        self.c.bump();
        let (name, _) = self.node_name()?;
        self.c.expect(&TokenKind::Colon)?;
        let source = if is_instance {
            NodeSource::Instance(self.c.expect_res()?.0)
        } else {
            NodeSource::Type(self.c.expect_ident(&t!(SceneExpectNodeType))?.0)
        };
        self.c.expect_line_end()?;
        let mut node = NodeDesc {
            name,
            source,
            properties: Vec::new(),
            script: None,
            class: None,
            fields: Vec::new(),
            overrides: Vec::new(),
            children: Vec::new(),
            pos: Pos(start),
        };
        let mut saw_fields = false;
        let mut class_span = None;
        let mut property_names = HashSet::new();
        let mut field_names = HashSet::new();
        let mut override_paths = HashSet::new();
        let mut child_names = HashSet::new();
        loop {
            let span = self.c.span();
            match self.c.peek().clone() {
                TokenKind::End => {
                    self.c.bump();
                    self.c.expect_line_end()?;
                    break;
                }
                TokenKind::Eof => {
                    return Err(self.c.error(
                        span,
                        t!(SceneMscnMissingEnd, name = &node.name, line = start.line),
                    ));
                }
                TokenKind::Class => {
                    self.c.bump();
                    self.c.expect(&TokenKind::Assign)?;
                    let TokenKind::Str(class) = self.c.peek().clone() else {
                        return Err(self.c.expected(&t!(SceneExpectClassNameQuoted)));
                    };
                    self.c.bump();
                    self.c.expect_line_end()?;
                    if is_instance {
                        self.error(span, t!(SceneMscnInstanceNoClass));
                    } else if node.class.is_some() {
                        self.error(span, t!(SceneMscnDuplicateClass));
                    }
                    node.class = Some(class);
                    class_span = Some(span);
                }
                TokenKind::Ident(word) => {
                    let next = self.c.peek_at(1).clone();
                    if word == "script" && next == TokenKind::Assign {
                        self.c.bump();
                        self.c.bump();
                        let (path, _) = self.c.expect_res()?;
                        self.c.expect_line_end()?;
                        if is_instance {
                            self.error(span, t!(SceneMscnInstanceNoScript));
                        } else if node.script.is_some() {
                            self.error(span, t!(SceneMscnDuplicateScript));
                        }
                        node.script = Some(path);
                    } else if matches!(next, TokenKind::Assign | TokenKind::Dot) {
                        let prop = self.property(true)?;
                        self.push_unique(
                            &mut node.properties,
                            &mut property_names,
                            prop,
                            Kind::Property,
                        );
                    } else if word == "fields" {
                        if saw_fields {
                            self.error(span, t!(SceneMscnOneFieldsNode));
                        }
                        saw_fields = true;
                        let fields = self.fields_block()?;
                        for f in fields {
                            self.push_unique(&mut node.fields, &mut field_names, f, Kind::Field);
                        }
                    } else if word == "override" {
                        let o = self.override_block()?;
                        if !is_instance {
                            self.error(span, t!(SceneMscnOverrideOutsideInstance));
                        } else if !override_paths.insert(o.path.clone()) {
                            self.error(span, t!(SceneMscnDuplicateOverride, path = &o.path));
                        }
                        node.overrides.push(o);
                    } else if word == "node" || word == "instance" {
                        let child = self.block(depth + 1)?;
                        if !child_names.insert(child.name.clone()) {
                            self.error(
                                child.pos.0,
                                t!(
                                    SceneMscnDuplicateNodeName,
                                    name = &child.name,
                                    parent = &node.name
                                ),
                            );
                        }
                        node.children.push(child);
                    } else {
                        return Err(self
                            .c
                            .error(span, t!(SceneMscnExpectedLineStart, word = &word)));
                    }
                }
                TokenKind::Str(_) if self.c.peek_at(1) == &TokenKind::Assign => {
                    let prop = self.property(true)?;
                    self.push_unique(
                        &mut node.properties,
                        &mut property_names,
                        prop,
                        Kind::Property,
                    );
                }
                _ => return Err(self.c.expected(&t!(SceneExpectPropertyNodeEnd))),
            }
        }
        if let (Some(span), None) = (class_span, &node.script) {
            self.error(span, t!(SceneMscnClassNeedsScript));
        }
        Ok(node)
    }

    /// Appends `prop` to `list`; `names` holds the names already in `list`.
    fn push_unique(
        &mut self,
        list: &mut Vec<PropertyDesc>,
        names: &mut HashSet<String>,
        prop: PropertyDesc,
        kind: Kind,
    ) {
        if !names.insert(prop.name.clone()) {
            let what = match kind {
                Kind::Property => t!(SceneMscnKindProperty),
                Kind::Field => t!(SceneMscnKindField),
            };
            self.error(
                prop.pos.0,
                t!(SceneMscnDuplicateItem, what = what, name = &prop.name),
            );
        }
        list.push(prop);
    }

    /// `name = value` or (when `dotted`) `part.name = value`.
    fn property(&mut self, dotted: bool) -> PResult<PropertyDesc> {
        let (mut name, start, quoted) = self.c.expect_name(&t!(SceneExpectPropertyName))?;
        while dotted && !quoted && self.c.eat(&TokenKind::Dot) {
            let (part, _) = self.c.expect_ident(&t!(SceneExpectPropertyNameAfterDot))?;
            name.push('.');
            name.push_str(&part);
        }
        self.c.expect(&TokenKind::Assign)?;
        let (value, _) = self.c.value(Some(&self.locals))?;
        self.c.expect_line_end()?;
        Ok(PropertyDesc {
            name,
            value,
            pos: Pos(start),
        })
    }

    fn fields_block(&mut self) -> PResult<Vec<PropertyDesc>> {
        let start = self.c.bump().span;
        self.c.expect_line_end()?;
        let mut fields = Vec::new();
        loop {
            match self.c.peek() {
                TokenKind::End => {
                    self.c.bump();
                    self.c.expect_line_end()?;
                    return Ok(fields);
                }
                TokenKind::Ident(_) | TokenKind::Str(_) => fields.push(self.property(false)?),
                TokenKind::Eof => {
                    return Err(self.c.error(
                        self.c.span(),
                        t!(SceneMscnMissingEnd, name = "fields", line = start.line),
                    ));
                }
                _ => return Err(self.c.expected(&t!(SceneExpectFieldOrEnd))),
            }
        }
    }

    fn override_block(&mut self) -> PResult<OverrideDesc> {
        let start = self.c.bump().span;
        let TokenKind::Str(path) = self.c.peek().clone() else {
            return Err(self.c.expected(&t!(SceneExpectNodePathQuoted)));
        };
        self.c.bump();
        self.c.expect_line_end()?;
        let mut o = OverrideDesc {
            path,
            properties: Vec::new(),
            fields: Vec::new(),
            pos: Pos(start),
        };
        let mut property_names = HashSet::new();
        let mut field_names = HashSet::new();
        loop {
            let span = self.c.span();
            match self.c.peek().clone() {
                TokenKind::End => {
                    self.c.bump();
                    self.c.expect_line_end()?;
                    return Ok(o);
                }
                TokenKind::Ident(word)
                    if word == "fields"
                        && !matches!(self.c.peek_at(1), TokenKind::Assign | TokenKind::Dot) =>
                {
                    if !o.fields.is_empty() {
                        self.error(span, t!(SceneMscnOneFieldsOverride));
                    }
                    for f in self.fields_block()? {
                        self.push_unique(&mut o.fields, &mut field_names, f, Kind::Field);
                    }
                }
                TokenKind::Ident(_) | TokenKind::Str(_) => {
                    let prop = self.property(true)?;
                    self.push_unique(&mut o.properties, &mut property_names, prop, Kind::Property);
                }
                TokenKind::Eof => {
                    return Err(self.c.error(
                        span,
                        t!(SceneMscnMissingEnd, name = "override", line = start.line),
                    ));
                }
                _ => return Err(self.c.expected(&t!(SceneExpectPropertyFieldsEnd))),
            }
        }
    }
}

/// Like [`write_scene`], but refuses a tree with a node name the parser would reject
/// (`node_name_error`: empty, `/ : " $`, control characters), so a saved file always loads.
pub fn write_scene_checked(desc: &SceneDesc, registry: &ClassRegistry) -> Result<String, String> {
    let mut stack = vec![&desc.root];
    while let Some(n) = stack.pop() {
        if let Some(problem) = node_name_error(&n.name) {
            return Err(t!(
                SceneMscnBadNodeName,
                name = format!("{:?}", n.name),
                problem = problem
            ));
        }
        stack.extend(n.children.iter());
    }
    Ok(write_scene(desc, registry))
}

/// Writes a scene in canonical form (`docs/mscn.md` §5). The registry orders the
/// properties of node blocks, converts them to their types and drops default values;
/// unknown properties, instance properties and overrides are written back unchanged.
/// Node names must be valid (see [`write_scene_checked`]); this one does not check.
pub fn write_scene(desc: &SceneDesc, registry: &ClassRegistry) -> String {
    let mut out = String::new();
    out.push_str(&format!("mscn {MSCN_VERSION}\n\n"));
    for r in &desc.resources {
        let prefix = format!("resource {} = ", r.name);
        out.push_str(&prefix);
        write_value(&r.value, 0, prefix.chars().count(), &mut out);
        out.push('\n');
    }
    if !desc.resources.is_empty() {
        out.push('\n');
    }
    write_block(&desc.root, registry, 0, &mut out);
    out
}

/// The properties of a node block in canonical order and form.
fn canonical_properties(node: &NodeDesc, registry: &ClassRegistry) -> Vec<(String, DataValue)> {
    let class = match &node.source {
        NodeSource::Type(t) => registry
            .id(t)
            .filter(|&c| registry.class(c).kind == ClassKind::Node),
        NodeSource::Instance(_) => None,
    };
    let Some(class) = class else {
        return node
            .properties
            .iter()
            .map(|p| (p.name.clone(), p.value.clone()))
            .collect();
    };
    let props = registry.properties(class);
    let mut known: Vec<(usize, String, DataValue)> = Vec::new();
    let mut unknown: Vec<(String, DataValue)> = Vec::new();
    for p in &node.properties {
        let info = props
            .iter()
            .enumerate()
            .find(|(_, info)| info.name == p.name && info.saved);
        let Some((index, info)) = info else {
            unknown.push((p.name.clone(), p.value.clone()));
            continue;
        };
        if matches!(p.value, DataValue::LocalRes(_)) {
            known.push((index, p.name.clone(), p.value.clone()));
            continue;
        }
        match info.convert(&p.value) {
            Ok(v) if v == *registry.default_of(class, info) => {}
            Ok(v) => known.push((index, p.name.clone(), v.to_data())),
            // A wrong value is kept as written: saving never loses data.
            Err(_) => known.push((index, p.name.clone(), p.value.clone())),
        }
    }
    known.sort_by_key(|(i, _, _)| *i);
    known
        .into_iter()
        .map(|(_, n, v)| (n, v))
        .chain(unknown)
        .collect()
}

fn write_fields(fields: &[PropertyDesc], level: usize, out: &mut String) {
    if fields.is_empty() {
        return;
    }
    write_indent(out, level);
    out.push_str("fields\n");
    for f in fields {
        write_assignment(&f.name, &f.value, level + 1, out);
    }
    write_indent(out, level);
    out.push_str("end\n");
}

fn write_block(node: &NodeDesc, registry: &ClassRegistry, level: usize, out: &mut String) {
    write_indent(out, level);
    match &node.source {
        NodeSource::Type(t) => {
            out.push_str(&format!("node {}: {t}\n", name_or_quoted(&node.name)));
        }
        NodeSource::Instance(path) => {
            let res = inline(&DataValue::Res(path.clone()));
            out.push_str(&format!("instance {}: {res}\n", name_or_quoted(&node.name)));
        }
    }
    let properties = canonical_properties(node, registry);
    for (name, value) in &properties {
        write_assignment(name, value, level + 1, out);
    }
    if let Some(script) = &node.script {
        write_assignment("script", &DataValue::Res(script.clone()), level + 1, out);
    }
    if let Some(class) = &node.class {
        write_indent(out, level + 1);
        out.push_str(&format!("class = {}\n", quote(class)));
    }
    write_fields(&node.fields, level + 1, out);
    for o in &node.overrides {
        write_indent(out, level + 1);
        out.push_str(&format!("override {}\n", quote(&o.path)));
        for p in &o.properties {
            write_assignment(&p.name, &p.value, level + 2, out);
        }
        write_fields(&o.fields, level + 2, out);
        write_indent(out, level + 1);
        out.push_str("end\n");
    }
    let has_items = !properties.is_empty()
        || node.script.is_some()
        || node.class.is_some()
        || !node.fields.is_empty()
        || !node.overrides.is_empty();
    for (i, child) in node.children.iter().enumerate() {
        let blank = if i == 0 {
            has_items
        } else {
            child.has_nested_blocks() || node.children[i - 1].has_nested_blocks()
        };
        if blank {
            out.push('\n');
        }
        write_block(child, registry, level + 1, out);
    }
    write_indent(out, level);
    out.push_str("end\n");
}
