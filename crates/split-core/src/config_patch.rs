// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Format- and encoding-preserving multi-format config patcher for Handler v2.
//!
//! Supported formats (all 8 from Section 6.1):
//! - `ini`: preserves encoding (UTF-8, BOM, UTF-16LE/BE), CRLF/LF, comments, blank lines, order, and `=` spacing.
//! - `xml`: `quick-xml 0.43.0` with XXE/DTD/ENTITY explicitly rejected; preserves declaration, comments, encoding, CRLF/LF.
//! - `json`: strict RFC 6901 JSON Pointer (`~1` -> `/`, `~0` -> `~`, array index bounds).
//! - `toml`: `toml_edit 0.25.22` comment-preserving AST; preserves encoding and CRLF/LF.
//! - `yaml`: `serde-saphyr 3.1.0` strict parser (duplicate/merge/budget limits) + comment/EOL-preserving writer.
//! - `vdf`: zero-dependency bounded-depth Valve KeyValues parser & writer.
//! - `cfg`: Source engine `.cfg` parser & writer (`key "val"`, `setinfo`, `bind`, `//` comments).
//! - `registry`: Wine `user.reg` parser & writer (version header, timestamps, `#time=`, typed values, multiline `\`).

use std::collections::BTreeMap;
use std::io::Cursor;

use quick_xml::events::{BytesDecl, BytesEnd, BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer};
use serde_json::{Number, Value};
use split_handler_spec::ConfigFormat;

use crate::handler::{TextEncoding, contains_dtd_or_entity, decode_text_bytes, encode_text, is_valid_xml_attr_name};

const MAX_AST_DEPTH: usize = 64;
const MAX_YAML_BYTES: usize = 16 * 1024 * 1024;
const MAX_YAML_EVENTS: usize = 200_000;

/// Single key/path operation against a configuration file.
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigPatchOp {
    Set { key: String, value: Value },
    Remove { key: String },
}

/// Preserved line ending style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    CrLf,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
        }
    }

    fn detect(text: &str) -> Self {
        if text.contains("\r\n") {
            Self::CrLf
        } else {
            Self::Lf
        }
    }
}

/// Decoded text metadata preserved across read-modify-write.
#[derive(Debug, Clone)]
pub struct DecodedText {
    pub text: String,
    pub encoding: TextEncoding,
    pub eol: LineEnding,
    pub trailing_newline: bool,
}

impl DecodedText {
    pub fn decode(raw: &[u8]) -> Result<Self, String> {
        let (decoded, encoding) = decode_text_bytes(raw, None)?;
        let eol = LineEnding::detect(&decoded);
        let trailing_newline = decoded.ends_with('\n');
        let normalized = decoded.replace("\r\n", "\n");
        Ok(Self {
            text: normalized,
            encoding,
            eol,
            trailing_newline,
        })
    }

    pub fn default_new(format: ConfigFormat) -> Self {
        let eol = match format {
            ConfigFormat::Ini | ConfigFormat::Registry => LineEnding::Lf,
            _ => LineEnding::Lf,
        };
        Self {
            text: String::new(),
            encoding: TextEncoding::Utf8,
            eol,
            trailing_newline: true,
        }
    }

    pub fn encode_with_meta(&self, mut lf_text: String) -> Vec<u8> {
        if self.trailing_newline && !lf_text.is_empty() && !lf_text.ends_with('\n') {
            lf_text.push('\n');
        } else if !self.trailing_newline && lf_text.ends_with('\n') {
            lf_text.pop();
        }
        let final_text = if self.eol == LineEnding::CrLf {
            lf_text.replace('\n', "\r\n")
        } else {
            lf_text
        };
        encode_text(&final_text, self.encoding)
    }
}

/// Parsed document handle used during `plan` so each file is parsed once.
pub enum ParsedConfigDoc {
    Ini(IniDoc),
    Xml { xml: String },
    Json(Value),
    Toml(toml_edit::DocumentMut),
    Yaml(Value),
    Vdf(VdfDoc),
    Cfg(CfgDoc),
    Registry(RegistryDoc),
}

impl ParsedConfigDoc {
    pub fn parse(format: ConfigFormat, raw: &[u8]) -> Result<Self, String> {
        let decoded = DecodedText::decode(raw)?;
        match format {
            ConfigFormat::Ini => Ok(Self::Ini(IniDoc::parse(&decoded.text))),
            ConfigFormat::Xml => {
                validate_xml_safe(&decoded.text)?;
                Ok(Self::Xml { xml: decoded.text })
            }
            ConfigFormat::Json => {
                if decoded.text.trim().is_empty() {
                    Ok(Self::Json(Value::Object(serde_json::Map::new())))
                } else {
                    let v: Value = serde_json::from_str(&decoded.text)
                        .map_err(|e| format!("Invalid JSON: {e}"))?;
                    Ok(Self::Json(v))
                }
            }
            ConfigFormat::Toml => {
                let doc: toml_edit::DocumentMut = decoded
                    .text
                    .parse()
                    .map_err(|e| format!("Invalid TOML: {e}"))?;
                Ok(Self::Toml(doc))
            }
            ConfigFormat::Yaml => {
                let v = parse_yaml_strict(&decoded.text)?;
                Ok(Self::Yaml(v))
            }
            ConfigFormat::Vdf => Ok(Self::Vdf(VdfDoc::parse(&decoded.text)?)),
            ConfigFormat::Cfg => Ok(Self::Cfg(CfgDoc::parse(&decoded.text))),
            ConfigFormat::Registry => Ok(Self::Registry(RegistryDoc::parse(&decoded.text)?)),
        }
    }

    pub fn get(&self, key: &str) -> Result<Option<Value>, String> {
        match self {
            Self::Ini(d) => Ok(d.get(key).map(|s| Value::String(s.to_string()))),
            Self::Xml { xml } => xml_get_value(xml, key),
            Self::Json(v) => json_get_value(v, key),
            Self::Toml(d) => Ok(toml_get_value(d, key)),
            Self::Yaml(v) => Ok(yaml_get_value(v, key)),
            Self::Vdf(d) => Ok(d.get(key).map(|s| Value::String(s.to_string()))),
            Self::Cfg(d) => Ok(d.get(key).map(|s| Value::String(s.to_string()))),
            Self::Registry(d) => Ok(d.get(key)),
        }
    }

    /// Enumerates every leaf key/value pair in the parsed document.
    ///
    /// Keys use the same addressing convention as [`Self::get`]:
    /// `Section.Key` (INI), XML element/attribute paths, RFC 6901 pointers
    /// (JSON/YAML), `/`-joined paths (TOML/VDF), `cmd.key` (CFG) and
    /// `Section\\Path|ValueName` (registry). The map is sorted for deterministic
    /// diffing by `split-probe` (P2-01); containers themselves are not emitted.
    pub fn entries(&self) -> Result<BTreeMap<String, Value>, String> {
        let mut out = BTreeMap::new();
        match self {
            Self::Ini(d) => {
                for (key, value) in ini_entries(d) {
                    out.insert(key, Value::String(value.to_string()));
                }
            }
            Self::Xml { xml } => xml_entries(xml, &mut out)?,
            Self::Json(v) => flatten_json_value(v, String::new(), &mut out),
            Self::Toml(d) => flatten_toml_item(d.as_item(), Vec::new(), &mut out),
            Self::Yaml(v) => flatten_json_value(v, String::new(), &mut out),
            Self::Vdf(d) => flatten_vdf_entries(&d.entries, Vec::new(), &mut out),
            Self::Cfg(d) => {
                for line in &d.lines {
                    if let CfgLine::Entry { cmd, key, value, .. } = line {
                        out.insert(cfg_logical_key(cmd, key), Value::String(value.clone()));
                    }
                }
            }
            Self::Registry(d) => {
                for section in &d.sections {
                    for entry in &section.entries {
                        if let RegEntry::Kv { name, raw_value } = entry {
                            let key = if name.is_empty() {
                                format!("{}|@", section.path)
                            } else {
                                format!("{}|{name}", section.path)
                            };
                            out.insert(key, registry_entry_value(raw_value));
                        }
                    }
                }
            }
        }
        Ok(out)
    }
}

fn ini_entries(d: &IniDoc) -> Vec<(String, &str)> {
    let mut out = Vec::new();
    for line in &d.preamble {
        if let IniLine::Kv { key, value, .. } = line {
            out.push((key.clone(), value.as_str()));
        }
    }
    for (section, _, entries) in &d.sections {
        for line in entries {
            if let IniLine::Kv { key, value, .. } = line {
                out.push((format!("{section}.{key}"), value.as_str()));
            }
        }
    }
    out
}

fn escape_pointer_segment(seg: &str) -> String {
    seg.replace('~', "~0").replace('/', "~1")
}

fn flatten_json_value(value: &Value, prefix: String, out: &mut BTreeMap<String, Value>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                flatten_json_value(
                    v,
                    format!("{}/{segment}", prefix, segment = escape_pointer_segment(k)),
                    out,
                );
            }
        }
        Value::Array(arr) => {
            for (i, v) in arr.iter().enumerate() {
                flatten_json_value(v, format!("{prefix}/{i}"), out);
            }
        }
        scalar => {
            if !prefix.is_empty() {
                out.insert(prefix, scalar.clone());
            }
        }
    }
}

fn toml_scalar_to_json(val: &toml_edit::Value) -> Option<Value> {
    match val {
        toml_edit::Value::String(s) => Some(Value::String(s.value().clone())),
        toml_edit::Value::Integer(i) => Some(Value::Number(Number::from(*i.value()))),
        toml_edit::Value::Float(f) => Number::from_f64(*f.value()).map(Value::Number),
        toml_edit::Value::Boolean(b) => Some(Value::Bool(*b.value())),
        toml_edit::Value::Datetime(d) => Some(Value::String(d.value().to_string())),
        toml_edit::Value::Array(_) | toml_edit::Value::InlineTable(_) => None,
    }
}

fn flatten_toml_item(item: &toml_edit::Item, path: Vec<String>, out: &mut BTreeMap<String, Value>) {
    match item {
        toml_edit::Item::Table(t) => {
            for (k, v) in t.iter() {
                let mut next = path.clone();
                next.push(escape_pointer_segment(k));
                flatten_toml_item(v, next, out);
            }
        }
        toml_edit::Item::Value(v) => match v {
            toml_edit::Value::Array(arr) => {
                for (i, elem) in arr.iter().enumerate() {
                    let mut next = path.clone();
                    next.push(i.to_string());
                    flatten_toml_item(&toml_edit::Item::Value(elem.clone()), next, out);
                }
            }
            toml_edit::Value::InlineTable(t) => {
                for (k, v) in t.iter() {
                    let mut next = path.clone();
                    next.push(escape_pointer_segment(k));
                    flatten_toml_item(&toml_edit::Item::Value(v.clone()), next, out);
                }
            }
            _ => {
                if let Some(scalar) = toml_scalar_to_json(v) {
                    out.insert(format!("/{}", path.join("/")), scalar);
                }
            }
        },
        _ => {}
    }
}

fn flatten_vdf_entries(
    entries: &[VdfEntry],
    path: Vec<String>,
    out: &mut BTreeMap<String, Value>,
) {
    for entry in entries {
        if let VdfEntry::Node(node) = entry {
            match node {
                VdfNode::Value { key, val } => {
                    let mut next = path.clone();
                    next.push(escape_pointer_segment(key));
                    out.insert(format!("/{}", next.join("/")), Value::String(val.clone()));
                }
                VdfNode::Block { key, children } => {
                    let mut next = path.clone();
                    next.push(escape_pointer_segment(key));
                    flatten_vdf_entries(children, next, out);
                }
            }
        }
    }
}

fn registry_entry_value(raw: &str) -> Value {
    if let Some(inner) = raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        Value::String(format!("\"{inner}\""))
    } else {
        Value::String(raw.to_string())
    }
}

fn xml_entries(xml: &str, out: &mut BTreeMap<String, Value>) -> Result<(), String> {
    validate_xml_safe(xml)?;
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    struct Frame {
        tag: String,
        text: String,
        child_count: usize,
    }
    let mut stack: Vec<Frame> = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(bs)) => {
                let tag = bs.name().into_inner().to_string();
                let attrs = collect_xml_attrs(&bs)?;
                let path = stack
                    .iter()
                    .map(|f| f.tag.as_str())
                    .chain(std::iter::once(tag.as_str()))
                    .collect::<Vec<_>>()
                    .join("/");
                for (k, v) in &attrs {
                    out.insert(format!("/{path}/@{k}"), Value::String(v.clone()));
                }
                if let Some(parent) = stack.last_mut() {
                    parent.child_count += 1;
                }
                stack.push(Frame {
                    tag,
                    text: String::new(),
                    child_count: 0,
                });
            }
            Ok(Event::Empty(bs)) => {
                let tag = bs.name().into_inner().to_string();
                let attrs = collect_xml_attrs(&bs)?;
                let path = stack
                    .iter()
                    .map(|f| f.tag.as_str())
                    .chain(std::iter::once(tag.as_str()))
                    .collect::<Vec<_>>()
                    .join("/");
                for (k, v) in &attrs {
                    out.insert(format!("/{path}/@{k}"), Value::String(v.clone()));
                }
                if let Some(parent) = stack.last_mut() {
                    parent.child_count += 1;
                }
            }
            Ok(Event::Text(t)) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(t.as_ref());
                }
            }
            Ok(Event::End(_)) => {
                if let Some(frame) = stack.pop()
                    && frame.child_count == 0
                    && !frame.text.trim().is_empty()
                {
                    let path = stack
                        .iter()
                        .map(|f| f.tag.as_str())
                        .chain(std::iter::once(frame.tag.as_str()))
                        .collect::<Vec<_>>()
                        .join("/");
                    out.insert(format!("/{path}"), Value::String(frame.text.trim().to_string()));
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("Invalid XML: {e}")),
            _ => {}
        }
    }
    Ok(())
}

/// Normalizes a desired recipe value for comparison / hashing against a format's native model.
pub fn normalize_value_for_format(format: ConfigFormat, raw: &Value) -> Value {
    match format {
        ConfigFormat::Ini | ConfigFormat::Xml | ConfigFormat::Vdf | ConfigFormat::Cfg => {
            Value::String(value_to_plain_string(raw))
        }
        ConfigFormat::Registry => Value::String(value_to_registry_canonical(raw)),
        ConfigFormat::Json | ConfigFormat::Toml | ConfigFormat::Yaml => raw.clone(),
    }
}

/// Applies a sequence of `Set`/`Remove` operations to an existing (or new) config file buffer,
/// preserving encoding, line endings, comments, and structure where the format supports it.
pub fn apply_config_ops(
    format: ConfigFormat,
    existing: Option<&[u8]>,
    ops: &[ConfigPatchOp],
) -> Result<Vec<u8>, String> {
    let meta = match existing {
        Some(bytes) => DecodedText::decode(bytes)?,
        None => DecodedText::default_new(format),
    };
    let rendered = match format {
        ConfigFormat::Ini => {
            let mut doc = IniDoc::parse(&meta.text);
            for op in ops {
                match op {
                    ConfigPatchOp::Set { key, value } => {
                        let (sec, k) = split_ini_key(key);
                        doc.set(sec, k, &value_to_plain_string(value));
                    }
                    ConfigPatchOp::Remove { key } => {
                        let (sec, k) = split_ini_key(key);
                        doc.remove(sec, k);
                    }
                }
            }
            doc.render()
        }
        ConfigFormat::Xml => {
            let mut xml = if meta.text.trim().is_empty() {
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<config/>\n".to_string()
            } else {
                validate_xml_safe(&meta.text)?;
                meta.text.clone()
            };
            for op in ops {
                match op {
                    ConfigPatchOp::Set { key, value } => {
                        xml = xml_apply_op(&xml, key, Some(&value_to_plain_string(value)))?;
                    }
                    ConfigPatchOp::Remove { key } => {
                        xml = xml_apply_op(&xml, key, None)?;
                    }
                }
            }
            xml
        }
        ConfigFormat::Json => {
            let mut root = if meta.text.trim().is_empty() {
                Value::Object(serde_json::Map::new())
            } else {
                serde_json::from_str::<Value>(&meta.text)
                    .map_err(|e| format!("Invalid JSON: {e}"))?
            };
            for op in ops {
                match op {
                    ConfigPatchOp::Set { key, value } => {
                        json_set_value(&mut root, key, value.clone())?;
                    }
                    ConfigPatchOp::Remove { key } => {
                        json_remove_value(&mut root, key)?;
                    }
                }
            }
            let mut out = serde_json::to_string_pretty(&root)
                .map_err(|e| format!("JSON serialize error: {e}"))?;
            out.push('\n');
            out
        }
        ConfigFormat::Toml => {
            let mut doc: toml_edit::DocumentMut = meta
                .text
                .parse()
                .map_err(|e| format!("Invalid TOML: {e}"))?;
            for op in ops {
                match op {
                    ConfigPatchOp::Set { key, value } => {
                        toml_set_value(&mut doc, key, value)?;
                    }
                    ConfigPatchOp::Remove { key } => {
                        toml_remove_value(&mut doc, key);
                    }
                }
            }
            doc.to_string()
        }
        ConfigFormat::Yaml => {
            // Strict validation before patching (blocks alias bombs, duplicate keys, merge keys).
            if !meta.text.trim().is_empty() {
                let _ = parse_yaml_strict(&meta.text)?;
            }
            let mut text = meta.text.clone();
            for op in ops {
                match op {
                    ConfigPatchOp::Set { key, value } => {
                        text = yaml_apply_set(&text, key, value)?;
                    }
                    ConfigPatchOp::Remove { key } => {
                        text = yaml_apply_remove(&text, key)?;
                    }
                }
            }
            // Re-validate output strictly so we never emit broken YAML.
            if !text.trim().is_empty() {
                let _ = parse_yaml_strict(&text)?;
            }
            text
        }
        ConfigFormat::Vdf => {
            let mut doc = if meta.text.trim().is_empty() {
                VdfDoc::default()
            } else {
                VdfDoc::parse(&meta.text)?
            };
            for op in ops {
                match op {
                    ConfigPatchOp::Set { key, value } => {
                        doc.set(key, &value_to_plain_string(value))?;
                    }
                    ConfigPatchOp::Remove { key } => {
                        doc.remove(key);
                    }
                }
            }
            doc.render()
        }
        ConfigFormat::Cfg => {
            let mut doc = CfgDoc::parse(&meta.text);
            for op in ops {
                match op {
                    ConfigPatchOp::Set { key, value } => {
                        doc.set(key, &value_to_plain_string(value));
                    }
                    ConfigPatchOp::Remove { key } => {
                        doc.remove(key);
                    }
                }
            }
            doc.render()
        }
        ConfigFormat::Registry => {
            let mut doc = RegistryDoc::parse(&meta.text)?;
            for op in ops {
                match op {
                    ConfigPatchOp::Set { key, value } => {
                        doc.set(key, value)?;
                    }
                    ConfigPatchOp::Remove { key } => {
                        doc.remove(key);
                    }
                }
            }
            doc.render()
        }
    };
    Ok(meta.encode_with_meta(rendered))
}

pub fn value_to_plain_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Splits `Section.Key` or `Section/Key` or bare `Key`.
pub fn split_ini_key(key: &str) -> (&str, &str) {
    if let Some((sec, k)) = key.split_once('.') {
        (sec.trim(), k.trim())
    } else if let Some((sec, k)) = key.split_once('/') {
        (sec.trim(), k.trim())
    } else {
        ("", key.trim())
    }
}

// ============================================================================
// 1. INI (preserves comments, blank lines, order, `=` spacing, encoding, CRLF)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
enum IniLine {
    Kv {
        key: String,
        sep: String,
        value: String,
    },
    Raw(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IniDoc {
    preamble: Vec<IniLine>,
    sections: Vec<(String, String, Vec<IniLine>)>, // (section_name, raw_header_line, entries)
    default_sep: String,
}

impl IniDoc {
    pub fn parse(text: &str) -> Self {
        let mut preamble = Vec::new();
        let mut sections: Vec<(String, String, Vec<IniLine>)> = Vec::new();
        let mut cur_idx: Option<usize> = None;
        let mut spaced_sep = 0usize;
        let mut tight_sep = 0usize;

        for raw in text.lines() {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
                push_ini_line(&mut preamble, &mut sections, cur_idx, IniLine::Raw(raw.to_string()));
                continue;
            }
            if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 2 {
                let sec = trimmed[1..trimmed.len() - 1].trim().to_string();
                if let Some(pos) = sections.iter().position(|(s, _, _)| s == &sec) {
                    cur_idx = Some(pos);
                } else {
                    sections.push((sec, raw.to_string(), Vec::new()));
                    cur_idx = Some(sections.len() - 1);
                }
                continue;
            }
            if let Some(eq_pos) = raw.find('=') {
                let left = &raw[..eq_pos];
                let right = &raw[eq_pos + 1..];
                let key_part = left.trim_end();
                let left_ws = &left[key_part.len()..];
                let val_part = right.trim_start();
                let right_ws = &right[..right.len() - val_part.len()];
                let sep = format!("{left_ws}={right_ws}");
                if left_ws.is_empty() && right_ws.is_empty() {
                    tight_sep += 1;
                } else {
                    spaced_sep += 1;
                }
                let line = IniLine::Kv {
                    key: key_part.trim().to_string(),
                    sep,
                    value: val_part.trim_end().to_string(),
                };
                push_ini_line(&mut preamble, &mut sections, cur_idx, line);
            } else {
                push_ini_line(&mut preamble, &mut sections, cur_idx, IniLine::Raw(raw.to_string()));
            }
        }
        let default_sep = if spaced_sep > tight_sep {
            " = ".to_string()
        } else {
            "=".to_string()
        };
        Self {
            preamble,
            sections,
            default_sep,
        }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        let (sec, k) = split_ini_key(key);
        let entries = if sec.is_empty() {
            &self.preamble
        } else {
            &self.sections.iter().find(|(s, _, _)| s == sec)?.2
        };
        entries.iter().find_map(|e| match e {
            IniLine::Kv { key: ek, value, .. } if ek == k => Some(value.as_str()),
            _ => None,
        })
    }

    pub fn set(&mut self, section: &str, key: &str, value: &str) {
        let sep_fallback = self.default_sep.clone();
        let entries = if section.is_empty() {
            &mut self.preamble
        } else if let Some(pos) = self.sections.iter().position(|(s, _, _)| s == section) {
            &mut self.sections[pos].2
        } else {
            self.sections
                .push((section.to_string(), format!("[{section}]"), Vec::new()));
            let last = self.sections.len() - 1;
            &mut self.sections[last].2
        };
        if let Some(IniLine::Kv { value: ev, .. }) = entries
            .iter_mut()
            .find(|e| matches!(e, IniLine::Kv { key: ek, .. } if ek == key))
        {
            *ev = value.to_string();
            return;
        }
        let sep = entries
            .iter()
            .find_map(|e| match e {
                IniLine::Kv { sep, .. } => Some(sep.clone()),
                _ => None,
            })
            .unwrap_or(sep_fallback);
        let mut insert_at = entries.len();
        while insert_at > 0
            && matches!(&entries[insert_at - 1], IniLine::Raw(r) if r.trim().is_empty())
        {
            insert_at -= 1;
        }
        entries.insert(
            insert_at,
            IniLine::Kv {
                key: key.to_string(),
                sep,
                value: value.to_string(),
            },
        );
    }

    pub fn remove(&mut self, section: &str, key: &str) {
        let entries = if section.is_empty() {
            &mut self.preamble
        } else if let Some((_, _, kvs)) = self.sections.iter_mut().find(|(s, _, _)| s == section) {
            kvs
        } else {
            return;
        };
        entries.retain(|e| !matches!(e, IniLine::Kv { key: ek, .. } if ek == key));
    }

    pub fn render(&self) -> String {
        let mut lines = Vec::new();
        for ent in &self.preamble {
            match ent {
                IniLine::Kv { key, sep, value } => lines.push(format!("{key}{sep}{value}")),
                IniLine::Raw(r) => lines.push(r.clone()),
            }
        }
        for (i, (_, header, entries)) in self.sections.iter().enumerate() {
            if (i > 0 || !self.preamble.is_empty())
                && !lines.last().is_some_and(|l| l.is_empty())
            {
                lines.push(String::new());
            }
            lines.push(header.clone());
            for ent in entries {
                match ent {
                    IniLine::Kv { key, sep, value } => lines.push(format!("{key}{sep}{value}")),
                    IniLine::Raw(r) => lines.push(r.clone()),
                }
            }
        }
        if lines.is_empty() {
            String::new()
        } else {
            let mut s = lines.join("\n");
            s.push('\n');
            s
        }
    }
}

fn push_ini_line(
    preamble: &mut Vec<IniLine>,
    sections: &mut [(String, String, Vec<IniLine>)],
    cur_idx: Option<usize>,
    line: IniLine,
) {
    if let Some(idx) = cur_idx {
        sections[idx].2.push(line);
    } else {
        preamble.push(line);
    }
}

// ============================================================================
// 2. XML (quick-xml 0.43.0, XXE/DTD/ENTITY explicitly rejected)
// ============================================================================

pub fn validate_xml_safe(xml: &str) -> Result<(), String> {
    if contains_dtd_or_entity(xml) {
        return Err("Refusing XML containing DOCTYPE or ENTITY declaration (XXE/DTD disabled)".to_string());
    }
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut depth = 0usize;
    loop {
        match reader.read_event() {
            Ok(Event::DocType(_)) => {
                return Err("Refusing XML DOCTYPE declaration (XXE/DTD disabled)".to_string());
            }
            Ok(Event::GeneralRef(ref g)) => {
                let name = g.as_ref();
                if !matches!(name, "amp" | "lt" | "gt" | "quot" | "apos") {
                    return Err(format!("Refusing custom XML entity reference '&{name};'"));
                }
            }
            Ok(Event::Start(_)) => {
                depth += 1;
                if depth > MAX_AST_DEPTH {
                    return Err(format!("XML nesting exceeds limit ({MAX_AST_DEPTH})"));
                }
            }
            Ok(Event::End(_)) => {
                depth = depth.saturating_sub(1);
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("Invalid XML: {e}")),
            _ => {}
        }
    }
    Ok(())
}

struct XmlPathSpec {
    steps: Vec<XmlStep>,
    attr: Option<String>,
}

struct XmlStep {
    descendant: bool,
    tag: String,
    predicates: Vec<(String, String)>,
}

fn parse_xml_path(raw: &str) -> Result<XmlPathSpec, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("XML path must not be empty".to_string());
    }
    let (elem_part, attr) = if let Some(idx) = trimmed.rfind("/@") {
        let a = &trimmed[idx + 2..];
        if !is_valid_xml_attr_name(a) {
            return Err(format!("Invalid XML attribute name: {a:?}"));
        }
        (&trimmed[..idx], Some(a.to_string()))
    } else if let Some(a) = trimmed.strip_prefix('@') {
        if !is_valid_xml_attr_name(a) {
            return Err(format!("Invalid XML attribute name: {a:?}"));
        }
        ("", Some(a.to_string()))
    } else {
        (trimmed, None)
    };

    let mut steps = Vec::new();
    let mut rest = elem_part;
    while !rest.is_empty() {
        let descendant = if let Some(r) = rest.strip_prefix("//") {
            rest = r;
            true
        } else if let Some(r) = rest.strip_prefix('/') {
            rest = r;
            false
        } else {
            false
        };
        if rest.is_empty() {
            break;
        }
        // Split next step boundary outside [...]
        let mut end = rest.len();
        let mut in_bracket = false;
        let mut quote: Option<char> = None;
        for (i, ch) in rest.char_indices() {
            match quote {
                Some(q) if ch == q => quote = None,
                Some(_) => {}
                None if ch == '\'' || ch == '"' => quote = Some(ch),
                None if ch == '[' => in_bracket = true,
                None if ch == ']' => in_bracket = false,
                None if ch == '/' && !in_bracket => {
                    end = i;
                    break;
                }
                None => {}
            }
        }
        let seg = &rest[..end];
        rest = &rest[end..];
        let (tag, predicates) = if let Some(bpos) = seg.find('[') {
            let tag = seg[..bpos].trim();
            let pred_raw = seg[bpos..].trim();
            let inner = pred_raw
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .ok_or_else(|| format!("Malformed XML predicate in {raw:?}"))?;
            let (pk, pv) = inner
                .split_once('=')
                .ok_or_else(|| format!("Unsupported XML predicate [{inner}] in {raw:?}"))?;
            let attr_name = pk
                .trim()
                .strip_prefix('@')
                .ok_or_else(|| format!("Only [@attr='val'] predicates supported in {raw:?}"))?;
            let val = pv.trim().trim_matches(|c| c == '\'' || c == '"');
            (tag.to_string(), vec![(attr_name.to_string(), val.to_string())])
        } else {
            (seg.trim().to_string(), Vec::new())
        };
        if tag.is_empty() {
            return Err(format!("Empty XML path step in {raw:?}"));
        }
        steps.push(XmlStep {
            descendant,
            tag,
            predicates,
        });
    }
    if steps.is_empty() && attr.is_some() {
        return Err(format!("XML attribute path must target an element: {raw:?}"));
    }
    Ok(XmlPathSpec { steps, attr })
}

fn xml_step_matches(step: &XmlStep, tag: &str, attrs: &[(String, String)]) -> bool {
    if step.tag != "*" && step.tag != tag {
        return false;
    }
    step.predicates
        .iter()
        .all(|(k, v)| attrs.iter().any(|(ak, av)| ak == k && av == v))
}

fn xml_path_matches(steps: &[XmlStep], stack: &[(String, Vec<(String, String)>)]) -> bool {
    fn rec(steps: &[XmlStep], stack: &[(String, Vec<(String, String)>)], si: usize, pi: usize) -> bool {
        if si == steps.len() {
            return pi == stack.len();
        }
        let st = &steps[si];
        if st.descendant {
            for k in pi..stack.len() {
                if xml_step_matches(st, &stack[k].0, &stack[k].1) && rec(steps, stack, si + 1, k + 1) {
                    return true;
                }
            }
            false
        } else {
            pi < stack.len()
                && xml_step_matches(st, &stack[pi].0, &stack[pi].1)
                && rec(steps, stack, si + 1, pi + 1)
        }
    }
    rec(steps, stack, 0, 0)
}

fn collect_xml_attrs(bs: &BytesStart<'_>) -> Result<Vec<(String, String)>, String> {
    let mut attrs = Vec::new();
    for a in bs.attributes() {
        let attr = a.map_err(|e| format!("Invalid XML attribute: {e}"))?;
        let key = attr.key.into_inner().to_string();
        let val = attr
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(|e| format!("Invalid XML attribute value: {e}"))?
            .into_owned();
        attrs.push((key, val));
    }
    Ok(attrs)
}

fn xml_get_value(xml: &str, key: &str) -> Result<Option<Value>, String> {
    let spec = parse_xml_path(key)?;
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let mut capturing = false;
    let mut buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::DocType(_)) => {
                return Err("Refusing XML DOCTYPE declaration (XXE/DTD disabled)".to_string());
            }
            Ok(Event::Start(ref bs)) => {
                let tag = bs.name().into_inner().to_string();
                let attrs = collect_xml_attrs(bs)?;
                stack.push((tag, attrs));
                if xml_path_matches(&spec.steps, &stack) {
                    if let Some(ref aname) = spec.attr {
                        let val = stack
                            .last()
                            .and_then(|(_, a)| a.iter().find(|(k, _)| k == aname))
                            .map(|(_, v)| Value::String(v.clone()));
                        return Ok(val);
                    }
                    capturing = true;
                    buf.clear();
                }
            }
            Ok(Event::Empty(ref bs)) => {
                let tag = bs.name().into_inner().to_string();
                let attrs = collect_xml_attrs(bs)?;
                stack.push((tag, attrs));
                if xml_path_matches(&spec.steps, &stack) {
                    if let Some(ref aname) = spec.attr {
                        let val = stack
                            .last()
                            .and_then(|(_, a)| a.iter().find(|(k, _)| k == aname))
                            .map(|(_, v)| Value::String(v.clone()));
                        return Ok(val);
                    }
                    return Ok(Some(Value::String(String::new())));
                }
                stack.pop();
            }
            Ok(Event::Text(ref t)) if capturing => {
                buf.push_str(t.as_ref());
            }
            Ok(Event::End(_)) => {
                if capturing {
                    return Ok(Some(Value::String(buf)));
                }
                stack.pop();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("Invalid XML: {e}")),
            _ => {}
        }
    }
    Ok(None)
}

fn xml_apply_op(xml: &str, key: &str, new_val: Option<&str>) -> Result<String, String> {
    validate_xml_safe(xml)?;
    let spec = parse_xml_path(key)?;
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    let mut stack: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let mut matched_any = false;
    let mut replacing_text = false;
    let mut skipping_removed_elem = false;
    let mut skip_depth = 0usize;

    loop {
        match reader.read_event() {
            Ok(Event::DocType(_)) => {
                return Err("Refusing XML DOCTYPE declaration (XXE/DTD disabled)".to_string());
            }
            Ok(Event::Decl(d)) => {
                let version = d.version().map_err(|e| e.to_string())?;
                let enc = d.encoding().transpose().map_err(|e| e.to_string())?;
                let sa = d.standalone().transpose().map_err(|e| e.to_string())?;
                let bd = BytesDecl::new(&version, enc.as_deref(), sa.as_deref());
                writer.write_event(Event::Decl(bd)).map_err(|e| e.to_string())?;
            }
            Ok(Event::Start(bs)) => {
                if skipping_removed_elem {
                    skip_depth += 1;
                    continue;
                }
                let tag = bs.name().into_inner().to_string();
                let attrs = collect_xml_attrs(&bs)?;
                stack.push((tag.clone(), attrs.clone()));
                if xml_path_matches(&spec.steps, &stack) {
                    matched_any = true;
                    if let Some(ref aname) = spec.attr {
                        let mut out_bs = BytesStart::new(tag);
                        let mut updated = false;
                        for (k, v) in &attrs {
                            if k == aname {
                                updated = true;
                                if let Some(nv) = new_val {
                                    out_bs.push_attribute((k.as_str(), nv));
                                }
                            } else {
                                out_bs.push_attribute((k.as_str(), v.as_str()));
                            }
                        }
                        if !updated && let Some(nv) = new_val {
                            out_bs.push_attribute((aname.as_str(), nv));
                        }
                        writer.write_event(Event::Start(out_bs)).map_err(|e| e.to_string())?;
                    } else if new_val.is_none() {
                        skipping_removed_elem = true;
                        skip_depth = 1;
                        stack.pop();
                    } else {
                        replacing_text = true;
                        writer.write_event(Event::Start(bs.into_owned())).map_err(|e| e.to_string())?;
                        if let Some(nv) = new_val {
                            writer.write_event(Event::Text(BytesText::new(nv))).map_err(|e| e.to_string())?;
                        }
                    }
                } else {
                    writer.write_event(Event::Start(bs.into_owned())).map_err(|e| e.to_string())?;
                }
            }
            Ok(Event::Empty(bs)) => {
                if skipping_removed_elem {
                    continue;
                }
                let tag = bs.name().into_inner().to_string();
                let attrs = collect_xml_attrs(&bs)?;
                stack.push((tag.clone(), attrs.clone()));
                if xml_path_matches(&spec.steps, &stack) {
                    matched_any = true;
                    if let Some(ref aname) = spec.attr {
                        let mut out_bs = BytesStart::new(tag);
                        let mut updated = false;
                        for (k, v) in &attrs {
                            if k == aname {
                                updated = true;
                                if let Some(nv) = new_val {
                                    out_bs.push_attribute((k.as_str(), nv));
                                }
                            } else {
                                out_bs.push_attribute((k.as_str(), v.as_str()));
                            }
                        }
                        if !updated && let Some(nv) = new_val {
                            out_bs.push_attribute((aname.as_str(), nv));
                        }
                        writer.write_event(Event::Empty(out_bs)).map_err(|e| e.to_string())?;
                    } else if let Some(nv) = new_val {
                        let mut out_bs = BytesStart::new(tag.clone());
                        for (k, v) in &attrs {
                            out_bs.push_attribute((k.as_str(), v.as_str()));
                        }
                        writer.write_event(Event::Start(out_bs)).map_err(|e| e.to_string())?;
                        writer.write_event(Event::Text(BytesText::new(nv))).map_err(|e| e.to_string())?;
                        writer.write_event(Event::End(BytesEnd::new(tag))).map_err(|e| e.to_string())?;
                    }
                    // else remove: omit empty element
                } else {
                    writer.write_event(Event::Empty(bs.into_owned())).map_err(|e| e.to_string())?;
                }
                stack.pop();
            }
            Ok(Event::Text(t)) => {
                if skipping_removed_elem || replacing_text {
                    continue;
                }
                writer.write_event(Event::Text(t.into_owned())).map_err(|e| e.to_string())?;
            }
            Ok(Event::End(be)) => {
                if skipping_removed_elem {
                    skip_depth -= 1;
                    if skip_depth == 0 {
                        skipping_removed_elem = false;
                    }
                    continue;
                }
                if replacing_text {
                    replacing_text = false;
                }
                stack.pop();
                writer.write_event(Event::End(be.into_owned())).map_err(|e| e.to_string())?;
            }
            Ok(Event::Eof) => break,
            Ok(ev) => {
                if !skipping_removed_elem {
                    writer.write_event(ev.into_owned()).map_err(|e| e.to_string())?;
                }
            }
            Err(e) => return Err(format!("Invalid XML: {e}")),
        }
    }

    let mut out = String::from_utf8(writer.into_inner().into_inner())
        .map_err(|e| format!("XML UTF-8 error: {e}"))?;

    // If setting a missing simple absolute path (e.g., `/config/video/width` or `/config/video/@w`),
    // insert missing element(s) cleanly under the matching ancestor.
    if !matched_any
        && let Some(nv) = new_val
        && spec.steps.iter().all(|s| !s.descendant && s.tag != "*" && s.predicates.is_empty())
        && spec.steps.len() >= 2
    {
        out = xml_insert_missing(&out, &spec, nv)?;
    }

    Ok(out)
}

fn xml_insert_missing(xml: &str, spec: &XmlPathSpec, val: &str) -> Result<String, String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    let mut stack: Vec<String> = Vec::new();
    let mut inserted = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(bs)) => {
                let tag = bs.name().into_inner().to_string();
                stack.push(tag);
                writer.write_event(Event::Start(bs.into_owned())).map_err(|e| e.to_string())?;
            }
            Ok(Event::Empty(bs)) => {
                let tag = bs.name().into_inner().to_string();
                stack.push(tag.clone());
                let matches_prefix = !inserted
                    && stack.len() < spec.steps.len()
                    && stack.iter().zip(spec.steps.iter()).all(|(a, b)| a == &b.tag);
                if matches_prefix {
                    let attrs = collect_xml_attrs(&bs)?;
                    let mut open = BytesStart::new(tag.clone());
                    for (k, v) in &attrs {
                        open.push_attribute((k.as_str(), v.as_str()));
                    }
                    writer.write_event(Event::Start(open)).map_err(|e| e.to_string())?;
                    write_xml_chain(&mut writer, &spec.steps[stack.len()..], spec.attr.as_deref(), val)?;
                    writer.write_event(Event::End(BytesEnd::new(tag))).map_err(|e| e.to_string())?;
                    inserted = true;
                } else {
                    writer.write_event(Event::Empty(bs.into_owned())).map_err(|e| e.to_string())?;
                }
                stack.pop();
            }
            Ok(Event::End(be)) => {
                let matches_prefix = !inserted
                    && stack.len() < spec.steps.len()
                    && stack.iter().zip(spec.steps.iter()).all(|(a, b)| a == &b.tag);
                if matches_prefix {
                    write_xml_chain(&mut writer, &spec.steps[stack.len()..], spec.attr.as_deref(), val)?;
                    inserted = true;
                }
                stack.pop();
                writer.write_event(Event::End(be.into_owned())).map_err(|e| e.to_string())?;
            }
            Ok(Event::Eof) => break,
            Ok(ev) => {
                writer.write_event(ev.into_owned()).map_err(|e| e.to_string())?;
            }
            Err(e) => return Err(format!("Invalid XML: {e}")),
        }
    }
    String::from_utf8(writer.into_inner().into_inner()).map_err(|e| format!("XML UTF-8 error: {e}"))
}

fn write_xml_chain(
    writer: &mut Writer<Cursor<Vec<u8>>>,
    steps: &[XmlStep],
    attr: Option<&str>,
    val: &str,
) -> Result<(), String> {
    if steps.is_empty() {
        return Ok(());
    }
    let last = steps.len() - 1;
    for (i, st) in steps.iter().enumerate() {
        if i == last {
            if let Some(aname) = attr {
                let mut bs = BytesStart::new(st.tag.as_str());
                bs.push_attribute((aname, val));
                writer.write_event(Event::Empty(bs)).map_err(|e| e.to_string())?;
            } else {
                writer.write_event(Event::Start(BytesStart::new(st.tag.as_str()))).map_err(|e| e.to_string())?;
                writer.write_event(Event::Text(BytesText::new(val))).map_err(|e| e.to_string())?;
                writer.write_event(Event::End(BytesEnd::new(st.tag.as_str()))).map_err(|e| e.to_string())?;
            }
        } else {
            writer.write_event(Event::Start(BytesStart::new(st.tag.as_str()))).map_err(|e| e.to_string())?;
        }
    }
    for st in steps[..last].iter().rev() {
        writer.write_event(Event::End(BytesEnd::new(st.tag.as_str()))).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ============================================================================
// 3. JSON (strict RFC 6901 JSON Pointer)
// ============================================================================

pub fn parse_json_pointer(ptr: &str) -> Result<Vec<String>, String> {
    if ptr.is_empty() {
        return Ok(Vec::new());
    }
    let Some(rest) = ptr.strip_prefix('/') else {
        // Legacy bare key convenience (no `/` prefix): treat as single object key.
        return Ok(vec![ptr.to_string()]);
    };
    let mut segs = Vec::new();
    for raw in rest.split('/') {
        let mut out = String::with_capacity(raw.len());
        let bytes = raw.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'~' {
                match bytes.get(i + 1) {
                    Some(b'0') => {
                        out.push('~');
                        i += 2;
                    }
                    Some(b'1') => {
                        out.push('/');
                        i += 2;
                    }
                    _ => {
                        return Err(format!("Invalid RFC 6901 escape in JSON Pointer {ptr:?}"));
                    }
                }
            } else {
                let ch = raw[i..].chars().next().ok_or("UTF-8 slice error")?;
                out.push(ch);
                i += ch.len_utf8();
            }
        }
        segs.push(out);
    }
    if segs.len() > MAX_AST_DEPTH {
        return Err(format!("JSON Pointer depth exceeds limit ({MAX_AST_DEPTH})"));
    }
    Ok(segs)
}

fn json_get_value(root: &Value, key: &str) -> Result<Option<Value>, String> {
    let segs = parse_json_pointer(key)?;
    let mut cur = root;
    for seg in segs {
        match cur {
            Value::Object(map) => match map.get(&seg) {
                Some(next) => cur = next,
                None => return Ok(None),
            },
            Value::Array(arr) => {
                let idx = parse_rfc6901_array_index(&seg).ok_or_else(|| {
                    format!("Invalid RFC 6901 array index {seg:?} in {key:?}")
                })?;
                match arr.get(idx) {
                    Some(next) => cur = next,
                    None => return Ok(None),
                }
            }
            _ => return Ok(None),
        }
    }
    Ok(Some(cur.clone()))
}

fn parse_rfc6901_array_index(seg: &str) -> Option<usize> {
    if seg == "0" {
        return Some(0);
    }
    if seg.is_empty() || seg.starts_with('0') || !seg.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    seg.parse().ok()
}

fn json_set_value(root: &mut Value, key: &str, value: Value) -> Result<(), String> {
    let segs = parse_json_pointer(key)?;
    if segs.is_empty() {
        *root = value;
        return Ok(());
    }
    if !root.is_object() {
        *root = Value::Object(serde_json::Map::new());
    }
    let mut cur = root;
    for seg in &segs[..segs.len() - 1] {
        match cur {
            Value::Object(obj) => {
                cur = obj
                    .entry(seg.clone())
                    .or_insert_with(|| Value::Object(serde_json::Map::new()));
            }
            Value::Array(arr) => {
                let idx = parse_rfc6901_array_index(seg).ok_or_else(|| {
                    format!("Invalid RFC 6901 array index {seg:?} in {key:?}")
                })?;
                cur = arr.get_mut(idx).ok_or_else(|| {
                    format!("JSON array index {idx} out of bounds in {key:?}")
                })?;
            }
            _ => return Err(format!("JSON path conflict at {seg:?} in {key:?}")),
        }
    }
    let last = &segs[segs.len() - 1];
    match cur {
        Value::Object(obj) => {
            obj.insert(last.clone(), value);
            Ok(())
        }
        Value::Array(arr) => {
            if last == "-" {
                arr.push(value);
                Ok(())
            } else {
                let idx = parse_rfc6901_array_index(last).ok_or_else(|| {
                    format!("Invalid RFC 6901 array index {last:?} in {key:?}")
                })?;
                let slot = arr.get_mut(idx).ok_or_else(|| {
                    format!("JSON array index {idx} out of bounds in {key:?}")
                })?;
                *slot = value;
                Ok(())
            }
        }
        _ => Err(format!("JSON target parent for {key:?} is not a container")),
    }
}

fn json_remove_value(root: &mut Value, key: &str) -> Result<(), String> {
    let segs = parse_json_pointer(key)?;
    if segs.is_empty() {
        return Ok(());
    }
    let mut cur = root;
    for seg in &segs[..segs.len() - 1] {
        match cur {
            Value::Object(map) => match map.get_mut(seg) {
                Some(next) => cur = next,
                None => return Ok(()),
            },
            Value::Array(arr) => {
                let Some(idx) = parse_rfc6901_array_index(seg) else {
                    return Ok(());
                };
                match arr.get_mut(idx) {
                    Some(next) => cur = next,
                    None => return Ok(()),
                }
            }
            _ => return Ok(()),
        }
    }
    let last = &segs[segs.len() - 1];
    match cur {
        Value::Object(map) => {
            map.remove(last);
        }
        Value::Array(arr) => {
            if let Some(idx) = parse_rfc6901_array_index(last)
                && idx < arr.len()
            {
                arr.remove(idx);
            }
        }
        _ => {}
    }
    Ok(())
}

// ============================================================================
// 4. TOML (toml_edit 0.25.22, comment-preserving AST)
// ============================================================================

fn split_dotted_or_pointer(key: &str) -> Vec<String> {
    if let Some(rest) = key.strip_prefix('/') {
        if rest.is_empty() {
            return Vec::new();
        }
        return rest
            .split('/')
            .map(|s| s.replace("~1", "/").replace("~0", "~"))
            .collect();
    }
    let mut segs = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    for ch in key.chars() {
        match ch {
            '"' => in_quote = !in_quote,
            '.' if !in_quote => {
                if !cur.is_empty() {
                    segs.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        segs.push(cur);
    }
    segs
}

fn toml_item_to_json(item: &toml_edit::Item) -> Option<Value> {
    match item {
        toml_edit::Item::Value(v) => toml_val_to_json(v),
        toml_edit::Item::Table(t) => {
            let mut map = serde_json::Map::new();
            for (k, v) in t.iter() {
                if let Some(jv) = toml_item_to_json(v) {
                    map.insert(k.to_string(), jv);
                }
            }
            Some(Value::Object(map))
        }
        _ => None,
    }
}

fn toml_val_to_json(val: &toml_edit::Value) -> Option<Value> {
    match val {
        toml_edit::Value::String(s) => Some(Value::String(s.value().clone())),
        toml_edit::Value::Integer(i) => Some(Value::Number(Number::from(*i.value()))),
        toml_edit::Value::Float(f) => Number::from_f64(*f.value()).map(Value::Number),
        toml_edit::Value::Boolean(b) => Some(Value::Bool(*b.value())),
        toml_edit::Value::Datetime(d) => Some(Value::String(d.value().to_string())),
        toml_edit::Value::Array(arr) => {
            let out: Vec<Value> = arr.iter().filter_map(toml_val_to_json).collect();
            Some(Value::Array(out))
        }
        toml_edit::Value::InlineTable(t) => {
            let mut map = serde_json::Map::new();
            for (k, v) in t.iter() {
                if let Some(jv) = toml_val_to_json(v) {
                    map.insert(k.to_string(), jv);
                }
            }
            Some(Value::Object(map))
        }
    }
}

fn json_to_toml_value(val: &Value) -> Result<toml_edit::Value, String> {
    match val {
        Value::String(s) => Ok(toml_edit::value(s.as_str()).into_value().map_err(|_| "toml conv")?),
        Value::Bool(b) => Ok(toml_edit::value(*b).into_value().map_err(|_| "toml conv")?),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(toml_edit::value(i).into_value().map_err(|_| "toml conv")?)
            } else if let Some(f) = n.as_f64() {
                Ok(toml_edit::value(f).into_value().map_err(|_| "toml conv")?)
            } else {
                Err(format!("Unsupported TOML number: {n}"))
            }
        }
        Value::Array(arr) => {
            let mut out = toml_edit::Array::new();
            for elem in arr {
                out.push(json_to_toml_value(elem)?);
            }
            Ok(toml_edit::Value::Array(out))
        }
        Value::Object(map) => {
            let mut tbl = toml_edit::InlineTable::new();
            for (k, v) in map {
                tbl.insert(k, json_to_toml_value(v)?);
            }
            Ok(toml_edit::Value::InlineTable(tbl))
        }
        Value::Null => Err("TOML does not support null values".to_string()),
    }
}

fn toml_get_value(doc: &toml_edit::DocumentMut, key: &str) -> Option<Value> {
    let segs = split_dotted_or_pointer(key);
    let mut cur = doc.as_item();
    for seg in segs {
        match cur {
            toml_edit::Item::Table(t) => cur = t.get(&seg)?,
            toml_edit::Item::Value(toml_edit::Value::InlineTable(t)) => {
                return if seg == *t.iter().find(|(k, _)| *k == seg)?.0 {
                    toml_val_to_json(t.get(&seg)?)
                } else {
                    None
                };
            }
            _ => return None,
        }
    }
    toml_item_to_json(cur)
}

fn toml_set_value(doc: &mut toml_edit::DocumentMut, key: &str, value: &Value) -> Result<(), String> {
    let segs = split_dotted_or_pointer(key);
    if segs.is_empty() {
        return Err("TOML key path must not be empty".to_string());
    }
    let mut cur = doc.as_table_mut();
    for seg in &segs[..segs.len() - 1] {
        let entry = cur
            .entry(seg)
            .or_insert(toml_edit::Item::Table(toml_edit::Table::new()));
        if !entry.is_table() {
            if let Some(it) = entry.as_inline_table_mut() {
                let mut tbl = toml_edit::Table::new();
                for (k, v) in it.iter() {
                    tbl.insert(k, toml_edit::Item::Value(v.clone()));
                }
                *entry = toml_edit::Item::Table(tbl);
            } else {
                return Err(format!("TOML path conflict at {seg:?} (expected table)"));
            }
        }
        cur = entry.as_table_mut().ok_or("TOML table expected")?;
    }
    let last = &segs[segs.len() - 1];
    let tv = json_to_toml_value(value)?;
    if let Some(existing) = cur.get_mut(last).and_then(|i| i.as_value_mut()) {
        // Preserve existing leading/trailing decor (inline comments & whitespace).
        let decor = existing.decor().clone();
        *existing = tv;
        *existing.decor_mut() = decor;
    } else {
        cur.insert(last, toml_edit::Item::Value(tv));
    }
    Ok(())
}

fn toml_remove_value(doc: &mut toml_edit::DocumentMut, key: &str) {
    let segs = split_dotted_or_pointer(key);
    if segs.is_empty() {
        return;
    }
    let mut cur = doc.as_table_mut();
    for seg in &segs[..segs.len() - 1] {
        let Some(next) = cur.get_mut(seg).and_then(|i| i.as_table_mut()) else {
            return;
        };
        cur = next;
    }
    cur.remove(&segs[segs.len() - 1]);
}

// ============================================================================
// 5. YAML (serde-saphyr 3.1.0 strict parser + comment/EOL-preserving writer)
// ============================================================================

fn parse_yaml_strict(text: &str) -> Result<Value, String> {
    if text.trim().is_empty() {
        return Ok(Value::Object(serde_json::Map::new()));
    }
    if text.len() > MAX_YAML_BYTES {
        return Err(format!("YAML exceeds {MAX_YAML_BYTES} byte limit"));
    }
    let opts = serde_saphyr::options! {
        merge_keys: serde_saphyr::MergeKeyPolicy::Error,
        duplicate_keys: serde_saphyr::DuplicateKeyPolicy::Error,
        budget: serde_saphyr::budget! {
            max_depth: MAX_AST_DEPTH,
            max_events: MAX_YAML_EVENTS,
            max_aliases: 32,
        },
    };
    serde_saphyr::from_str_with_options::<Value>(text, opts)
        .map_err(|e| format!("Invalid or unsafe YAML: {e}"))
}

fn yaml_get_value(root: &Value, key: &str) -> Option<Value> {
    let segs = split_dotted_or_pointer(key);
    let mut cur = root;
    for seg in segs {
        match cur {
            Value::Object(map) => cur = map.get(&seg)?,
            Value::Array(arr) => {
                let idx: usize = seg.parse().ok()?;
                cur = arr.get(idx)?;
            }
            _ => return None,
        }
    }
    Some(cur.clone())
}

fn format_yaml_value(v: &Value) -> String {
    match v {
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Null => "null".to_string(),
        Value::String(s) => {
            let needs_quote = s.is_empty()
                || s.starts_with(' ')
                || s.ends_with(' ')
                || s.contains('\n')
                || s.contains(':')
                || s.contains('#')
                || s.contains('"')
                || s.contains('\'')
                || matches!(
                    s.to_ascii_lowercase().as_str(),
                    "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "~"
                )
                || s.parse::<f64>().is_ok()
                || s.starts_with(['[', '{', '&', '*', '!', '|', '>', '%', '@', '`']);
            if needs_quote {
                serde_json::to_string(s).unwrap_or_else(|_| format!("\"{s}\""))
            } else {
                s.clone()
            }
        }
        Value::Array(_) | Value::Object(_) => serde_json::to_string(v).unwrap_or_default(),
    }
}

fn split_yaml_mapping_line(line: &str) -> Option<(usize, &str, &str)> {
    let trimmed_start = line.trim_start();
    if trimmed_start.is_empty()
        || trimmed_start.starts_with('#')
        || trimmed_start.starts_with('-')
        || trimmed_start == "---"
        || trimmed_start == "..."
    {
        return None;
    }
    let indent = line.len() - trimmed_start.len();
    let (k, rest) = if let Some(after_q) = trimmed_start.strip_prefix('"') {
        let end = after_q.find('"')?;
        let key = &after_q[..end];
        let rem = after_q[end + 1..].trim_start().strip_prefix(':')?;
        (key, rem)
    } else if let Some(after_q) = trimmed_start.strip_prefix('\'') {
        let end = after_q.find('\'')?;
        let key = &after_q[..end];
        let rem = after_q[end + 1..].trim_start().strip_prefix(':')?;
        (key, rem)
    } else {
        let colon = trimmed_start.find(':')?;
        let after = &trimmed_start[colon + 1..];
        if !after.is_empty() && !after.starts_with(' ') && !after.starts_with('\t') {
            return None;
        }
        (trimmed_start[..colon].trim_end(), after)
    };
    Some((indent, k, rest))
}

fn split_yaml_inline_comment(rest: &str) -> (&str, &str) {
    let mut in_sq = false;
    let mut in_dq = false;
    let mut prev = ' ';
    for (i, ch) in rest.char_indices() {
        match ch {
            '\'' if !in_dq => in_sq = !in_sq,
            '"' if !in_sq && prev != '\\' => in_dq = !in_dq,
            '#' if !in_sq && !in_dq && (prev == ' ' || prev == '\t') => {
                let before = rest[..i].trim_end();
                let sep = &rest[before.len()..i];
                let _ = sep;
                return (before, &rest[i - (i - before.len())..]);
            }
            _ => {}
        }
        prev = ch;
    }
    (rest.trim_end(), "")
}

fn yaml_format_key(seg: &str) -> String {
    let needs_quote = seg.is_empty()
        || seg.contains(':')
        || seg.contains(' ')
        || seg.contains('#')
        || seg.contains('"');
    if needs_quote {
        serde_json::to_string(seg).unwrap_or_else(|_| format!("\"{seg}\""))
    } else {
        seg.to_string()
    }
}

fn yaml_find_mapping_range(lines: &[String], segs: &[String]) -> Option<(usize, usize, usize, usize)> {
    // Returns (line_idx, block_end_idx_exclusive, indent, matched_depth)
    let mut start = 0usize;
    let mut end = lines.len();
    let mut parent_indent: Option<usize> = None;
    let mut matched = 0usize;
    let mut last_idx = 0usize;
    let mut last_indent = 0usize;

    for (depth, target) in segs.iter().enumerate() {
        let mut found = None;
        for (i, line) in lines.iter().enumerate().take(end).skip(start) {
            let Some((indent, k, _)) = split_yaml_mapping_line(line) else {
                continue;
            };
            if let Some(pi) = parent_indent
                && indent <= pi
            {
                break;
            }
            // Only match direct children (first indent strictly greater than parent).
            let expected_ok = match parent_indent {
                None => indent == 0,
                Some(pi) => indent > pi,
            };
            if expected_ok && k == target {
                found = Some((i, indent));
                break;
            }
        }
        let Some((idx, indent)) = found else {
            return Some((last_idx, end, last_indent, matched));
        };
        // Find end of this key's indented subtree.
        let mut block_end = lines.len();
        for (j, line) in lines.iter().enumerate().take(end).skip(idx + 1) {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let ind = line.len() - line.trim_start().len();
            if ind <= indent {
                block_end = j;
                break;
            }
        }
        if block_end > end {
            block_end = end;
        }
        last_idx = idx;
        last_indent = indent;
        start = idx + 1;
        end = block_end;
        parent_indent = Some(indent);
        matched = depth + 1;
    }
    Some((last_idx, end, last_indent, matched))
}

fn yaml_apply_set(text: &str, key: &str, value: &Value) -> Result<String, String> {
    let segs = split_dotted_or_pointer(key);
    if segs.is_empty() {
        return Err("YAML key path must not be empty".to_string());
    }
    let mut lines: Vec<String> = if text.is_empty() {
        Vec::new()
    } else {
        text.lines().map(str::to_string).collect()
    };
    let val_str = format_yaml_value(value);

    if let Some((idx, block_end, indent, matched)) = yaml_find_mapping_range(&lines, &segs) {
        if matched == segs.len() {
            // Update existing key line in place, preserving inline comment.
            let line = &lines[idx];
            if let Some((_, _, rest)) = split_yaml_mapping_line(line) {
                let (_, comment) = split_yaml_inline_comment(rest);
                let pad = " ".repeat(indent);
                let k = yaml_format_key(&segs[segs.len() - 1]);
                lines[idx] = format!("{pad}{k}: {val_str}{comment}");
            }
        } else if matched == 0 {
            // Append missing top-level hierarchy at end (before trailing blank lines).
            let mut insert_at = lines.len();
            while insert_at > 0 && lines[insert_at - 1].trim().is_empty() {
                insert_at -= 1;
            }
            for (d, seg) in segs.iter().enumerate() {
                let pad = "  ".repeat(d);
                let k = yaml_format_key(seg);
                if d + 1 == segs.len() {
                    lines.insert(insert_at, format!("{pad}{k}: {val_str}"));
                } else {
                    lines.insert(insert_at, format!("{pad}{k}:"));
                }
                insert_at += 1;
            }
        } else {
            // Insert missing nested suffix inside the matched parent block.
            let mut insert_at = block_end;
            while insert_at > idx + 1 && lines[insert_at - 1].trim().is_empty() {
                insert_at -= 1;
            }
            let base_indent = indent + 2;
            for (offset, seg) in segs[matched..].iter().enumerate() {
                let pad = " ".repeat(base_indent + offset * 2);
                let k = yaml_format_key(seg);
                if matched + offset + 1 == segs.len() {
                    lines.insert(insert_at, format!("{pad}{k}: {val_str}"));
                } else {
                    lines.insert(insert_at, format!("{pad}{k}:"));
                }
                insert_at += 1;
            }
        }
    }
    let mut out = lines.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    Ok(out)
}

fn yaml_apply_remove(text: &str, key: &str) -> Result<String, String> {
    let segs = split_dotted_or_pointer(key);
    if segs.is_empty() {
        return Ok(text.to_string());
    }
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    if let Some((idx, block_end, _, matched)) = yaml_find_mapping_range(&lines, &segs)
        && matched == segs.len()
    {
        lines.drain(idx..block_end);
    }
    let mut out = lines.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    Ok(out)
}

// ============================================================================
// 6. VDF (Valve KeyValues — zero new dependency, bounded depth)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
enum VdfNode {
    Value { key: String, val: String },
    Block { key: String, children: Vec<VdfEntry> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum VdfEntry {
    Node(VdfNode),
    Comment(String),
    Blank,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VdfDoc {
    entries: Vec<VdfEntry>,
}

struct VdfCursor<'a> {
    s: &'a str,
    pos: usize,
}

impl<'a> VdfCursor<'a> {
    fn new(s: &'a str) -> Self {
        Self { s, pos: 0 }
    }

    fn peek(&self) -> Option<char> {
        self.s[self.pos..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn skip_inline_ws(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t' | '\r')) {
            self.bump();
        }
    }

    fn read_quoted(&mut self) -> Result<String, String> {
        let _ = self.bump(); // '"'
        let mut out = String::new();
        while let Some(ch) = self.bump() {
            match ch {
                '"' => return Ok(out),
                '\\' => match self.bump() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => return Err("Unterminated escape in VDF string".to_string()),
                },
                other => out.push(other),
            }
        }
        Err("Unterminated quoted string in VDF".to_string())
    }

    fn read_unquoted(&mut self) -> String {
        let mut out = String::new();
        while let Some(ch) = self.peek() {
            if matches!(ch, ' ' | '\t' | '\r' | '\n' | '{' | '}' | '"') {
                break;
            }
            out.push(ch);
            self.bump();
        }
        out
    }

    fn read_token(&mut self) -> Result<Option<String>, String> {
        self.skip_inline_ws();
        match self.peek() {
            None | Some('\n') | Some('}') | Some('{') => Ok(None),
            Some('"') => self.read_quoted().map(Some),
            Some('/') if self.s[self.pos..].starts_with("//") => Ok(None),
            Some(_) => Ok(Some(self.read_unquoted())),
        }
    }

    fn read_rest_of_line(&mut self) -> String {
        let start = self.pos;
        while let Some(ch) = self.bump() {
            if ch == '\n' {
                return self.s[start..self.pos - 1].trim_end_matches('\r').to_string();
            }
        }
        self.s[start..].to_string()
    }
}

fn parse_vdf_entries(cur: &mut VdfCursor<'_>, depth: usize) -> Result<Vec<VdfEntry>, String> {
    if depth > MAX_AST_DEPTH {
        return Err(format!("VDF nesting exceeds limit ({MAX_AST_DEPTH})"));
    }
    let mut entries = Vec::new();
    let mut pending_key: Option<String> = None;

    loop {
        cur.skip_inline_ws();
        match cur.peek() {
            None => {
                if depth > 0 {
                    return Err("Unclosed VDF block ('{' without matching '}')".to_string());
                }
                if pending_key.is_some() {
                    return Err("Dangling VDF key without value or block".to_string());
                }
                break;
            }
            Some('\n') => {
                cur.bump();
                if pending_key.is_none() {
                    entries.push(VdfEntry::Blank);
                }
            }
            Some('}') => {
                if depth == 0 {
                    return Err("Unexpected '}' in VDF".to_string());
                }
                cur.bump();
                break;
            }
            Some('/') if cur.s[cur.pos..].starts_with("//") => {
                let c = cur.read_rest_of_line();
                entries.push(VdfEntry::Comment(c));
            }
            Some('{') => {
                let key = pending_key
                    .take()
                    .ok_or_else(|| "Unexpected '{' without key in VDF".to_string())?;
                cur.bump();
                let children = parse_vdf_entries(cur, depth + 1)?;
                entries.push(VdfEntry::Node(VdfNode::Block { key, children }));
            }
            Some(_) => {
                let tok = cur
                    .read_token()?
                    .ok_or_else(|| "Expected VDF token".to_string())?;
                if let Some(key) = pending_key.take() {
                    entries.push(VdfEntry::Node(VdfNode::Value { key, val: tok }));
                    // Consume trailing comment on the same line if present.
                    cur.skip_inline_ws();
                    if cur.s[cur.pos..].starts_with("//") {
                        let _ = cur.read_rest_of_line();
                    } else if cur.peek() == Some('\n') {
                        cur.bump();
                    }
                } else {
                    pending_key = Some(tok);
                }
            }
        }
    }
    Ok(entries)
}

fn vdf_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

fn render_vdf_entries(entries: &[VdfEntry], depth: usize, out: &mut Vec<String>) {
    let indent = "\t".repeat(depth);
    for ent in entries {
        match ent {
            VdfEntry::Blank => {
                // Avoid excessive blank lines directly inside freshly generated blocks.
                if out.last().is_some_and(|l| !l.is_empty()) {
                    out.push(String::new());
                }
            }
            VdfEntry::Comment(c) => out.push(format!("{indent}{c}")),
            VdfEntry::Node(VdfNode::Value { key, val }) => {
                out.push(format!(
                    "{indent}\"{}\"\t\t\"{}\"",
                    vdf_escape(key),
                    vdf_escape(val)
                ));
            }
            VdfEntry::Node(VdfNode::Block { key, children }) => {
                out.push(format!("{indent}\"{}\"", vdf_escape(key)));
                out.push(format!("{indent}{{"));
                render_vdf_entries(children, depth + 1, out);
                out.push(format!("{indent}}}"));
            }
        }
    }
}

impl VdfDoc {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut cur = VdfCursor::new(text);
        let entries = parse_vdf_entries(&mut cur, 0)?;
        Ok(Self { entries })
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        let segs = split_dotted_or_pointer(key);
        let mut cur: &[VdfEntry] = &self.entries;
        for (i, seg) in segs.iter().enumerate() {
            let found = cur.iter().find_map(|e| match e {
                VdfEntry::Node(n) => {
                    let nk = match n {
                        VdfNode::Value { key, .. } | VdfNode::Block { key, .. } => key,
                    };
                    nk.eq_ignore_ascii_case(seg).then_some(n)
                }
                _ => None,
            })?;
            match (i + 1 == segs.len(), found) {
                (true, VdfNode::Value { val, .. }) => return Some(val.as_str()),
                (false, VdfNode::Block { children, .. }) => cur = children,
                _ => return None,
            }
        }
        None
    }

    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        let segs = split_dotted_or_pointer(key);
        if segs.is_empty() {
            return Err("VDF key path must not be empty".to_string());
        }
        if segs.len() > MAX_AST_DEPTH {
            return Err(format!("VDF path exceeds depth limit ({MAX_AST_DEPTH})"));
        }
        let mut cur = &mut self.entries;
        for seg in &segs[..segs.len() - 1] {
            let pos = cur.iter().position(|e| {
                matches!(e, VdfEntry::Node(VdfNode::Block { key, .. }) if key.eq_ignore_ascii_case(seg))
            });
            let idx = if let Some(p) = pos {
                p
            } else {
                // Remove conflicting scalar if any, then append block.
                cur.retain(|e| {
                    !matches!(e, VdfEntry::Node(VdfNode::Value { key, .. }) if key.eq_ignore_ascii_case(seg))
                });
                cur.push(VdfEntry::Node(VdfNode::Block {
                    key: seg.clone(),
                    children: Vec::new(),
                }));
                cur.len() - 1
            };
            cur = match &mut cur[idx] {
                VdfEntry::Node(VdfNode::Block { children, .. }) => children,
                _ => unreachable!(),
            };
        }
        let last = &segs[segs.len() - 1];
        if let Some(VdfEntry::Node(VdfNode::Value { val, .. })) = cur.iter_mut().find(|e| {
            matches!(e, VdfEntry::Node(VdfNode::Value { key, .. }) if key.eq_ignore_ascii_case(last))
        }) {
            *val = value.to_string();
        } else {
            cur.push(VdfEntry::Node(VdfNode::Value {
                key: last.clone(),
                val: value.to_string(),
            }));
        }
        Ok(())
    }

    pub fn remove(&mut self, key: &str) {
        let segs = split_dotted_or_pointer(key);
        if segs.is_empty() {
            return;
        }
        let mut cur = &mut self.entries;
        for seg in &segs[..segs.len() - 1] {
            let Some(pos) = cur.iter().position(|e| {
                matches!(e, VdfEntry::Node(VdfNode::Block { key, .. }) if key.eq_ignore_ascii_case(seg))
            }) else {
                return;
            };
            cur = match &mut cur[pos] {
                VdfEntry::Node(VdfNode::Block { children, .. }) => children,
                _ => return,
            };
        }
        let last = &segs[segs.len() - 1];
        cur.retain(|e| match e {
            VdfEntry::Node(VdfNode::Value { key, .. } | VdfNode::Block { key, .. }) => {
                !key.eq_ignore_ascii_case(last)
            }
            _ => true,
        });
    }

    pub fn render(&self) -> String {
        let mut out = Vec::new();
        render_vdf_entries(&self.entries, 0, &mut out);
        while out.last().is_some_and(|l| l.is_empty()) {
            out.pop();
        }
        if out.is_empty() {
            String::new()
        } else {
            let mut s = out.join("\n");
            s.push('\n');
            s
        }
    }
}

// ============================================================================
// 7. CFG (Source engine console config: `key "val"`, `setinfo`, `bind`, `//`)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
enum CfgLine {
    Entry {
        cmd: String,
        key: String,
        value: String,
        quoted: bool,
        trailing: String,
    },
    Raw(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CfgDoc {
    lines: Vec<CfgLine>,
}

fn tokenize_cfg_line(raw: &str) -> (Vec<(String, bool)>, String) {
    let mut tokens = Vec::new();
    let mut trailing = String::new();
    let mut i = 0;
    let bytes = raw.as_bytes();
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            trailing = raw[i..].to_string();
            break;
        }
        if bytes[i] == b'"' {
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            tokens.push((raw[start..i].to_string(), true));
            if i < bytes.len() {
                i += 1;
            }
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b' ' && bytes[i] != b'\t' {
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    break;
                }
                i += 1;
            }
            tokens.push((raw[start..i].to_string(), false));
        }
    }
    (tokens, trailing)
}

fn cfg_logical_key(cmd: &str, key: &str) -> String {
    if cmd.is_empty() {
        key.to_string()
    } else {
        format!("{cmd}.{key}")
    }
}

fn split_cfg_key(key: &str) -> (&str, &str) {
    if let Some((prefix, rest)) = key.split_once('.')
        && matches!(prefix.to_ascii_lowercase().as_str(), "bind" | "setinfo")
    {
        return (prefix, rest);
    }
    ("", key)
}

impl CfgDoc {
    pub fn parse(text: &str) -> Self {
        let mut lines = Vec::new();
        for raw in text.lines() {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with("//") {
                lines.push(CfgLine::Raw(raw.to_string()));
                continue;
            }
            let (tokens, trailing) = tokenize_cfg_line(raw);
            if tokens.len() >= 3
                && matches!(tokens[0].0.to_ascii_lowercase().as_str(), "bind" | "setinfo")
            {
                lines.push(CfgLine::Entry {
                    cmd: tokens[0].0.clone(),
                    key: tokens[1].0.clone(),
                    value: tokens[2].0.clone(),
                    quoted: tokens[2].1,
                    trailing,
                });
            } else if tokens.len() >= 2 {
                lines.push(CfgLine::Entry {
                    cmd: String::new(),
                    key: tokens[0].0.clone(),
                    value: tokens[1].0.clone(),
                    quoted: tokens[1].1,
                    trailing,
                });
            } else {
                lines.push(CfgLine::Raw(raw.to_string()));
            }
        }
        Self { lines }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        let (cmd, k) = split_cfg_key(key);
        self.lines.iter().rev().find_map(|l| match l {
            CfgLine::Entry {
                cmd: ec,
                key: ek,
                value,
                ..
            } if ec.eq_ignore_ascii_case(cmd) && ek.eq_ignore_ascii_case(k) => {
                Some(value.as_str())
            }
            _ => None,
        })
    }

    pub fn set(&mut self, key: &str, value: &str) {
        let (cmd, k) = split_cfg_key(key);
        let logical = cfg_logical_key(cmd, k);
        let _ = logical;
        let mut updated = false;
        for l in &mut self.lines {
            if let CfgLine::Entry {
                cmd: ec,
                key: ek,
                value: ev,
                quoted,
                ..
            } = l
                && ec.eq_ignore_ascii_case(cmd)
                && ek.eq_ignore_ascii_case(k)
            {
                *ev = value.to_string();
                if value.contains(' ') || value.contains('\t') {
                    *quoted = true;
                }
                updated = true;
            }
        }
        if !updated {
            self.lines.push(CfgLine::Entry {
                cmd: cmd.to_string(),
                key: k.to_string(),
                value: value.to_string(),
                quoted: true,
                trailing: String::new(),
            });
        }
    }

    pub fn remove(&mut self, key: &str) {
        let (cmd, k) = split_cfg_key(key);
        self.lines.retain(|l| {
            !matches!(l, CfgLine::Entry { cmd: ec, key: ek, .. }
                if ec.eq_ignore_ascii_case(cmd) && ek.eq_ignore_ascii_case(k))
        });
    }

    pub fn render(&self) -> String {
        let mut out = Vec::with_capacity(self.lines.len());
        for l in &self.lines {
            match l {
                CfgLine::Raw(r) => out.push(r.clone()),
                CfgLine::Entry {
                    cmd,
                    key,
                    value,
                    quoted,
                    trailing,
                } => {
                    let val_fmt = if *quoted {
                        format!("\"{value}\"")
                    } else {
                        value.clone()
                    };
                    let mut line = if cmd.is_empty() {
                        format!("{key} {val_fmt}")
                    } else {
                        let key_fmt = if cmd.eq_ignore_ascii_case("bind") {
                            format!("\"{key}\"")
                        } else {
                            key.clone()
                        };
                        format!("{cmd} {key_fmt} {val_fmt}")
                    };
                    if !trailing.is_empty() {
                        line.push(' ');
                        line.push_str(trailing);
                    }
                    out.push(line);
                }
            }
        }
        if out.is_empty() {
            String::new()
        } else {
            let mut s = out.join("\n");
            s.push('\n');
            s
        }
    }
}

// ============================================================================
// 8. Registry (Wine `user.reg`)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
enum RegEntry {
    Kv {
        name: String, // "" represents default `@` value
        raw_value: String,
    },
    Raw(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RegSection {
    path: String,          // e.g. `Software\\Vendor\\App`
    header_suffix: String, // e.g. ` 1700000000`
    entries: Vec<RegEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryDoc {
    preamble: Vec<String>,
    sections: Vec<RegSection>,
}

impl Default for RegistryDoc {
    fn default() -> Self {
        Self {
            preamble: vec!["WINE REGISTRY Version 2".to_string(), ";; All keys relative to REGISTRY\\User\\S-1-5-21-0-0-0-1000".to_string()],
            sections: Vec::new(),
        }
    }
}

fn split_reg_key(key: &str) -> Result<(&str, &str), String> {
    let trimmed = key.trim();
    if let Some((sec, val)) = trimmed.rsplit_once('|') {
        Ok((sec.trim(), val.trim()))
    } else if let Some((sec, val)) = trimmed.rsplit_once('/') {
        Ok((sec.trim(), val.trim()))
    } else {
        Err(format!(
            "Registry key must be 'Section\\\\Path|ValueName' (or '/ValueName'), got {key:?}"
        ))
    }
}

fn wine_escape_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out
}

fn wine_unescape_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn parse_reg_name_and_val(line: &str) -> Option<(String, String)> {
    if let Some(rest) = line.strip_prefix("@=") {
        return Some((String::new(), rest.to_string()));
    }
    let after_q = line.strip_prefix('"')?;
    let mut name = String::new();
    let mut chars = after_q.char_indices();
    while let Some((idx, ch)) = chars.next() {
        if ch == '\\' {
            if let Some((_, next)) = chars.next() {
                name.push(next);
            }
        } else if ch == '"' {
            let rest = &after_q[idx + 1..];
            let val = rest.strip_prefix('=')?;
            return Some((name, val.to_string()));
        } else {
            name.push(ch);
        }
    }
    None
}

fn value_to_registry_raw(v: &Value) -> String {
    match v {
        Value::Bool(b) => format!("dword:{:08x}", u32::from(*b)),
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                format!("dword:{:08x}", u as u32)
            } else if let Some(i) = n.as_i64() {
                format!("dword:{:08x}", i as u32)
            } else {
                format!("\"{}\"", wine_escape_str(&n.to_string()))
            }
        }
        Value::String(s) => {
            if s.starts_with("dword:")
                || s.starts_with("hex:")
                || s.starts_with("hex(")
                || s == "-"
            {
                s.clone()
            } else {
                format!("\"{}\"", wine_escape_str(s))
            }
        }
        Value::Null => "-".to_string(),
        other => format!("\"{}\"", wine_escape_str(&other.to_string())),
    }
}

fn value_to_registry_canonical(v: &Value) -> String {
    value_to_registry_raw(v)
}

fn registry_raw_to_json(raw: &str) -> Value {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        Value::String(wine_unescape_str(inner))
    } else {
        Value::String(trimmed.to_string())
    }
}

fn normalize_reg_section_path(sec: &str) -> String {
    // Wine user.reg stores double backslashes inside `[Path\\To\\Key]`.
    let unescaped = sec.replace("\\\\", "\\");
    unescaped.replace('\\', "\\\\")
}

impl RegistryDoc {
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        let mut preamble = Vec::new();
        let mut sections: Vec<RegSection> = Vec::new();
        let raw_lines: Vec<&str> = text.lines().collect();
        let mut i = 0;
        let mut cur: Option<usize> = None;

        while i < raw_lines.len() {
            let line = raw_lines[i];
            let trimmed = line.trim();
            if trimmed.starts_with('[') && let Some(close) = trimmed.find(']') {
                let path = trimmed[1..close].to_string();
                let header_suffix = trimmed[close + 1..].to_string();
                sections.push(RegSection {
                    path,
                    header_suffix,
                    entries: Vec::new(),
                });
                cur = Some(sections.len() - 1);
                i += 1;
                continue;
            }
            if let Some(idx) = cur {
                if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
                    sections[idx].entries.push(RegEntry::Raw(line.to_string()));
                    i += 1;
                    continue;
                }
                // Handle backslash line continuations (e.g. hex: values).
                let mut combined = line.to_string();
                while combined.trim_end().ends_with('\\') && i + 1 < raw_lines.len() {
                    i += 1;
                    combined.push('\n');
                    combined.push_str(raw_lines[i]);
                }
                if let Some((name, raw_value)) = parse_reg_name_and_val(&combined) {
                    sections[idx].entries.push(RegEntry::Kv { name, raw_value });
                } else {
                    sections[idx].entries.push(RegEntry::Raw(combined));
                }
            } else {
                preamble.push(line.to_string());
            }
            i += 1;
        }
        Ok(Self { preamble, sections })
    }

    pub fn get(&self, key: &str) -> Option<Value> {
        let (sec, name) = split_reg_key(key).ok()?;
        let norm_sec = normalize_reg_section_path(sec);
        let target_name = if name == "@" { "" } else { name };
        let section = self
            .sections
            .iter()
            .find(|s| s.path.eq_ignore_ascii_case(&norm_sec))?;
        let raw = section.entries.iter().find_map(|e| match e {
            RegEntry::Kv { name: en, raw_value } if en.eq_ignore_ascii_case(target_name) => {
                Some(raw_value.as_str())
            }
            _ => None,
        })?;
        // For canonical comparison, compare raw representation (dword:/hex:/quoted).
        if let Some(inner) = raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
            Some(Value::String(format!("\"{inner}\"")))
        } else {
            let _ = registry_raw_to_json(raw);
            Some(Value::String(raw.to_string()))
        }
    }

    pub fn set(&mut self, key: &str, value: &Value) -> Result<(), String> {
        let (sec, name) = split_reg_key(key)?;
        let norm_sec = normalize_reg_section_path(sec);
        let target_name = if name == "@" { "" } else { name };
        let raw_value = value_to_registry_raw(value);
        let idx = if let Some(pos) = self
            .sections
            .iter()
            .position(|s| s.path.eq_ignore_ascii_case(&norm_sec))
        {
            pos
        } else {
            self.sections.push(RegSection {
                path: norm_sec,
                header_suffix: String::new(),
                entries: Vec::new(),
            });
            self.sections.len() - 1
        };
        if let Some(RegEntry::Kv { raw_value: ev, .. }) = self.sections[idx]
            .entries
            .iter_mut()
            .find(|e| matches!(e, RegEntry::Kv { name: en, .. } if en.eq_ignore_ascii_case(target_name)))
        {
            *ev = raw_value;
            return Ok(());
        }
        let entries = &mut self.sections[idx].entries;
        let mut insert_at = entries.len();
        while insert_at > 0 && matches!(&entries[insert_at - 1], RegEntry::Raw(r) if r.trim().is_empty()) {
            insert_at -= 1;
        }
        entries.insert(
            insert_at,
            RegEntry::Kv {
                name: target_name.to_string(),
                raw_value,
            },
        );
        Ok(())
    }

    pub fn remove(&mut self, key: &str) {
        let Ok((sec, name)) = split_reg_key(key) else {
            return;
        };
        let norm_sec = normalize_reg_section_path(sec);
        let target_name = if name == "@" { "" } else { name };
        if let Some(section) = self
            .sections
            .iter_mut()
            .find(|s| s.path.eq_ignore_ascii_case(&norm_sec))
        {
            section.entries.retain(|e| {
                !matches!(e, RegEntry::Kv { name: en, .. } if en.eq_ignore_ascii_case(target_name))
            });
        }
    }

    pub fn render(&self) -> String {
        let mut lines = self.preamble.clone();
        for (i, sec) in self.sections.iter().enumerate() {
            if (i > 0 || !self.preamble.is_empty()) && !lines.last().is_some_and(|l| l.is_empty()) {
                lines.push(String::new());
            }
            lines.push(format!("[{}]{}", sec.path, sec.header_suffix));
            for ent in &sec.entries {
                match ent {
                    RegEntry::Raw(r) => lines.push(r.clone()),
                    RegEntry::Kv { name, raw_value } => {
                        if name.is_empty() {
                            lines.push(format!("@={raw_value}"));
                        } else {
                            lines.push(format!("\"{}\"={raw_value}", wine_escape_str(name)));
                        }
                    }
                }
            }
        }
        if lines.is_empty() {
            String::new()
        } else {
            let mut s = lines.join("\n");
            s.push('\n');
            s
        }
    }
}

/// Convenience helper for converting a key map directly into `Vec<ConfigPatchOp>`.
pub fn ops_from_map(map: &BTreeMap<String, Value>) -> Vec<ConfigPatchOp> {
    map.iter()
        .map(|(k, v)| ConfigPatchOp::Set {
            key: k.clone(),
            value: v.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ini_preserves_comments_spacing_crlf_and_utf8_bom() {
        let raw_text = "\u{feff}# Game config\r\n[Video]\r\nWidth = 1920\r\n; keep comment\r\nHeight = 1080\r\n";
        let out = apply_config_ops(
            ConfigFormat::Ini,
            Some(raw_text.as_bytes()),
            &[
                ConfigPatchOp::Set {
                    key: "Video.Width".into(),
                    value: json!(960),
                },
                ConfigPatchOp::Set {
                    key: "Video.Borderless".into(),
                    value: json!(true),
                },
            ],
        )
        .unwrap();
        assert!(out.starts_with(&[0xEF, 0xBB, 0xBF]), "BOM must be preserved");
        let s = String::from_utf8(out[3..].to_vec()).unwrap();
        assert!(s.contains("\r\n"), "CRLF must be preserved: {s:?}");
        assert!(s.contains("# Game config\r\n"));
        assert!(s.contains("; keep comment\r\n"));
        assert!(s.contains("Width = 960\r\n"), "spacing preserved: {s:?}");
        assert!(s.contains("Borderless = true\r\n"), "new key inherits spacing: {s:?}");
    }

    #[test]
    fn ini_preserves_utf16le_bom() {
        let src = "[Video]\r\nWidth=800\r\n";
        let mut bytes = vec![0xFF, 0xFE];
        for u in src.encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        let out = apply_config_ops(
            ConfigFormat::Ini,
            Some(&bytes),
            &[ConfigPatchOp::Set {
                key: "Video.Width".into(),
                value: json!(1280),
            }],
        )
        .unwrap();
        assert!(out.starts_with(&[0xFF, 0xFE]), "UTF-16LE BOM preserved");
        let doc = ParsedConfigDoc::parse(ConfigFormat::Ini, &out).unwrap();
        assert_eq!(doc.get("Video.Width").unwrap(), Some(json!("1280")));
    }

    #[test]
    fn xml_patches_and_rejects_xxe_doctype_and_custom_entity() {
        let xxe = r#"<?xml version="1.0"?><!DOCTYPE foo [<!ENTITY xxe SYSTEM "file:///etc/passwd">]><cfg><v>&xxe;</v></cfg>"#;
        let err = ParsedConfigDoc::parse(ConfigFormat::Xml, xxe.as_bytes())
            .err()
            .expect("must reject DTD/XXE");
        assert!(err.contains("DOCTYPE") || err.contains("ENTITY"), "got: {err}");

        let entity_only = r#"<cfg><v>&secret;</v></cfg>"#;
        let err2 = ParsedConfigDoc::parse(ConfigFormat::Xml, entity_only.as_bytes())
            .err()
            .expect("must reject custom entity");
        assert!(err2.contains("entity"), "got: {err2}");

        let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<Settings>\r\n  <!-- keep -->\r\n  <Video width=\"1920\">1080</Video>\r\n</Settings>\r\n";
        let out = apply_config_ops(
            ConfigFormat::Xml,
            Some(xml.as_bytes()),
            &[
                ConfigPatchOp::Set {
                    key: "/Settings/Video/@width".into(),
                    value: json!(960),
                },
                ConfigPatchOp::Set {
                    key: "/Settings/Video".into(),
                    value: json!(540),
                },
                ConfigPatchOp::Set {
                    key: "/Settings/Audio/Volume".into(),
                    value: json!(50),
                },
            ],
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("\r\n"), "CRLF preserved: {text:?}");
        assert!(text.contains("<!-- keep -->"), "comment preserved");
        assert!(text.contains("width=\"960\""));
        assert!(text.contains(">540</Video>"));
        assert!(text.contains("<Volume>50</Volume>"));
        let doc = ParsedConfigDoc::parse(ConfigFormat::Xml, text.as_bytes()).unwrap();
        assert_eq!(doc.get("/Settings/Video/@width").unwrap(), Some(json!("960")));
        assert_eq!(doc.get("/Settings/Audio/Volume").unwrap(), Some(json!("50")));
    }

    #[test]
    fn json_rfc6901_escapes_and_array_index() {
        let src = r#"{"a/b":{"m~n":[10,20]},"x":1}"#;
        let out = apply_config_ops(
            ConfigFormat::Json,
            Some(src.as_bytes()),
            &[
                ConfigPatchOp::Set {
                    key: "/a~1b/m~0n/1".into(),
                    value: json!(99),
                },
                ConfigPatchOp::Set {
                    key: "/video/width".into(),
                    value: json!(1280),
                },
                ConfigPatchOp::Remove { key: "/x".into() },
            ],
        )
        .unwrap();
        let doc = ParsedConfigDoc::parse(ConfigFormat::Json, &out).unwrap();
        assert_eq!(doc.get("/a~1b/m~0n/1").unwrap(), Some(json!(99)));
        assert_eq!(doc.get("/video/width").unwrap(), Some(json!(1280)));
        assert_eq!(doc.get("/x").unwrap(), None);

        // Invalid escape sequence rejected.
        assert!(parse_json_pointer("/bad~2escape").is_err());
        assert!(parse_json_pointer("/trailing~").is_err());
    }

    #[test]
    fn toml_preserves_comments_and_crlf() {
        let src = "# top comment\r\n[video]\r\nwidth = 1920 # keep inline\r\nheight = 1080\r\n";
        let out = apply_config_ops(
            ConfigFormat::Toml,
            Some(src.as_bytes()),
            &[
                ConfigPatchOp::Set {
                    key: "video.width".into(),
                    value: json!(960),
                },
                ConfigPatchOp::Set {
                    key: "audio.volume".into(),
                    value: json!(70),
                },
            ],
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("\r\n"), "CRLF preserved");
        assert!(text.contains("# top comment"));
        assert!(text.contains("# keep inline"), "inline comment preserved: {text}");
        let doc = ParsedConfigDoc::parse(ConfigFormat::Toml, text.as_bytes()).unwrap();
        assert_eq!(doc.get("video.width").unwrap(), Some(json!(960)));
        assert_eq!(doc.get("audio.volume").unwrap(), Some(json!(70)));
    }

    #[test]
    fn yaml_preserves_comments_crlf_and_rejects_duplicates() {
        let dup = "a: 1\na: 2\n";
        assert!(
            ParsedConfigDoc::parse(ConfigFormat::Yaml, dup.as_bytes()).is_err(),
            "duplicate YAML keys must be rejected"
        );

        let src = "# header\r\nvideo:\r\n  width: 1920 # screen\r\n  height: 1080\r\n";
        let out = apply_config_ops(
            ConfigFormat::Yaml,
            Some(src.as_bytes()),
            &[
                ConfigPatchOp::Set {
                    key: "video.width".into(),
                    value: json!(960),
                },
                ConfigPatchOp::Set {
                    key: "video.fullscreen".into(),
                    value: json!(false),
                },
                ConfigPatchOp::Set {
                    key: "audio.master".into(),
                    value: json!(0.5),
                },
            ],
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("\r\n"), "CRLF preserved");
        assert!(text.contains("# header"));
        assert!(text.contains("# screen"), "inline comment preserved: {text}");
        let doc = ParsedConfigDoc::parse(ConfigFormat::Yaml, text.as_bytes()).unwrap();
        assert_eq!(doc.get("video.width").unwrap(), Some(json!(960)));
        assert_eq!(doc.get("video.fullscreen").unwrap(), Some(json!(false)));
        assert_eq!(doc.get("audio.master").unwrap(), Some(json!(0.5)));
    }

    #[test]
    fn vdf_roundtrip_escapes_comments_and_depth_limit() {
        let src = "// Valve config\r\n\"UserLocalConfigStore\"\r\n{\r\n\t\"Software\"\r\n\t{\r\n\t\t\"Name\"\t\t\"Player\\\"One\\\"\"\r\n\t}\r\n}\r\n";
        let out = apply_config_ops(
            ConfigFormat::Vdf,
            Some(src.as_bytes()),
            &[
                ConfigPatchOp::Set {
                    key: "UserLocalConfigStore.Software.Name".into(),
                    value: json!("Seat1"),
                },
                ConfigPatchOp::Set {
                    key: "UserLocalConfigStore.Software.LAN".into(),
                    value: json!("1"),
                },
            ],
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("\r\n"), "CRLF preserved");
        assert!(text.contains("// Valve config"));
        let doc = ParsedConfigDoc::parse(ConfigFormat::Vdf, text.as_bytes()).unwrap();
        assert_eq!(
            doc.get("userlocalconfigstore.software.name").unwrap(),
            Some(json!("Seat1"))
        );
        assert_eq!(
            doc.get("UserLocalConfigStore.Software.LAN").unwrap(),
            Some(json!("1"))
        );

        let deep = "\"a\" { ".repeat(80) + &"}".repeat(80);
        assert!(ParsedConfigDoc::parse(ConfigFormat::Vdf, deep.as_bytes()).is_err());
    }

    #[test]
    fn cfg_source_preserves_comments_quoting_and_bind() {
        let src = "// Source cfg\r\ncl_fov 90\r\nname \"Old\"\r\nbind \"SPACE\" \"+jump\"\r\n";
        let out = apply_config_ops(
            ConfigFormat::Cfg,
            Some(src.as_bytes()),
            &[
                ConfigPatchOp::Set {
                    key: "cl_fov".into(),
                    value: json!(105),
                },
                ConfigPatchOp::Set {
                    key: "name".into(),
                    value: json!("Seat 2"),
                },
                ConfigPatchOp::Set {
                    key: "bind.SPACE".into(),
                    value: json!("+duck"),
                },
                ConfigPatchOp::Set {
                    key: "setinfo.rate".into(),
                    value: json!(128000),
                },
            ],
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("\r\n"));
        assert!(text.contains("// Source cfg"));
        assert!(text.contains("cl_fov 105\r\n"), "unquoted style preserved: {text}");
        assert!(text.contains("name \"Seat 2\"\r\n"), "quoted style preserved");
        assert!(text.contains("bind \"SPACE\" \"+duck\"\r\n"));
        assert!(text.contains("setinfo rate \"128000\"\r\n"));
    }

    #[test]
    fn registry_wine_user_reg_preserves_header_timestamp_and_types() {
        let src = "WINE REGISTRY Version 2\n;; comment\n\n[Software\\\\Demo\\\\Video] 1700000000\n#time=1da123456789000\n\"Width\"=dword:00000780\n\"Blob\"=hex:01,02,\\\n  03,04\n@=\"DefaultVal\"\n";
        let out = apply_config_ops(
            ConfigFormat::Registry,
            Some(src.as_bytes()),
            &[
                ConfigPatchOp::Set {
                    key: "Software\\Demo\\Video|Width".into(),
                    value: json!(960),
                },
                ConfigPatchOp::Set {
                    key: "Software\\Demo\\Video|Title".into(),
                    value: json!("Split"),
                },
                ConfigPatchOp::Set {
                    key: "Software\\Demo\\Video|@".into(),
                    value: json!("NewDefault"),
                },
            ],
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("WINE REGISTRY Version 2"));
        assert!(text.contains("[Software\\\\Demo\\\\Video] 1700000000"));
        assert!(text.contains("#time=1da123456789000"));
        assert!(text.contains("\"Blob\"=hex:01,02,\\\n  03,04"), "multiline hex preserved: {text}");
        assert!(text.contains("\"Width\"=dword:000003c0"), "960 == 0x3c0: {text}");
        assert!(text.contains("\"Title\"=\"Split\""));
        assert!(text.contains("@=\"NewDefault\""));
        let doc = ParsedConfigDoc::parse(ConfigFormat::Registry, text.as_bytes()).unwrap();
        assert_eq!(
            doc.get("Software\\Demo\\Video|Width").unwrap(),
            Some(json!("dword:000003c0"))
        );
    }

    #[test]
    fn entries_enumerates_leaf_keys_for_all_formats() {
        let ini = ParsedConfigDoc::parse(
            ConfigFormat::Ini,
            b"[Video]\nWidth=1920\nHeight=1080\n",
        )
        .unwrap();
        assert_eq!(
            ini.entries().unwrap(),
            BTreeMap::from([
                ("Video.Height".to_string(), json!("1080")),
                ("Video.Width".to_string(), json!("1920")),
            ])
        );

        let json_doc = ParsedConfigDoc::parse(
            ConfigFormat::Json,
            br#"{"a": {"b": 1}, "arr": [true, 2]}"#,
        )
        .unwrap();
        assert_eq!(
            json_doc.entries().unwrap(),
            BTreeMap::from([
                ("/a/b".to_string(), json!(1)),
                ("/arr/0".to_string(), json!(true)),
                ("/arr/1".to_string(), json!(2)),
            ])
        );

        let toml_doc = ParsedConfigDoc::parse(
            ConfigFormat::Toml,
            b"[video]\nwidth = 1920\nfullscreen = true\n",
        )
        .unwrap();
        assert_eq!(
            toml_doc.entries().unwrap(),
            BTreeMap::from([
                ("/video/fullscreen".to_string(), json!(true)),
                ("/video/width".to_string(), json!(1920)),
            ])
        );

        let yaml_doc = ParsedConfigDoc::parse(
            ConfigFormat::Yaml,
            b"video:\n  width: 1920\n",
        )
        .unwrap();
        assert_eq!(
            yaml_doc.entries().unwrap(),
            BTreeMap::from([("/video/width".to_string(), json!(1920))])
        );

        let vdf_doc = ParsedConfigDoc::parse(
            ConfigFormat::Vdf,
            b"\"root\"\n{\n\t\"width\"\t\t\"1920\"\n}\n",
        )
        .unwrap();
        assert_eq!(
            vdf_doc.entries().unwrap(),
            BTreeMap::from([("/root/width".to_string(), json!("1920"))])
        );

        let cfg_doc = ParsedConfigDoc::parse(ConfigFormat::Cfg, b"bind \"1\" \"attack\"\nrate \"128000\"\n").unwrap();
        assert_eq!(
            cfg_doc.entries().unwrap(),
            BTreeMap::from([
                ("bind.1".to_string(), json!("attack")),
                ("rate".to_string(), json!("128000")),
            ])
        );

        let reg_doc = ParsedConfigDoc::parse(
            ConfigFormat::Registry,
            b"WINE REGISTRY Version 2\n\n[Software\\\\Demo\\\\Video]\n\"Width\"=dword:00000780\n@=\"Default\"\n",
        )
        .unwrap();
        assert_eq!(
            reg_doc.entries().unwrap(),
            BTreeMap::from([
                (
                    "Software\\\\Demo\\\\Video|Width".to_string(),
                    json!("dword:00000780"),
                ),
                (
                    "Software\\\\Demo\\\\Video|@".to_string(),
                    json!("\"Default\""),
                ),
            ])
        );

        let xml_doc = ParsedConfigDoc::parse(
            ConfigFormat::Xml,
            b"<config><video width=\"1920\">1080</video></config>",
        )
        .unwrap();
        assert_eq!(
            xml_doc.entries().unwrap(),
            BTreeMap::from([
                ("/config/video".to_string(), json!("1080")),
                ("/config/video/@width".to_string(), json!("1920")),
            ])
        );
    }
}
