// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Static `oxc_parser` AST extraction for Nucleus / Janus handlers.
//! **No JavaScript is ever executed**: only literal `Game.*` assignments,
//! `Game.*` / `Janus.*` calls and function hooks are recorded; everything
//! else becomes a `MIGRATION_NOTES.md` entry.
//!
//! Note: `oxc_ast` 0.164 `INHERIT` variants are flattened into the
//! parent enum (e.g. `Argument::StringLiteral`), so this walker works on
//! the underlying structs (`AssignmentExpression`, `CallExpression`, ...)
//! rather than on `Expression` wrappers.

use std::collections::BTreeMap;

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, ArrayExpression, ArrayExpressionElement, AssignmentExpression, ArrowFunctionBody,
    ArrowFunctionExpression, BinaryExpression, CallExpression, ComputedMemberExpression,
    Expression, Function, ObjectExpression, ObjectPropertyKind, PropertyKey, Statement,
    StaticMemberExpression, UnaryExpression,
};
use oxc_parser::Source;
use oxc_span::SourceType;
use oxc_syntax::operator::{AssignmentOperator, UnaryOperator};

use crate::error::ImportError;

#[derive(Debug, Clone, PartialEq)]
pub enum JsValue {
    String(String),
    Bool(bool),
    Int(i64),
    Float(f64),
    Null,
    Array(Vec<JsValue>),
    Object(BTreeMap<String, JsValue>),
}

impl JsValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            JsValue::String(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            JsValue::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_int(&self) -> Option<i64> {
        match self {
            JsValue::Int(n) => Some(*n),
            JsValue::Float(f) if f.fract() == 0.0 => Some(*f as i64),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&[JsValue]> {
        match self {
            JsValue::Array(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_object(&self) -> Option<&BTreeMap<String, JsValue>> {
        match self {
            JsValue::Object(o) => Some(o),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct JsCall {
    /// Dotted callee path, e.g. `Game.play` or `Janus.addOption`.
    pub path: String,
    /// Literal object arguments, in call order (`None` for non-object args).
    pub arg_objects: Vec<Option<BTreeMap<String, JsValue>>>,
    /// First argument when it is a string literal (e.g. `Janus.addOption` id).
    pub first_arg_string: Option<String>,
    pub arg_count: usize,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct JsExtract {
    /// Last-wins `Game.*` literal assignments, keyed by full dotted path.
    pub assignments: BTreeMap<String, JsValue>,
    /// `Game.*` / `Janus.*` calls (hooks and helpers).
    pub calls: Vec<JsCall>,
    /// Function-valued `Game.*` assignments (lifecycle hooks).
    pub hooks: Vec<String>,
    /// `Game.*` assignments whose right-hand side is not a literal.
    pub non_literal: Vec<String>,
    /// Other named function declarations.
    pub functions: Vec<String>,
    /// First element of the array returned by `Game.buildCommand` (Janus),
    /// reduced to its basename (e.g. `7DaysToDie.x86_64`).
    pub build_command_exe: Option<String>,
}

pub fn parse_js(source: &str, file_name: &str) -> Result<JsExtract, ImportError> {
    let allocator = Allocator::default();
    let source_type = SourceType::from_path(file_name).unwrap_or_else(|_| SourceType::default());
    let ret = Source::from_str(source, source_type, &allocator).parse();
    if ret.fatal_error {
        return Err(ImportError::Parse(format!(
            "fatal parse error in {file_name}"
        )));
    }
    if !ret.diagnostics.is_empty() {
        return Err(ImportError::Parse(format!(
            "parse diagnostics in {file_name}: {} error(s)",
            ret.diagnostics.len()
        )));
    }
    let mut walker = Walker::default();
    for stmt in &ret.program.body {
        walker.visit_stmt(stmt);
    }
    Ok(walker.extract)
}

#[derive(Default)]
struct Walker {
    extract: JsExtract,
}

impl Walker {
    fn visit_stmt(&mut self, stmt: &Statement) {
        match stmt {
            Statement::ExpressionStatement(s) => self.visit_expr(&s.expression),
            Statement::BlockStatement(s) => {
                for inner in &s.body {
                    self.visit_stmt(inner);
                }
            }
            Statement::IfStatement(s) => {
                self.visit_expr(&s.test);
                self.visit_stmt(&s.consequent);
                if let Some(alt) = &s.alternate {
                    self.visit_stmt(alt);
                }
            }
            Statement::WhileStatement(s) => {
                self.visit_expr(&s.test);
                self.visit_stmt(&s.body);
            }
            Statement::DoWhileStatement(s) => {
                self.visit_expr(&s.test);
                self.visit_stmt(&s.body);
            }
            Statement::ForStatement(s) => {
                if let Some(oxc_ast::ast::ForStatementInit::VariableDeclaration(d)) = &s.init {
                    self.visit_var_decl(d);
                }
                if let Some(test) = &s.test {
                    self.visit_expr(test);
                }
                if let Some(update) = &s.update {
                    self.visit_expr(update);
                }
                self.visit_stmt(&s.body);
            }
            Statement::ForInStatement(s) => {
                self.visit_expr(&s.right);
                self.visit_stmt(&s.body);
            }
            Statement::ForOfStatement(s) => {
                self.visit_expr(&s.right);
                self.visit_stmt(&s.body);
            }
            Statement::ReturnStatement(s) => {
                if let Some(arg) = &s.argument {
                    self.visit_expr(arg);
                }
            }
            Statement::ThrowStatement(s) => self.visit_expr(&s.argument),
            Statement::TryStatement(s) => {
                for stmt in &s.block.body {
                    self.visit_stmt(stmt);
                }
                if let Some(handler) = &s.handler {
                    for stmt in &handler.body.body {
                        self.visit_stmt(stmt);
                    }
                }
                if let Some(finalizer) = &s.finalizer {
                    for stmt in &finalizer.body {
                        self.visit_stmt(stmt);
                    }
                }
            }
            Statement::SwitchStatement(s) => {
                self.visit_expr(&s.discriminant);
                for case in &s.cases {
                    if let Some(test) = &case.test {
                        self.visit_expr(test);
                    }
                    for stmt in &case.consequent {
                        self.visit_stmt(stmt);
                    }
                }
            }
            Statement::LabeledStatement(s) => self.visit_stmt(&s.body),
            Statement::VariableDeclaration(d) => {
                self.visit_var_decl(d);
            }
            Statement::FunctionDeclaration(f) => {
                if let Some(id) = &f.id {
                    self.extract.functions.push(id.name.as_str().to_string());
                }
                if let Some(body) = &f.body {
                    for stmt in &body.statements {
                        self.visit_stmt(stmt);
                    }
                }
            }
            _ => {}
        }
    }

    fn visit_var_decl(&mut self, decl: &oxc_ast::ast::VariableDeclaration) {
        for declarator in &decl.declarations {
            if let Some(init) = &declarator.init {
                self.visit_expr(init);
            }
        }
    }

    fn visit_expr(&mut self, expr: &Expression) {
        match expr {
            Expression::AssignmentExpression(a) => self.visit_assignment(a),
            Expression::CallExpression(c) => self.visit_call(c),
            Expression::FunctionExpression(f) => self.visit_function(f),
            Expression::ArrowFunctionExpression(a) => self.visit_arrow(a),
            Expression::BinaryExpression(b) => self.visit_binary(b),
            Expression::UnaryExpression(u) => self.visit_expr(&u.argument),
            Expression::LogicalExpression(l) => {
                self.visit_expr(&l.left);
                self.visit_expr(&l.right);
            }
            Expression::ConditionalExpression(c) => {
                self.visit_expr(&c.test);
                self.visit_expr(&c.consequent);
                self.visit_expr(&c.alternate);
            }
            Expression::SequenceExpression(s) => {
                for e in &s.expressions {
                    self.visit_expr(e);
                }
            }
            Expression::ParenthesizedExpression(p) => self.visit_expr(&p.expression),
            Expression::StaticMemberExpression(m) => self.visit_expr(&m.object),
            Expression::ComputedMemberExpression(m) => {
                self.visit_expr(&m.object);
                self.visit_expr(&m.expression);
            }
            Expression::ObjectExpression(o) => self.visit_object(o),
            Expression::ArrayExpression(a) => self.visit_array(a),
            _ => {}
        }
    }

    fn visit_function(&mut self, f: &Function) {
        if let Some(body) = &f.body {
            for stmt in &body.statements {
                self.visit_stmt(stmt);
            }
        }
    }

    fn visit_arrow(&mut self, a: &ArrowFunctionExpression) {
        match &a.body {
            ArrowFunctionBody::FunctionBody(body) => {
                for stmt in &body.statements {
                    self.visit_stmt(stmt);
                }
            }
            _ => {
                // Expression-valued body: only specific variants can hide
                // assignments/calls; delegate via the expression helpers.
                self.visit_arrow_body_expr(&a.body);
            }
        }
    }

    fn visit_arrow_body_expr(&mut self, body: &ArrowFunctionBody) {
        match body {
            ArrowFunctionBody::AssignmentExpression(a) => self.visit_assignment(a),
            ArrowFunctionBody::CallExpression(c) => self.visit_call(c),
            ArrowFunctionBody::FunctionExpression(f) => self.visit_function(f),
            ArrowFunctionBody::ArrowFunctionExpression(a) => self.visit_arrow(a),
            ArrowFunctionBody::BinaryExpression(b) => self.visit_binary(b),
            ArrowFunctionBody::UnaryExpression(u) => self.visit_expr(&u.argument),
            ArrowFunctionBody::LogicalExpression(l) => {
                self.visit_expr(&l.left);
                self.visit_expr(&l.right);
            }
            ArrowFunctionBody::ConditionalExpression(c) => {
                self.visit_expr(&c.test);
                self.visit_expr(&c.consequent);
                self.visit_expr(&c.alternate);
            }
            ArrowFunctionBody::SequenceExpression(s) => {
                for e in &s.expressions {
                    self.visit_expr(e);
                }
            }
            ArrowFunctionBody::ParenthesizedExpression(p) => self.visit_expr(&p.expression),
            ArrowFunctionBody::StaticMemberExpression(m) => self.visit_expr(&m.object),
            ArrowFunctionBody::ComputedMemberExpression(m) => {
                self.visit_expr(&m.object);
                self.visit_expr(&m.expression);
            }
            ArrowFunctionBody::ObjectExpression(o) => self.visit_object(o),
            ArrowFunctionBody::ArrayExpression(a) => self.visit_array(a),
            _ => {}
        }
    }

    fn visit_binary(&mut self, b: &BinaryExpression) {
        self.visit_expr(&b.left);
        self.visit_expr(&b.right);
    }

    fn visit_assignment(&mut self, a: &AssignmentExpression) {
        let path = target_path(&a.left);
        let is_game = path.as_deref().is_some_and(|p| p.starts_with("Game."));
        if is_game && a.operator == AssignmentOperator::Assign {
            let joined = path.as_deref().unwrap();
            match &a.right {
                Expression::FunctionExpression(_) | Expression::ArrowFunctionExpression(_) => {
                    if joined == "Game.buildCommand"
                        && let Some(exe) = build_command_exe(&a.right)
                    {
                        self.extract.build_command_exe = Some(exe);
                    }
                    self.extract.hooks.push(joined.to_string());
                }
                _ => match literal_value(&a.right) {
                    Some(value) => {
                        self.extract.assignments.insert(joined.to_string(), value);
                    }
                    None => self.extract.non_literal.push(joined.to_string()),
                },
            }
        } else if is_game
            && let Some(p) = &path
        {
            self.extract.non_literal.push(p.clone());
        }
        self.visit_expr(&a.right);
    }

    fn visit_call(&mut self, c: &CallExpression) {
        if let Some(path) = dotted_path(&c.callee)
            && (path.starts_with("Game.") || path.starts_with("Janus."))
        {
            let arg_objects: Vec<Option<BTreeMap<String, JsValue>>> = c
                .arguments
                .iter()
                .map(|arg| literal_from_argument(arg).and_then(|v| v.as_object().cloned()))
                .collect();
            let first_arg_string = c
                .arguments
                .first()
                .and_then(|arg| literal_from_argument(arg).and_then(|v| v.as_str().map(str::to_string)));
            self.extract.calls.push(JsCall {
                path,
                arg_objects,
                first_arg_string,
                arg_count: c.arguments.len(),
            });
        }
        for arg in &c.arguments {
            self.visit_argument(arg);
        }
    }

    fn visit_argument(&mut self, arg: &Argument) {
        match arg {
            Argument::SpreadElement(s) => self.visit_expr(&s.argument),
            Argument::AssignmentExpression(a) => self.visit_assignment(a),
            Argument::CallExpression(c) => self.visit_call(c),
            Argument::FunctionExpression(f) => self.visit_function(f),
            Argument::ArrowFunctionExpression(a) => self.visit_arrow(a),
            Argument::BinaryExpression(b) => self.visit_binary(b),
            Argument::UnaryExpression(u) => self.visit_expr(&u.argument),
            Argument::LogicalExpression(l) => {
                self.visit_expr(&l.left);
                self.visit_expr(&l.right);
            }
            Argument::ConditionalExpression(c) => {
                self.visit_expr(&c.test);
                self.visit_expr(&c.consequent);
                self.visit_expr(&c.alternate);
            }
            Argument::SequenceExpression(s) => {
                for e in &s.expressions {
                    self.visit_expr(e);
                }
            }
            Argument::ParenthesizedExpression(p) => self.visit_expr(&p.expression),
            Argument::StaticMemberExpression(m) => self.visit_expr(&m.object),
            Argument::ComputedMemberExpression(m) => {
                self.visit_expr(&m.object);
                self.visit_expr(&m.expression);
            }
            Argument::ObjectExpression(o) => self.visit_object(o),
            Argument::ArrayExpression(a) => self.visit_array(a),
            _ => {}
        }
    }

    fn visit_object(&mut self, o: &ObjectExpression) {
        for prop in &o.properties {
            match prop {
                ObjectPropertyKind::ObjectProperty(p) => self.visit_expr(&p.value),
                ObjectPropertyKind::MethodProperty(m) => self.visit_function(&m.value),
                ObjectPropertyKind::SpreadProperty(s) => self.visit_expr(&s.argument),
            }
        }
    }

    fn visit_array(&mut self, a: &ArrayExpression) {
        for el in &a.elements {
            self.visit_array_element(el);
        }
    }

    fn visit_array_element(&mut self, el: &ArrayExpressionElement) {
        match el {
            ArrayExpressionElement::SpreadElement(s) => self.visit_expr(&s.argument),
            ArrayExpressionElement::Elision(_) => {}
            ArrayExpressionElement::AssignmentExpression(a) => self.visit_assignment(a),
            ArrayExpressionElement::CallExpression(c) => self.visit_call(c),
            ArrayExpressionElement::FunctionExpression(f) => self.visit_function(f),
            ArrayExpressionElement::ArrowFunctionExpression(a) => self.visit_arrow(a),
            ArrayExpressionElement::BinaryExpression(b) => self.visit_binary(b),
            ArrayExpressionElement::UnaryExpression(u) => self.visit_expr(&u.argument),
            ArrayExpressionElement::LogicalExpression(l) => {
                self.visit_expr(&l.left);
                self.visit_expr(&l.right);
            }
            ArrayExpressionElement::ConditionalExpression(c) => {
                self.visit_expr(&c.test);
                self.visit_expr(&c.consequent);
                self.visit_expr(&c.alternate);
            }
            ArrayExpressionElement::SequenceExpression(s) => {
                for e in &s.expressions {
                    self.visit_expr(e);
                }
            }
            ArrayExpressionElement::ParenthesizedExpression(p) => self.visit_expr(&p.expression),
            ArrayExpressionElement::StaticMemberExpression(m) => self.visit_expr(&m.object),
            ArrayExpressionElement::ComputedMemberExpression(m) => {
                self.visit_expr(&m.object);
                self.visit_expr(&m.expression);
            }
            ArrayExpressionElement::ObjectExpression(o) => self.visit_object(o),
            ArrayExpressionElement::ArrayExpression(a) => self.visit_array(a),
            _ => {}
        }
    }
}

fn target_path(target: &oxc_ast::ast::AssignmentTarget) -> Option<String> {
    match target {
        oxc_ast::ast::AssignmentTarget::StaticMemberExpression(m) => dotted_path_member(m),
        oxc_ast::ast::AssignmentTarget::ComputedMemberExpression(m) => computed_path(m),
        _ => None,
    }
}

fn computed_path(m: &ComputedMemberExpression) -> Option<String> {
    let base = dotted_path(&m.object)?;
    match literal_value(&m.expression) {
        Some(JsValue::String(s)) => Some(format!("{base}.{s}")),
        Some(JsValue::Int(n)) => Some(format!("{base}[{n}]")),
        _ => None,
    }
}

fn dotted_path(expr: &Expression) -> Option<String> {
    match expr {
        Expression::Identifier(id) => Some(id.name.as_str().to_string()),
        Expression::StaticMemberExpression(m) => {
            let base = dotted_path(&m.object)?;
            Some(format!("{}.{}", base, m.property.name.as_str()))
        }
        Expression::ComputedMemberExpression(m) => computed_path(m),
        _ => None,
    }
}

fn dotted_path_member(m: &StaticMemberExpression) -> Option<String> {
    let base = dotted_path(&m.object)?;
    Some(format!("{}.{}", base, m.property.name.as_str()))
}

fn key_name(key: &PropertyKey) -> Option<String> {
    match key {
        PropertyKey::StaticIdentifier(id) => Some(id.name.as_str().to_string()),
        PropertyKey::StaticStringLiteral(s) => s.value.as_str().map(str::to_string),
        PropertyKey::StaticNumericLiteral(n) => n.raw.map(|r| r.as_str().to_string()),
        _ => None,
    }
}

fn basename_after_slash(text: &str) -> Option<String> {
    let base = text.rsplit('/').next().unwrap_or(text).trim();
    if base.is_empty() || base.starts_with("${") {
        None
    } else {
        Some(base.to_string())
    }
}

/// First element of a `return [ ... ]` array in `Game.buildCommand`, as a
/// basename (handles `` `${ctx.gameDir}/foo.exe` `` templates and strings).
fn build_command_exe(right: &Expression) -> Option<String> {
    match right {
        Expression::FunctionExpression(f) => {
            let body = f.body.as_ref()?;
            for stmt in &body.statements {
                if let Statement::ReturnStatement(r) = stmt
                    && let Some(Expression::ArrayExpression(a)) = &r.argument
                {
                    return first_array_basename(a);
                }
            }
            None
        }
        Expression::ArrowFunctionExpression(a) => match &a.body {
            ArrowFunctionBody::FunctionBody(body) => {
                for stmt in &body.statements {
                    if let Statement::ReturnStatement(r) = stmt
                        && let Some(Expression::ArrayExpression(arr)) = &r.argument
                    {
                        return first_array_basename(arr);
                    }
                }
                None
            }
            ArrowFunctionBody::ArrayExpression(a) => first_array_basename(a),
            _ => None,
        },
        _ => None,
    }
}

fn first_array_basename(a: &ArrayExpression) -> Option<String> {
    let first = a.elements.first()?;
    match first {
        ArrayExpressionElement::StringLiteral(s) => {
            let text = s.value.as_str()?;
            basename_after_slash(text)
        }
        ArrayExpressionElement::TemplateLiteral(t) => {
            let joined: String = t.quasis.iter().map(|q| q.value.raw.as_str()).collect();
            basename_after_slash(&joined)
        }
        _ => None,
    }
}

fn literal_string(s: &oxc_ast::ast::StringLiteral) -> Option<JsValue> {
    s.value.as_str().map(|v| JsValue::String(v.to_string()))
}

fn literal_numeric(n: &oxc_ast::ast::NumericLiteral) -> JsValue {
    if n.value.fract() == 0.0 && n.value.abs() < 9.0e15 {
        JsValue::Int(n.value as i64)
    } else {
        JsValue::Float(n.value)
    }
}

fn literal_array(a: &ArrayExpression) -> Option<JsValue> {
    let mut items = Vec::new();
    for el in &a.elements {
        match el {
            ArrayExpressionElement::StringLiteral(s) => items.push(literal_string(s)?),
            ArrayExpressionElement::BooleanLiteral(b) => items.push(JsValue::Bool(b.value)),
            ArrayExpressionElement::NullLiteral(_) => items.push(JsValue::Null),
            ArrayExpressionElement::NumericLiteral(n) => items.push(literal_numeric(n)),
            ArrayExpressionElement::ArrayExpression(inner) => items.push(literal_array(inner)?),
            ArrayExpressionElement::ObjectExpression(o) => items.push(literal_object(o)?),
            ArrayExpressionElement::UnaryExpression(u) => {
                items.push(literal_neg(u)?);
            }
            ArrayExpressionElement::ParenthesizedExpression(p) => items.push(literal_value(&p.expression)?),
            _ => return None,
        }
    }
    Some(JsValue::Array(items))
}

fn literal_object(o: &ObjectExpression) -> Option<JsValue> {
    let mut map = BTreeMap::new();
    for prop in &o.properties {
        match prop {
            ObjectPropertyKind::ObjectProperty(p) if !p.shorthand => {
                let key = key_name(&p.key)?;
                map.insert(key, literal_value(&p.value)?);
            }
            _ => return None,
        }
    }
    Some(JsValue::Object(map))
}

fn literal_neg(u: &UnaryExpression) -> Option<JsValue> {
    if u.operator != UnaryOperator::UnaryNegation {
        return None;
    }
    match literal_value(&u.argument)? {
        JsValue::Int(n) => Some(JsValue::Int(-n)),
        JsValue::Float(f) => Some(JsValue::Float(-f)),
        _ => None,
    }
}

fn literal_from_argument(arg: &Argument) -> Option<JsValue> {
    match arg {
        Argument::StringLiteral(s) => literal_string(s),
        Argument::BooleanLiteral(b) => Some(JsValue::Bool(b.value)),
        Argument::NullLiteral(_) => Some(JsValue::Null),
        Argument::NumericLiteral(n) => Some(literal_numeric(n)),
        Argument::ArrayExpression(a) => literal_array(a),
        Argument::ObjectExpression(o) => literal_object(o),
        Argument::UnaryExpression(u) => literal_neg(u),
        Argument::ParenthesizedExpression(p) => literal_value(&p.expression),
        _ => None,
    }
}

fn literal_value(expr: &Expression) -> Option<JsValue> {
    match expr {
        Expression::StringLiteral(s) => literal_string(s),
        Expression::BooleanLiteral(b) => Some(JsValue::Bool(b.value)),
        Expression::NullLiteral(_) => Some(JsValue::Null),
        Expression::NumericLiteral(n) => Some(literal_numeric(n)),
        Expression::UnaryExpression(u) => literal_neg(u),
        Expression::ArrayExpression(a) => literal_array(a),
        Expression::ObjectExpression(o) => literal_object(o),
        Expression::ParenthesizedExpression(p) => literal_value(&p.expression),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_game_literals_and_hooks() {
        let src = r#"
            Game.ExecutableName = "Borderlands3.exe";
            Game.SteamID = "397540";
            Game.UseGoldberg = true;
            Game.MaxPlayers = 4;
            Game.StartArguments = "-windowed";
            Game.play = function (ctx) { ctx.gameArgs.push("-screen-fullscreen", "0"); };
            Game.Dynamic = someVar + 1;
        "#;
        let extract = parse_js(src, "demo.js").expect("parse");
        assert_eq!(
            extract.assignments["Game.ExecutableName"],
            JsValue::String("Borderlands3.exe".to_string())
        );
        assert_eq!(extract.assignments["Game.UseGoldberg"], JsValue::Bool(true));
        assert_eq!(extract.assignments["Game.MaxPlayers"], JsValue::Int(4));
        assert!(extract.hooks.contains(&"Game.play".to_string()));
        assert!(extract.non_literal.contains(&"Game.Dynamic".to_string()));
    }

    #[test]
    fn extracts_janus_calls_and_options() {
        let src = r#"
            Game.appid = 632360;
            Game.goldbergInvites = true;
            Game.unityUiScale = true;
            Game.resizeGame = "unity";
            Janus.addOption("uiScale", { label: "UI scale", type: "choice", choices: ["auto", "1.0"], default: "auto" });
        "#;
        let extract = parse_js(src, "demo.js").expect("parse");
        assert_eq!(extract.assignments["Game.appid"], JsValue::Int(632360));
        assert_eq!(extract.assignments["Game.resizeGame"], JsValue::String("unity".to_string()));
        assert_eq!(extract.calls.len(), 1);
        assert_eq!(extract.calls[0].path, "Janus.addOption");
        assert_eq!(extract.calls[0].arg_objects.len(), 2);
        assert!(extract.calls[0].arg_objects[1].is_some());
        assert_eq!(extract.calls[0].first_arg_string.as_deref(), Some("uiScale"));
    }

    #[test]
    fn rejects_syntax_errors() {
        assert!(parse_js("Game.ExecutableName = ", "bad.js").is_err());
    }
}
