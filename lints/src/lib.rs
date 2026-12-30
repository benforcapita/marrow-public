#![feature(default_field_values, rustc_private)]

extern crate rustc_ast;
extern crate rustc_errors;
extern crate rustc_hir;
extern crate rustc_lint;
extern crate rustc_macros;
extern crate rustc_middle;
extern crate rustc_session;
extern crate rustc_span;

use dylint_linting::{declare_lint, declare_lint_pass};
use rustc_ast::LitKind;
use rustc_hir::def::Res;
use rustc_hir::def_id::{DefId, LOCAL_CRATE};
use rustc_hir::intravisit::{self, Visitor};
use rustc_hir::{
    AmbigArg, Expr, ExprKind, GenericArg, HirId, Item, ItemKind, Mutability, Node, Pat, PatKind,
    PrimTy, QPath, Ty, TyKind, UnOp,
};
use rustc_lint::{LateContext, LateLintPass, LintContext, LintStore};
use rustc_macros::Diagnostic;
use rustc_middle::ty;
use rustc_session::Session;

dylint_linting::dylint_library!();

#[unsafe(no_mangle)]
pub fn register_lints(session: &Session, store: &mut LintStore) {
    dylint_linting::init_config(session);
    store.register_lints(&[
        MARROW_SIMULATION_WALL_CLOCK,
        MARROW_HIDDEN_MEMORY,
        MARROW_HANDWRITTEN_EVENT,
        MARROW_UNTYPED_ERROR,
        MARROW_VAGUE_FAILURE,
        MARROW_LOST_CAUSE,
    ]);
    store.register_late_lint_pass(Box::new(|_| Box::new(Marrow)));
}

#[derive(Diagnostic)]
#[diag("simulation must not read the host clock")]
#[help(
    "use simulation ticks from eng-core; keep host pacing in eng-platform. Host crates are listed in HOST in lints/src/lib.rs"
)]
struct WallClock;

#[derive(Diagnostic)]
#[diag("simulation must not keep memory in a static")]
#[help(
    "bricks remember nothing: keep state in an entity's own values, defined with RuntimeBuilder::entity in eng-core"
)]
struct HiddenMemory;

#[derive(Diagnostic)]
#[diag("an event written by hand bypasses the plain-value rule")]
#[help(
    "define it with eng_core::event! or eng_brick::publish!; only those macros may impl Event or Field-related traits"
)]
struct HandwrittenEvent;

#[derive(Diagnostic)]
#[diag("a public API must not return text as its error")]
#[help(
    "return the crate's error type with a stable code, a message and a hint, such as PlatformError in eng-platform or GpuError in eng-gpu"
)]
struct UntypedError;

#[derive(Diagnostic)]
#[diag("this test passes whatever the error is")]
#[help(
    "compare the code or the variant instead: assert_eq!(result.err().map(|error| error.code), Some(\"...\"))"
)]
struct VagueFailure;

#[derive(Diagnostic)]
#[diag("this drops the error that caused the failure")]
// No braces here: a diagnostic reads them as its own placeholders.
#[help("name the cause in map_err and put it in the new error's message")]
struct LostCause;

declare_lint! {
    pub MARROW_SIMULATION_WALL_CLOCK,
    Forbid,
    "simulation code must use ticks instead of a host clock",
    report_in_external_macro
}

declare_lint! {
    pub MARROW_HIDDEN_MEMORY,
    Forbid,
    "simulation code must keep state in entities, not in statics",
    report_in_external_macro
}

declare_lint! {
    pub MARROW_HANDWRITTEN_EVENT,
    Forbid,
    "events and their fields are defined only through the event! and publish! macros",
    report_in_external_macro
}

declare_lint! {
    pub MARROW_UNTYPED_ERROR,
    Forbid,
    "a public API returns errors with a stable code, never bare text",
    report_in_external_macro
}

declare_lint! {
    pub MARROW_VAGUE_FAILURE,
    Forbid,
    "an assertion about a failure names the failure",
    report_in_external_macro
}

declare_lint! {
    pub MARROW_LOST_CAUSE,
    Forbid,
    "a replaced error keeps its cause",
    report_in_external_macro
}

declare_lint_pass!(Marrow => [
    MARROW_SIMULATION_WALL_CLOCK,
    MARROW_HIDDEN_MEMORY,
    MARROW_HANDWRITTEN_EVENT,
    MARROW_UNTYPED_ERROR,
    MARROW_VAGUE_FAILURE,
    MARROW_LOST_CAUSE,
]);

/// The crates that talk to the host. Every other crate is simulation, so a new
/// brick is covered without anyone listing it.
const HOST: &[&str] = &["eng", "eng_control", "eng_platform"];

/// The traits that define events and their fields. Matched by the defining crate
/// and path, so an unrelated trait that happens to share the name is nobody's
/// business.
const SEALED_TRAITS: &[&str] = &[
    "eng_core::events::Event",
    "eng_core::events::Sealed",
    "eng_core::events::Value",
    "eng_brick::link::Field",
    "eng_brick::link::Published",
];

/// The macros allowed to impl those traits when they expand. A crate's own
/// macro that writes the impls by hand, or an `include!`, is not on the list.
/// Nothing is exempt by crate name: the kernel's own impls expand from these
/// macros too.
const EVENT_MACROS: &[&str] = &[
    "eng_core::events::event",
    "eng_core::events::plain_values",
    "eng_brick::link::publish",
    "eng_brick::link::fields",
];

/// The crate and path where an item is defined. `def_path_str` prints the path
/// visible from the linted crate, which `extern crate ... as` can change.
fn canonical_path(cx: &LateContext<'_>, id: DefId) -> String {
    format!(
        "{}{}",
        cx.tcx.crate_name(id.krate),
        cx.tcx.def_path(id).to_string_no_crate_verbose()
    )
}

/// Whether the item was written by one of the two sanctioned macros, following
/// the expansion chain inward. A brick's own macro that writes the impls by
/// hand, or an `include!`, fails this.
fn from_event_macro(span: rustc_span::Span, cx: &LateContext<'_>) -> bool {
    let mut span = span;
    while span.from_expansion() {
        let data = span.ctxt().outer_expn_data();
        if let Some(macro_def) = data.macro_def_id
            && EVENT_MACROS.contains(&canonical_path(cx, macro_def).as_str())
        {
            return true;
        }
        span = data.call_site;
    }
    false
}

/// Whether the type names a `Result` whose error is `String` or `&str`.
fn is_text_result(cx: &LateContext<'_>, ty: &Ty<'_, AmbigArg>) -> bool {
    let TyKind::Path(QPath::Resolved(_, path)) = ty.kind else {
        return false;
    };
    let named = |res: Res, name: &str| {
        res.opt_def_id()
            .is_some_and(|id| canonical_path(cx, id) == name)
    };
    if !named(path.res, "core::result::Result") {
        return false;
    }
    let error = path.segments.last().and_then(|segment| {
        let types = segment.args().args.iter().filter_map(|arg| match arg {
            GenericArg::Type(ty) => Some(ty.as_unambig_ty()),
            _ => None,
        });
        types.last()
    });
    let Some(error) = error else {
        return false;
    };
    let error = match error.kind {
        TyKind::Ref(_, inner, _) => inner,
        _ => error,
    };
    match error.kind {
        TyKind::Path(QPath::Resolved(_, path)) => {
            path.res == Res::PrimTy(PrimTy::Str) || named(path.res, "alloc::string::String")
        }
        _ => false,
    }
}

/// Whether the expression is part of an `assert!` condition.
fn is_asserted(cx: &LateContext<'_>, expr: &Expr<'_>) -> bool {
    cx.tcx
        .hir_parent_iter(expr.hir_id)
        .take(6)
        .any(|(_, node)| {
            let Node::Expr(parent) = node else {
                return false;
            };
            let span = parent.span;
            span.from_expansion()
                && span
                    .ctxt()
                    .outer_expn_data()
                    .macro_def_id
                    .is_some_and(|id| {
                        cx.tcx.item_name(id).as_str() == "assert"
                            && cx.tcx.crate_name(id.krate).as_str() == "core"
                    })
        })
}

/// Whether the user, not the `assert!` macro, negated this expression.
fn is_negated(cx: &LateContext<'_>, expr: &Expr<'_>) -> bool {
    matches!(
        cx.tcx.parent_hir_node(expr.hir_id),
        Node::Expr(parent)
            if matches!(parent.kind, ExprKind::Unary(UnOp::Not, _)) && !parent.span.from_expansion()
    )
}

/// Whether the expression calls this method of `core`'s `Result` or `Option`.
fn calls(cx: &LateContext<'_>, expr: &Expr<'_>, home: &str, method: &str) -> bool {
    matches!(expr.kind, ExprKind::MethodCall(..))
        && cx
            .typeck_results()
            .type_dependent_def_id(expr.hir_id)
            .is_some_and(|id| {
                cx.tcx.item_name(id).as_str() == method && canonical_path(cx, id).starts_with(home)
            })
}

/// Whether this is a `Result`, and not a type whose variants have the same names.
fn is_result(cx: &LateContext<'_>, expr: &Expr<'_>) -> bool {
    matches!(cx.typeck_results().expr_ty(expr).peel_refs().kind(),
        ty::Adt(adt, _) if canonical_path(cx, adt.did()) == "core::result::Result")
}

/// Whether the expression is true for every error: `is_err()`,
/// `err().is_some()`, `ok().is_none()` or `matches!(.., Err(_))`.
fn accepts_any_error(cx: &LateContext<'_>, expr: &Expr<'_>) -> bool {
    match expr.kind {
        ExprKind::MethodCall(_, receiver, ..) => {
            calls(cx, expr, "core::result::", "is_err")
                || calls(cx, expr, "core::option::", "is_some")
                    && calls(cx, receiver, "core::result::", "err")
                || calls(cx, expr, "core::option::", "is_none")
                    && calls(cx, receiver, "core::result::", "ok")
        }
        // The first arm that is not for `Ok` decides, wherever it stands.
        ExprKind::Match(matched, arms, _) if is_result(cx, matched) => {
            let oks = arms
                .iter()
                .take_while(|arm| variant_fields(arm.pat, "Ok").is_some())
                .count();
            let only_errors_left = || {
                arms[..oks]
                    .iter()
                    .any(|arm| arm.guard.is_none() && is_any(arm.pat, "Ok"))
            };
            arms.get(oks).is_some_and(|arm| {
                arm.guard.is_none()
                    && is_bool(arm.body, true)
                    && (is_any(arm.pat, "Err")
                        || matches!(arm.pat.kind, PatKind::Wild) && only_errors_left())
            })
        }
        _ => false,
    }
}

/// Whether the expression is false for every error and true for every success:
/// `is_ok()`, `ok().is_some()`, `err().is_none()` or `matches!(.., Ok(_))`. Its
/// opposite accepts any error.
fn accepts_any_success(cx: &LateContext<'_>, expr: &Expr<'_>) -> bool {
    match expr.kind {
        ExprKind::MethodCall(_, receiver, ..) => {
            calls(cx, expr, "core::result::", "is_ok")
                || calls(cx, expr, "core::option::", "is_some")
                    && calls(cx, receiver, "core::result::", "ok")
                || calls(cx, expr, "core::option::", "is_none")
                    && calls(cx, receiver, "core::result::", "err")
        }
        ExprKind::Match(matched, [first, rest], _) if is_result(cx, matched) => {
            first.guard.is_none()
                && (is_any(first.pat, "Ok")
                    && is_bool(first.body, true)
                    && is_bool(rest.body, false)
                    || is_any(first.pat, "Err")
                        && is_bool(first.body, false)
                        && is_bool(rest.body, true))
        }
        _ => false,
    }
}

/// Whether the expression is this literal, as in `matches!`, in braces or not.
fn is_bool(expr: &Expr<'_>, wanted: bool) -> bool {
    match expr.kind {
        ExprKind::Lit(lit) => lit.node == LitKind::Bool(wanted),
        ExprKind::Block(block, _) => {
            block.stmts.is_empty() && block.expr.is_some_and(|tail| is_bool(tail, wanted))
        }
        _ => false,
    }
}

/// Whether the pattern takes this variant whatever it holds.
fn is_any(pat: &Pat<'_>, variant: &str) -> bool {
    variant_fields(pat, variant).is_some_and(|fields| {
        fields
            .iter()
            .all(|field| matches!(field.kind, PatKind::Wild))
    })
}

/// What the pattern holds, if it is for this variant.
fn variant_fields<'a>(pat: &Pat<'a>, variant: &str) -> Option<&'a [Pat<'a>]> {
    let PatKind::TupleStruct(QPath::Resolved(_, path), fields, _) = pat.kind else {
        return None;
    };
    (path.segments.last()?.ident.as_str() == variant).then_some(fields)
}

/// Whether the error says nothing beyond its type: a poisoned lock, a closed
/// channel, or the payload of a panic or of a failed downcast.
fn tells_nothing<'tcx>(cx: &LateContext<'tcx>, error: ty::Ty<'tcx>) -> bool {
    let ty::Adt(adt, args) = error.kind() else {
        return false;
    };
    if adt.is_box() {
        return matches!(args.type_at(0).kind(), ty::Dynamic(bounds, ..)
            if bounds.principal_def_id().is_some_and(|id| canonical_path(cx, id) == "core::any::Any"));
    }
    cx.tcx.crate_name(adt.did().krate).as_str() == "std"
        && matches!(
            cx.tcx.item_name(adt.did()).as_str(),
            "PoisonError" | "RecvError" | "SendError"
        )
}

/// Looks for a read of one local variable.
struct Reads {
    local: HirId,
    found: bool,
}

impl<'v> Visitor<'v> for Reads {
    fn visit_expr(&mut self, expr: &'v Expr<'v>) {
        if let ExprKind::Path(QPath::Resolved(_, path)) = expr.kind {
            self.found |= path.res == Res::Local(self.local);
        }
        intravisit::walk_expr(self, expr);
    }
}

/// Whether this is a `map_err` whose closure ignores an error worth keeping,
/// under a name or not.
fn drops_the_cause(cx: &LateContext<'_>, expr: &Expr<'_>) -> bool {
    let ExprKind::MethodCall(_, _, [argument], _) = expr.kind else {
        return false;
    };
    let ExprKind::Closure(closure) = argument.kind else {
        return false;
    };
    if !calls(cx, expr, "core::result::", "map_err") {
        return false;
    }
    let body = cx.tcx.hir_body(closure.body);
    let [cause] = body.params else {
        return false;
    };
    let ignored = match cause.pat.kind {
        PatKind::Wild => true,
        // Without the underscore, rustc itself reports an unused cause.
        PatKind::Binding(_, local, name, None) if name.as_str().starts_with('_') => {
            let mut reads = Reads {
                local,
                found: false,
            };
            reads.visit_expr(body.value);
            !reads.found
        }
        _ => false,
    };
    ignored && !tells_nothing(cx, cx.typeck_results().pat_ty(cause.pat))
}

/// Whether other crates can name the type at this place. A field counts by its
/// own visibility, since its struct may be public while it is not.
fn is_public_api(cx: &LateContext<'_>, ty: &Ty<'_, AmbigArg>) -> bool {
    let private_field = cx
        .tcx
        .hir_parent_iter(ty.hir_id)
        .find_map(|(_, node)| match node {
            Node::Field(field) => Some(!cx.tcx.visibility(field.def_id).is_public()),
            _ => None,
        });
    private_field != Some(true)
        && cx
            .effective_visibilities
            .is_exported(ty.hir_id.owner.def_id)
}

/// The testing suite reports failures to a person as text.
fn is_testing_suite(cx: &LateContext<'_>) -> bool {
    cx.tcx
        .crate_name(LOCAL_CRATE)
        .as_str()
        .starts_with("testing_")
}

fn is_simulation(cx: &LateContext<'_>) -> bool {
    !HOST.contains(&cx.tcx.crate_name(LOCAL_CRATE).as_str())
}

impl<'tcx> LateLintPass<'tcx> for Marrow {
    fn check_item(&mut self, cx: &LateContext<'tcx>, item: &'tcx Item<'tcx>) {
        // Macros expand downstream, so the seal on Event is technically public.
        // This lint is the hard door: an impl of a sealed trait is rejected
        // unless it comes from one of the sanctioned macro expansions.
        if let ItemKind::Impl(imp) = item.kind {
            let sealed_trait = imp
                .of_trait
                .and_then(|of_trait| of_trait.trait_ref.path.res.opt_def_id())
                .is_some_and(|id| SEALED_TRAITS.contains(&canonical_path(cx, id).as_str()));
            if sealed_trait && !from_event_macro(item.span, cx) {
                cx.emit_span_lint(MARROW_HANDWRITTEN_EVENT, item.span, HandwrittenEvent);
            }
            return;
        }
        if !is_simulation(cx) {
            return;
        }
        let ty = || {
            let ty = cx.tcx.type_of(item.owner_id);
            ty.instantiate_identity().skip_norm_wip()
        };
        // `thread_local!` declares a constant key to a hidden static.
        let (name, remembers) = match item.kind {
            ItemKind::Static(Mutability::Mut, name, ..) => (name, true),
            ItemKind::Static(_, name, ..) => (name, !ty().is_freeze(cx.tcx, cx.typing_env())),
            ItemKind::Const(name, ..) => {
                let key = matches!(ty().kind(), ty::Adt(adt, _)
                    if canonical_path(cx, adt.did()) == "std::thread::local::LocalKey");
                (name, key)
            }
            _ => return,
        };
        if remembers {
            cx.emit_span_lint(MARROW_HIDDEN_MEMORY, name.span, HiddenMemory);
        }
    }

    fn check_ty(&mut self, cx: &LateContext<'tcx>, ty: &'tcx Ty<'tcx, AmbigArg>) {
        // Signatures only: a body may pass text around before it wraps it.
        if cx.enclosing_body.is_none()
            && is_text_result(cx, ty)
            && !is_testing_suite(cx)
            && is_public_api(cx, ty)
        {
            cx.emit_span_lint(MARROW_UNTYPED_ERROR, ty.span, UntypedError);
        }
    }

    fn check_expr(&mut self, cx: &LateContext<'tcx>, expr: &'tcx Expr<'tcx>) {
        let vague = if is_negated(cx, expr) {
            accepts_any_success(cx, expr)
        } else {
            accepts_any_error(cx, expr)
        };
        if vague && is_asserted(cx, expr) {
            cx.emit_span_lint(MARROW_VAGUE_FAILURE, expr.span, VagueFailure);
        }
        if drops_the_cause(cx, expr) {
            cx.emit_span_lint(MARROW_LOST_CAUSE, expr.span, LostCause);
        }
        if !is_simulation(cx) {
            return;
        }
        // Inspect the resolved function, including aliases and function references.
        let def = match expr.kind {
            ExprKind::Path(_) => match cx.typeck_results().expr_ty(expr).kind() {
                ty::FnDef(id, _) => *id,
                _ => return,
            },
            ExprKind::MethodCall(..) => {
                let Some(id) = cx.typeck_results().type_dependent_def_id(expr.hir_id) else {
                    return;
                };
                id
            }
            _ => return,
        };
        if !matches!(cx.tcx.item_name(def).as_str(), "now" | "elapsed") {
            return;
        }
        let Some(impl_id) = cx.tcx.impl_of_assoc(def) else {
            return;
        };
        let owner = cx
            .tcx
            .type_of(impl_id)
            .instantiate_identity()
            .skip_norm_wip();
        let ty::Adt(adt, _) = owner.kind() else {
            return;
        };
        if matches!(
            canonical_path(cx, adt.did()).as_str(),
            "std::time::Instant" | "std::time::SystemTime"
        ) {
            cx.emit_span_lint(MARROW_SIMULATION_WALL_CLOCK, expr.span, WallClock);
        }
    }
}
