#![feature(default_field_values, rustc_private)]

extern crate rustc_errors;
extern crate rustc_hir;
extern crate rustc_lint;
extern crate rustc_macros;
extern crate rustc_middle;
extern crate rustc_session;
extern crate rustc_span;

use dylint_linting::{declare_lint, declare_lint_pass};
use rustc_hir::def_id::{DefId, LOCAL_CRATE};
use rustc_hir::{Expr, ExprKind, Item, ItemKind, Mutability};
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

declare_lint_pass!(Marrow => [MARROW_SIMULATION_WALL_CLOCK, MARROW_HIDDEN_MEMORY, MARROW_HANDWRITTEN_EVENT]);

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

    fn check_expr(&mut self, cx: &LateContext<'tcx>, expr: &'tcx Expr<'tcx>) {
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
