use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

use rustc_hash::{FxHashMap, FxHashSet};

use codemap::{Span, Spanned};

use crate::{
    ast::{ArgumentDeclaration, ArgumentInvocation, AstExpr, CssStmt},
    ast::{Interpolation, MediaQuery},
    common::{FxIndexSet, Identifier, ScopeMap},
    deprecation::Deprecation,
    utils::{BaseMapView, LimitedMapView, MapView, UnprefixedMapView},
    value::Value,
};

#[derive(Debug, Clone, Copy)]
#[allow(unused)]
pub struct AstSilentComment<'a> {
    pub text: &'a str,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AstPlainCssImport<'a> {
    pub url: Interpolation<'a>,
    pub modifiers: Option<Interpolation<'a>>,
    #[allow(unused)]
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AstSassImport<'a> {
    pub url: &'a str,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AstIf<'a> {
    pub if_clauses: &'a [AstIfClause<'a>],
    pub else_clause: Option<&'a [AstStmt<'a>]>,
}

#[derive(Debug, Clone)]
pub struct AstIfClause<'a> {
    pub condition: AstExpr<'a>,
    pub body: &'a [AstStmt<'a>],
}

#[derive(Debug, Clone)]
pub struct AstFor<'a> {
    pub variable: Spanned<Identifier>,
    pub from: Spanned<AstExpr<'a>>,
    pub to: Spanned<AstExpr<'a>>,
    pub is_exclusive: bool,
    pub body: &'a [AstStmt<'a>],
}

#[derive(Debug, Clone)]
pub struct AstReturn<'a> {
    pub val: AstExpr<'a>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AstRuleSet<'a> {
    pub selector: Interpolation<'a>,
    pub body: &'a [AstStmt<'a>],
    pub selector_span: Span,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AstStyle<'a> {
    pub name: Interpolation<'a>,
    pub value: Option<Spanned<AstExpr<'a>>>,
    pub body: &'a [AstStmt<'a>],
    pub span: Span,
}

impl<'a> AstStyle<'a> {
    pub fn is_custom_property(&self) -> bool {
        self.name.initial_plain().starts_with("--")
    }
}

#[derive(Debug, Clone)]
pub struct AstEach<'a> {
    pub variables: &'a [Identifier],
    pub list: AstExpr<'a>,
    /// Span of `list`, kept alongside it since `AstExpr` doesn't carry its own
    /// span — needed so `without_slash` warnings for each assigned element
    /// point at the list expression, matching dart's `_expressionNode(node.list)`.
    pub list_span: Span,
    pub body: &'a [AstStmt<'a>],
}

#[derive(Debug, Clone)]
pub struct AstMedia<'a> {
    pub query: Interpolation<'a>,
    pub query_span: Span,
    pub body: &'a [AstStmt<'a>],
    pub span: Span,
}

pub type CssMediaQuery = MediaQuery;

#[derive(Debug, Clone)]
pub struct AstWhile<'a> {
    pub condition: AstExpr<'a>,
    pub body: &'a [AstStmt<'a>],
}

#[derive(Debug, Clone)]
pub struct AstVariableDecl<'a> {
    pub namespace: Option<Spanned<Identifier>>,
    pub name: Identifier,
    /// Spanned so source maps can record the declaration-value span for the
    /// `b: $var` provenance segment (dart's env-stored expression node).
    pub value: Spanned<AstExpr<'a>>,
    pub is_guarded: bool,
    pub is_global: bool,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AstFunctionDecl<'a> {
    pub name: Spanned<Identifier>,
    pub arguments: ArgumentDeclaration<'a>,
    pub body: &'a [AstStmt<'a>],
}

#[derive(Debug, Clone)]
pub struct AstDebugRule<'a> {
    pub value: AstExpr<'a>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AstWarn<'a> {
    pub value: AstExpr<'a>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AstErrorRule<'a> {
    pub value: AstExpr<'a>,
    pub span: Span,
}

impl<'a> PartialEq for AstFunctionDecl<'a> {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl<'a> Eq for AstFunctionDecl<'a> {}

#[derive(Debug, Clone)]
pub struct AstLoudComment<'a> {
    pub text: Interpolation<'a>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AstMixin<'a> {
    pub name: Identifier,
    pub args: ArgumentDeclaration<'a>,
    pub body: &'a [AstStmt<'a>],
    /// Whether the mixin contains a `@content` rule.
    pub has_content: bool,
    /// Unique identity for equality comparison (first-class mixins).
    pub id: u64,
}

#[derive(Debug, Clone)]
pub struct AstContentRule<'a> {
    pub args: ArgumentInvocation<'a>,
    /// Span of the whole `@content` rule (dart binds a rest parameter of the
    /// content block, and any argument without its own node, to this span).
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AstContentBlock<'a> {
    pub args: ArgumentDeclaration<'a>,
    pub body: &'a [AstStmt<'a>],
}

#[derive(Debug, Clone)]
pub struct AstInclude<'a> {
    pub namespace: Option<Spanned<Identifier>>,
    pub name: Spanned<Identifier>,
    pub args: ArgumentInvocation<'a>,
    pub content: Option<AstContentBlock<'a>>,
    pub span: Span,
    /// Span of the whole `@include` rule starting at the `@` (dart binds a
    /// mixin's rest parameter, and any argument without its own node, to the
    /// `IncludeRule` node — only the start position reaches the source map).
    pub rule_span: Span,
}

#[derive(Debug, Clone)]
pub struct AstUnknownAtRule<'a> {
    pub name: Interpolation<'a>,
    pub value: Option<Interpolation<'a>>,
    pub body: Option<&'a [AstStmt<'a>]>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AstExtendRule<'a> {
    pub value: Interpolation<'a>,
    pub is_optional: bool,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AstAtRootRule<'a> {
    pub body: &'a [AstStmt<'a>],
    pub query: Option<Spanned<Interpolation<'a>>>,
    #[allow(unused)]
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AtRootQuery {
    pub include: bool,
    pub names: FxHashSet<String>,
    pub all: bool,
    pub rule: bool,
}

impl AtRootQuery {
    pub fn new(include: bool, names: FxHashSet<String>) -> Self {
        let all = names.contains("all");
        let rule = names.contains("rule");

        Self {
            include,
            names,
            all,
            rule,
        }
    }

    pub fn excludes_name(&self, name: &str) -> bool {
        (self.all || self.names.contains(name)) != self.include
    }

    pub fn excludes_style_rules(&self) -> bool {
        (self.all || self.rule) != self.include
    }

    pub(crate) fn excludes(&self, stmt: &CssStmt) -> bool {
        if self.all {
            return !self.include;
        }

        match stmt {
            CssStmt::RuleSet { .. } => self.excludes_style_rules(),
            CssStmt::Media(..) => self.excludes_name("media"),
            CssStmt::Supports(..) => self.excludes_name("supports"),
            CssStmt::UnknownAtRule(rule, ..) => self.excludes_name(&rule.name.to_ascii_lowercase()),
            _ => false,
        }
    }
}

impl Default for AtRootQuery {
    fn default() -> Self {
        Self {
            include: false,
            names: FxHashSet::default(),
            all: false,
            rule: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AstImportRule<'a> {
    pub imports: &'a [AstImport<'a>],
}

#[derive(Debug, Clone)]
pub enum AstImport<'a> {
    Plain(AstPlainCssImport<'a>),
    Sass(AstSassImport<'a>),
}

impl<'a> AstImport<'a> {
    pub fn is_dynamic(&self) -> bool {
        matches!(self, AstImport::Sass(..))
    }
}

#[derive(Debug, Clone)]
pub struct AstUseRule<'a> {
    pub url: &'a Path,
    pub namespace: Option<&'a str>,
    pub configuration: &'a [ConfiguredVariable<'a>],
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ConfiguredVariable<'a> {
    pub name: Spanned<Identifier>,
    pub expr: Spanned<AstExpr<'a>>,
    pub is_guarded: bool,
}

#[derive(Debug, Clone)]
pub struct Configuration {
    pub(crate) values: Rc<dyn MapView<Value = ConfiguredValue>>,
    pub(crate) original_config: Option<Rc<RefCell<Self>>>,
    pub(crate) span: Option<Span>,
}

impl Configuration {
    pub fn through_forward(
        config: Rc<RefCell<Self>>,
        forward: &AstForwardRule,
    ) -> Rc<RefCell<Self>> {
        if (*config).borrow().is_empty() {
            return Rc::new(RefCell::new(Configuration::empty()));
        }

        let mut new_values = Rc::clone(&(*config).borrow().values);

        // Only allow variables that are visible through the `@forward` to be
        // configured. These views support [Map.remove] so we can mark when a
        // configuration variable is used by removing it even when the underlying
        // map is wrapped.
        if let Some(prefix) = &forward.prefix {
            new_values = Rc::new(UnprefixedMapView::new(new_values, prefix.clone()));
        }

        if let Some(shown_variables) = &forward.shown_variables {
            new_values = Rc::new(LimitedMapView::safelist(new_values, shown_variables));
        } else if let Some(hidden_variables) = &forward.hidden_variables {
            new_values = Rc::new(LimitedMapView::blocklist(new_values, hidden_variables));
        }

        Rc::new(RefCell::new(Self::with_values(
            config,
            Rc::clone(&new_values),
        )))
    }

    fn with_values(
        config: Rc<RefCell<Self>>,
        values: Rc<dyn MapView<Value = ConfiguredValue>>,
    ) -> Self {
        Self {
            values,
            original_config: Some(config),
            span: None,
        }
    }

    pub fn first(&self) -> Option<Spanned<Identifier>> {
        let name = *self.values.ordered_keys().first()?;
        let value = self.values.get(name)?;

        Some(Spanned {
            node: name,
            span: value.configuration_span?,
        })
    }

    pub fn remove(&mut self, name: Identifier) -> Option<ConfiguredValue> {
        self.values.remove(name)
    }

    pub fn is_implicit(&self) -> bool {
        self.span.is_none()
    }

    /// Builds an implicit configuration from `values`.
    ///
    /// A hash map has no source order, so entries are ordered by identifier,
    /// as they were before configurations became insertion-ordered. That
    /// order decides which variable [`Configuration::first`] reports.
    pub fn implicit(values: FxHashMap<Identifier, ConfiguredValue>) -> Self {
        Self::implicit_ordered(sorted_by_identifier(values))
    }

    /// Builds an explicit configuration from `values`, ordered by identifier
    /// like [`Configuration::implicit`].
    pub fn explicit(values: FxHashMap<Identifier, ConfiguredValue>, span: Span) -> Self {
        Self::explicit_ordered(sorted_by_identifier(values), span)
    }

    /// Like [`Configuration::implicit`], keeping `values`' insertion order
    /// (dart-sass reports the first unused configured variable by it).
    pub(crate) fn implicit_ordered(values: ScopeMap<ConfiguredValue>) -> Self {
        Self {
            values: Rc::new(BaseMapView(Rc::new(RefCell::new(values)))),
            original_config: None,
            span: None,
        }
    }

    /// Like [`Configuration::explicit`], keeping `values`' insertion order.
    pub(crate) fn explicit_ordered(values: ScopeMap<ConfiguredValue>, span: Span) -> Self {
        Self {
            values: Rc::new(BaseMapView(Rc::new(RefCell::new(values)))),
            original_config: None,
            span: Some(span),
        }
    }

    pub fn empty() -> Self {
        Self {
            values: Rc::new(BaseMapView(Rc::new(RefCell::new(ScopeMap::default())))),
            original_config: None,
            span: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn original_config(config: Rc<RefCell<Configuration>>) -> Rc<RefCell<Configuration>> {
        match (*config).borrow().original_config.as_ref() {
            Some(v) => Rc::clone(v),
            None => Rc::clone(&config),
        }
    }
}

/// `values` in identifier order: the order hash-keyed configurations had
/// before they became insertion-ordered.
fn sorted_by_identifier<V>(values: FxHashMap<Identifier, V>) -> ScopeMap<V> {
    let mut entries: Vec<_> = values.into_iter().collect();
    entries.sort_unstable_by_key(|(name, _)| *name);
    entries.into_iter().collect()
}

/// `names` in identifier order, so an unordered set gives a stable order.
fn sorted_identifiers(names: FxHashSet<Identifier>) -> FxIndexSet<Identifier> {
    let mut names: Vec<_> = names.into_iter().collect();
    names.sort_unstable();
    names.into_iter().collect()
}

#[derive(Debug, Clone)]
pub struct ConfiguredValue {
    pub value: Value,
    pub configuration_span: Option<Span>,
    /// Span of the configured expression itself (dart's `assignmentNode`),
    /// stored as the variable's declaration span for source maps — distinct
    /// from `configuration_span`, which spans the whole `$var: value` entry
    /// for error reporting. Always `None` when source maps are off.
    pub assignment_span: Option<Span>,
}

impl ConfiguredValue {
    pub fn explicit(value: Value, configuration_span: Span, assignment_span: Option<Span>) -> Self {
        Self {
            value,
            configuration_span: Some(configuration_span),
            assignment_span,
        }
    }

    pub fn implicit(value: Value) -> Self {
        Self {
            value,
            configuration_span: None,
            assignment_span: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AstForwardRule<'a> {
    pub url: &'a Path,
    pub shown_mixins_and_functions: Option<FxIndexSet<Identifier>>,
    pub shown_variables: Option<FxIndexSet<Identifier>>,
    pub hidden_mixins_and_functions: Option<FxHashSet<Identifier>>,
    pub hidden_variables: Option<FxHashSet<Identifier>>,
    pub prefix: Option<String>,
    pub configuration: &'a [ConfiguredVariable<'a>],
    pub span: Span,
}

impl<'a> AstForwardRule<'a> {
    pub fn new(
        url: &'a Path,
        prefix: Option<String>,
        configuration: &'a [ConfiguredVariable<'a>],
        span: Span,
    ) -> Self {
        Self {
            url,
            shown_mixins_and_functions: None,
            shown_variables: None,
            hidden_mixins_and_functions: None,
            hidden_variables: None,
            prefix,
            configuration,
            span,
        }
    }

    /// Builds a rule with a `show` clause.
    ///
    /// The shown sets order the forwarded members. A hash set has no written
    /// order, so names are ordered by identifier. The parser keeps a `show`
    /// clause's written order through [`AstForwardNode::to_rule`] instead.
    pub fn show(
        url: &'a Path,
        shown_mixins_and_functions: FxHashSet<Identifier>,
        shown_variables: FxHashSet<Identifier>,
        prefix: Option<String>,
        configuration: &'a [ConfiguredVariable<'a>],
        span: Span,
    ) -> Self {
        Self {
            url,
            shown_mixins_and_functions: Some(sorted_identifiers(shown_mixins_and_functions)),
            shown_variables: Some(sorted_identifiers(shown_variables)),
            hidden_mixins_and_functions: None,
            hidden_variables: None,
            prefix,
            configuration,
            span,
        }
    }

    pub fn hide(
        url: &'a Path,
        hidden_mixins_and_functions: FxHashSet<Identifier>,
        hidden_variables: FxHashSet<Identifier>,
        prefix: Option<String>,
        configuration: &'a [ConfiguredVariable<'a>],
        span: Span,
    ) -> Self {
        Self {
            url,
            shown_mixins_and_functions: None,
            shown_variables: None,
            hidden_mixins_and_functions: Some(hidden_mixins_and_functions),
            hidden_variables: Some(hidden_variables),
            prefix,
            configuration,
            span,
        }
    }
}

/// A parsed `@forward` rule as the AST stores it.
///
/// It mirrors [`AstForwardRule`] with arena slices in place of owned sets and
/// strings: bumpalo never runs destructors, so the owned form leaked its sets
/// and prefix on every compile (#9). The evaluator builds an owned
/// `AstForwardRule` from it with [`AstForwardNode::to_rule`].
#[derive(Debug, Clone, Copy)]
pub struct AstForwardNode<'a> {
    pub url: &'a Path,
    /// Written order, which orders the forwarded members.
    pub shown_mixins_and_functions: Option<&'a [Identifier]>,
    pub shown_variables: Option<&'a [Identifier]>,
    pub hidden_mixins_and_functions: Option<&'a [Identifier]>,
    pub hidden_variables: Option<&'a [Identifier]>,
    pub prefix: Option<&'a str>,
    pub configuration: &'a [ConfiguredVariable<'a>],
    pub span: Span,
}

impl<'a> AstForwardNode<'a> {
    pub fn to_rule(&self) -> AstForwardRule<'a> {
        AstForwardRule {
            url: self.url,
            shown_mixins_and_functions: self
                .shown_mixins_and_functions
                .map(|names| names.iter().copied().collect()),
            shown_variables: self
                .shown_variables
                .map(|names| names.iter().copied().collect()),
            hidden_mixins_and_functions: self
                .hidden_mixins_and_functions
                .map(|names| names.iter().copied().collect()),
            hidden_variables: self
                .hidden_variables
                .map(|names| names.iter().copied().collect()),
            prefix: self.prefix.map(str::to_owned),
            configuration: self.configuration,
            span: self.span,
        }
    }
}

#[derive(Debug, Clone)]
pub enum AstSupportsCondition<'a> {
    Anything {
        contents: Interpolation<'a>,
    },
    Declaration {
        name: AstExpr<'a>,
        value: AstExpr<'a>,
    },
    Function {
        name: Interpolation<'a>,
        args: Interpolation<'a>,
    },
    Interpolation(AstExpr<'a>),
    Negation(&'a AstSupportsCondition<'a>),
    Operation {
        left: &'a AstSupportsCondition<'a>,
        operator: Option<&'a str>,
        right: &'a AstSupportsCondition<'a>,
    },
}

#[derive(Debug, Clone)]
pub struct AstSupportsRule<'a> {
    pub condition: AstSupportsCondition<'a>,
    pub body: &'a [AstStmt<'a>],
    pub span: Span,
    /// Span of the `@supports` keyword itself, used for source-map mappings
    pub at_rule_span: Span,
}

/// AST statement node. Large variants are arena-referenced to keep the enum
/// small, improving cache utilization and reducing the cost of cloning
/// statements in loop bodies. Payloads live in the same bump arena as the
/// rest of the AST (see Plan 091 / todo #276) rather than on the heap, so
/// they die with the arena instead of leaking their backing allocation.
#[derive(Debug, Clone)]
pub enum AstStmt<'a> {
    If(AstIf<'a>),
    For(&'a AstFor<'a>),
    Return(AstReturn<'a>),
    RuleSet(AstRuleSet<'a>),
    Style(&'a AstStyle<'a>),
    Each(&'a AstEach<'a>),
    Media(AstMedia<'a>),
    Include(&'a AstInclude<'a>),
    While(&'a AstWhile<'a>),
    VariableDecl(&'a AstVariableDecl<'a>),
    LoudComment(AstLoudComment<'a>),
    SilentComment(AstSilentComment<'a>),
    FunctionDecl(AstFunctionDecl<'a>),
    Mixin(AstMixin<'a>),
    ContentRule(&'a AstContentRule<'a>),
    Warn(AstWarn<'a>),
    UnknownAtRule(&'a AstUnknownAtRule<'a>),
    ErrorRule(AstErrorRule<'a>),
    Extend(AstExtendRule<'a>),
    AtRootRule(AstAtRootRule<'a>),
    Debug(AstDebugRule<'a>),
    ImportRule(AstImportRule<'a>),
    Use(&'a AstUseRule<'a>),
    Forward(&'a AstForwardNode<'a>),
    Supports(&'a AstSupportsRule<'a>),
}

#[derive(Debug, Clone)]
pub struct StyleSheet<'a> {
    pub body: &'a [AstStmt<'a>],
    pub url: PathBuf,
    pub is_plain_css: bool,
    /// Array of indices into `body`
    pub uses: Vec<usize>,
    /// Array of indices into `body`
    pub forwards: Vec<usize>,
    /// Variables declared with `!global` anywhere in the stylesheet.
    /// These create variable slots in the module scope even if never executed,
    /// defaulting to `null`. This matches dart-sass's `_globalVariables` behavior.
    /// In AST walk order: these are materialized into the module scope, and
    /// scope order is observable through `meta.module-variables()`.
    pub pre_declared_global_variables: FxIndexSet<Identifier>,

    /// Top-level `!default` variable declarations. Used by execute() to detect
    /// configuration conflicts: a module "could be configured" if it has `!default`
    /// variables matching the configuration keys.
    pub configurable_variables: FxHashSet<Identifier>,

    /// Deprecation warnings discovered while parsing (e.g. `@elseif`), to be
    /// emitted during evaluation once a logger is available. Mirrors
    /// dart-sass's `Stylesheet.parseTimeWarnings`, replayed by
    /// `Visitor::visit_stylesheet`.
    pub parse_time_warnings: Vec<(Deprecation, Span, String)>,
}

impl<'a> StyleSheet<'a> {
    pub fn new(is_plain_css: bool, url: PathBuf) -> Self {
        Self {
            body: &[],
            url,
            is_plain_css,
            uses: Vec::new(),
            forwards: Vec::new(),
            pre_declared_global_variables: FxIndexSet::default(),
            configurable_variables: FxHashSet::default(),
            parse_time_warnings: Vec::new(),
        }
    }

    /// Walk the entire AST to find all `!global` variable declarations
    /// and record their names. In dart-sass, these create variable slots
    /// in the module scope even if the declaration is never executed.
    pub fn collect_pre_declared_global_variables(&mut self) {
        let mut globals = FxIndexSet::default();
        collect_globals_from_stmts(self.body, &mut globals);
        self.pre_declared_global_variables = globals;
    }

    /// Collect top-level `!default` variable names for configuration conflict detection.
    pub fn collect_configurable_variables(&mut self) {
        let mut defaults = FxHashSet::default();
        for stmt in self.body {
            if let AstStmt::VariableDecl(decl) = stmt {
                if decl.is_guarded && !decl.is_global {
                    defaults.insert(decl.name);
                }
            }
        }
        self.configurable_variables = defaults;
    }
}

fn collect_globals_from_stmts<'a>(stmts: &[AstStmt<'a>], globals: &mut FxIndexSet<Identifier>) {
    for stmt in stmts {
        collect_globals_from_stmt(stmt, globals);
    }
}

fn collect_globals_from_stmt<'a>(stmt: &AstStmt<'a>, globals: &mut FxIndexSet<Identifier>) {
    match stmt {
        AstStmt::VariableDecl(decl) => {
            if decl.is_global {
                globals.insert(decl.name);
            }
        }
        AstStmt::If(if_stmt) => {
            for clause in if_stmt.if_clauses {
                collect_globals_from_stmts(clause.body, globals);
            }
            if let Some(else_clause) = &if_stmt.else_clause {
                collect_globals_from_stmts(else_clause, globals);
            }
        }
        AstStmt::For(for_stmt) => collect_globals_from_stmts(for_stmt.body, globals),
        AstStmt::Each(each_stmt) => collect_globals_from_stmts(each_stmt.body, globals),
        AstStmt::While(while_stmt) => collect_globals_from_stmts(while_stmt.body, globals),
        AstStmt::RuleSet(rule_set) => collect_globals_from_stmts(rule_set.body, globals),
        AstStmt::Media(media) => collect_globals_from_stmts(media.body, globals),
        AstStmt::Supports(supports) => collect_globals_from_stmts(supports.body, globals),
        AstStmt::AtRootRule(at_root) => collect_globals_from_stmts(at_root.body, globals),
        AstStmt::UnknownAtRule(unknown) => {
            if let Some(body) = &unknown.body {
                collect_globals_from_stmts(body, globals);
            }
        }
        AstStmt::Include(include) => {
            if let Some(content) = &include.content {
                collect_globals_from_stmts(content.body, globals);
            }
        }
        AstStmt::Mixin(mixin) => collect_globals_from_stmts(mixin.body, globals),
        AstStmt::FunctionDecl(func) => collect_globals_from_stmts(func.body, globals),
        AstStmt::Style(_)
        | AstStmt::Return(_)
        | AstStmt::LoudComment(_)
        | AstStmt::SilentComment(_)
        | AstStmt::ContentRule(_)
        | AstStmt::Warn(_)
        | AstStmt::ErrorRule(_)
        | AstStmt::Extend(_)
        | AstStmt::Debug(_)
        | AstStmt::ImportRule(_)
        | AstStmt::Use(_)
        | AstStmt::Forward(_) => {}
    }
}

#[cfg(test)]
mod size_tests {
    use super::*;
    use std::mem::size_of;

    /// Verify AstStmt stays ≤ 96 bytes. Large variants are boxed.
    /// If this fails, a new large variant was added without boxing.
    #[test]
    fn ast_stmt_size() {
        assert!(
            size_of::<AstStmt>() <= 96,
            "AstStmt grew to {} bytes",
            size_of::<AstStmt>()
        );
    }
}
