//! Compile-time evaluation, macros, `quote` splicing, generators, and
//! reflection (WP-2.8, WP-2.9, WP-6.7).
//!
//! Defines [`ComptimeEvaluator`] so `hidl-compiler` remains acyclic and never
//! depends on `hidl-runtime`. A pure constant fallback ([`PureEvaluator`]) is
//! included for standalone compilation; `hidl-cli` and `hidl-services` plug in
//! a VM-backed implementation.

use crate::stage::Budget;
use hidl_syntax::Span;
use std::collections::{BTreeMap, HashMap};

/// Serializable value produced by a [`ComptimeEvaluator`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ComptimeValue {
    Unit,
    Null,
    Bool(bool),
    Int(i64),
    F64Bits(u64),
    Text(String),
    List(Vec<ComptimeValue>),
    Object(Vec<(String, ComptimeValue)>),
}

impl ComptimeValue {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn to_source(&self) -> String {
        match self {
            Self::Unit | Self::Null => "null".into(),
            Self::Bool(b) => b.to_string(),
            Self::Int(n) => n.to_string(),
            Self::F64Bits(b) => format!("{:?}", f64::from_bits(*b)),
            Self::Text(s) => format!("{s:?}"),
            Self::List(items) => format!(
                "[{}]",
                items
                    .iter()
                    .map(Self::to_source)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::Object(fields) => format!(
                "{{{}}}",
                fields
                    .iter()
                    .map(|(k, v)| format!("{k}: {}", v.to_source()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

/// Read-only declared inputs and mutable local bindings for a comptime run.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ComptimeContext {
    pub config: BTreeMap<String, ComptimeValue>,
    pub target: BTreeMap<String, ComptimeValue>,
    pub profile: String,
    pub bindings: BTreeMap<String, ComptimeValue>,
    pub budget: Budget,
    pub steps_used: u64,
    pub hygiene_counter: u64,
}

impl Default for ComptimeContext {
    fn default() -> Self {
        Self {
            config: BTreeMap::new(),
            target: BTreeMap::new(),
            profile: "Debug".into(),
            bindings: BTreeMap::new(),
            budget: Budget::default(),
            steps_used: 0,
            hygiene_counter: 0,
        }
    }
}

impl ComptimeContext {
    /// Generate a hygienic identifier unique to the current expansion context.
    pub fn fresh_ident(&mut self, base: &str) -> String {
        self.hygiene_counter += 1;
        format!("__hidl_{base}_{}", self.hygiene_counter)
    }

    /// Look up a dotted path such as `config.foo`, `target.os`, or `profile.name`.
    pub fn lookup_path(&self, path: &str) -> Option<ComptimeValue> {
        if let Some(rest) = path.strip_prefix("config.") {
            return self.config.get(rest).cloned();
        }
        if let Some(rest) = path.strip_prefix("target.") {
            return self.target.get(rest).cloned();
        }
        if path == "profile.name" || path == "profile" {
            return Some(ComptimeValue::Text(self.profile.clone()));
        }
        self.bindings.get(path).cloned()
    }

    /// Charge one step against the sandbox budget.
    pub fn charge_step(&mut self) -> Result<(), String> {
        self.steps_used = self.steps_used.saturating_add(1);
        if self.steps_used > self.budget.steps {
            Err("C001 comptime step budget exceeded".into())
        } else {
            Ok(())
        }
    }
}

/// Pluggable evaluator interface for `comptime` expressions and blocks.
///
/// Implementations run inside a sandbox with read-only declared inputs, step
/// budgets, and memory caps.
pub trait ComptimeEvaluator {
    fn eval_expr(
        &mut self,
        expr_src: &str,
        ctx: &ComptimeContext,
    ) -> Result<ComptimeValue, String>;
    fn eval_block(
        &mut self,
        block_src: &str,
        ctx: &mut ComptimeContext,
    ) -> Result<ComptimeValue, String>;
}

/// Built-in pure/constant fallback evaluator used when no VM evaluator is attached.
#[derive(Default)]
pub struct PureEvaluator;

impl PureEvaluator {
    fn eval_atom(expr: &str, ctx: &ComptimeContext) -> Result<ComptimeValue, String> {
        let s = expr.trim();
        if s == "true" {
            return Ok(ComptimeValue::Bool(true));
        }
        if s == "false" {
            return Ok(ComptimeValue::Bool(false));
        }
        if s == "null" {
            return Ok(ComptimeValue::Null);
        }
        if let Ok(n) = s.parse::<i64>() {
            return Ok(ComptimeValue::Int(n));
        }
        if s.contains('.')
            && let Ok(f) = s.parse::<f64>()
            && f.is_finite()
        {
            return Ok(ComptimeValue::F64Bits(f.to_bits()));
        }
        if let Some(inner) = s.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
            return Ok(ComptimeValue::Text(inner.to_owned()));
        }
        if let Some(arg) = s
            .strip_prefix("config.has(")
            .and_then(|r| r.strip_suffix(')'))
        {
            let key = arg.trim().trim_matches('"');
            return Ok(ComptimeValue::Bool(ctx.config.contains_key(key)));
        }
        if let Some(arg) = s.strip_prefix("nameof(").and_then(|r| r.strip_suffix(')')) {
            return Ok(ComptimeValue::Text(arg.trim().to_owned()));
        }
        if let Some(val) = ctx.lookup_path(s) {
            return Ok(val);
        }
        Err(format!("C002 unsupported comptime expression: {s}"))
    }
}

impl ComptimeEvaluator for PureEvaluator {
    fn eval_expr(
        &mut self,
        expr_src: &str,
        ctx: &ComptimeContext,
    ) -> Result<ComptimeValue, String> {
        let s = expr_src.trim();
        if let Some(inner) = s.strip_prefix('!') {
            let b = self
                .eval_expr(inner, ctx)?
                .as_bool()
                .ok_or_else(|| "C002 expected bool operand for '!'".to_owned())?;
            return Ok(ComptimeValue::Bool(!b));
        }
        if let Some((l, r)) = s.split_once("&&") {
            let lb = self
                .eval_expr(l, ctx)?
                .as_bool()
                .ok_or_else(|| "C002 expected bool operand for '&&'".to_owned())?;
            if !lb {
                return Ok(ComptimeValue::Bool(false));
            }
            return self.eval_expr(r, ctx);
        }
        if let Some((l, r)) = s.split_once("||") {
            let lb = self
                .eval_expr(l, ctx)?
                .as_bool()
                .ok_or_else(|| "C002 expected bool operand for '||'".to_owned())?;
            if lb {
                return Ok(ComptimeValue::Bool(true));
            }
            return self.eval_expr(r, ctx);
        }
        if let Some((l, r)) = s.split_once("==") {
            return Ok(ComptimeValue::Bool(
                self.eval_expr(l, ctx)? == self.eval_expr(r, ctx)?,
            ));
        }
        if let Some((l, r)) = s.split_once("!=") {
            return Ok(ComptimeValue::Bool(
                self.eval_expr(l, ctx)? != self.eval_expr(r, ctx)?,
            ));
        }
        if let Some((l, r)) = s.split_once('+')
            && let (Ok(ComptimeValue::Int(a)), Ok(ComptimeValue::Int(b))) =
                (self.eval_expr(l, ctx), self.eval_expr(r, ctx))
        {
            return Ok(ComptimeValue::Int(a.wrapping_add(b)));
        }
        Self::eval_atom(s, ctx)
    }

    fn eval_block(
        &mut self,
        block_src: &str,
        ctx: &mut ComptimeContext,
    ) -> Result<ComptimeValue, String> {
        let mut last = ComptimeValue::Unit;
        for stmt in block_src.split(';') {
            let trimmed = stmt.trim();
            if trimmed.is_empty() {
                continue;
            }
            ctx.charge_step()?;
            if let Some(msg) = trimmed
                .strip_prefix("compile_error(")
                .and_then(|r| r.strip_suffix(')'))
            {
                return Err(format!("C003 {}", msg.trim().trim_matches('"')));
            }
            if let Some(rest) = trimmed.strip_prefix("const ")
                && let Some((name, val_src)) = rest.split_once('=')
            {
                let v = self.eval_expr(val_src, ctx)?;
                ctx.bindings.insert(name.trim().to_owned(), v);
                last = ComptimeValue::Unit;
            } else {
                last = self.eval_expr(trimmed, ctx)?;
            }
        }
        Ok(last)
    }
}

/// Hash-keyed cache for deterministic compile-time expression results.
#[derive(Default)]
pub struct ComptimeCache {
    entries: HashMap<(String, ComptimeContext), ComptimeValue>,
    pub hits: u64,
    pub misses: u64,
}

impl ComptimeCache {
    pub fn eval_cached(
        &mut self,
        evaluator: &mut impl ComptimeEvaluator,
        expr_src: &str,
        ctx: &ComptimeContext,
    ) -> Result<ComptimeValue, String> {
        let key = (expr_src.to_owned(), ctx.clone());
        if let Some(v) = self.entries.get(&key) {
            self.hits += 1;
            return Ok(v.clone());
        }
        self.misses += 1;
        let value = evaluator.eval_expr(expr_src, ctx)?;
        self.entries.insert(key, value.clone());
        Ok(value)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Provenance link for macro/quote-expanded code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpandedFrom {
    pub macro_name: String,
    pub call_site: Span,
    pub generated: Span,
}

/// Metadata for a registered `generator name(arg: path): list<Syntax.Decl>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratorSpec {
    pub name: String,
    pub params: Vec<String>,
    pub span: Span,
}

/// Compile-time reflection entry for a type field (`Type.fields` / `@reflect`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReflectedField {
    pub name: String,
    pub ty: String,
    pub has_default: bool,
}

/// Expand backtick splices (`` `name ``) inside a `quote { ... }` template.
pub fn expand_quote_splices(template: &str, splices: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '`' {
            let mut name = String::new();
            while let Some(&nc) = chars.peek() {
                if nc.is_alphanumeric() || nc == '_' {
                    name.push(nc);
                    chars.next();
                } else {
                    break;
                }
            }
            if let Some(val) = splices.get(&name) {
                out.push_str(val);
            } else {
                out.push('`');
                out.push_str(&name);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Evaluate an `@if(expr)` attribute guard using any [`ComptimeEvaluator`].
pub fn eval_if_attribute(
    evaluator: &mut impl ComptimeEvaluator,
    expr_src: &str,
    ctx: &ComptimeContext,
) -> Result<bool, String> {
    evaluator
        .eval_expr(expr_src, ctx)?
        .as_bool()
        .ok_or_else(|| format!("C002 @if condition must evaluate to bool: {expr_src}"))
}
