import contextlib
import io
import json
import os
import re
import subprocess
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest import mock

import consistency


ROOT = Path(__file__).resolve().parent.parent
CONTENT_BRICK = """use eng_brick::{ManifestError, NativeBrick};
pub fn brick(items: art::Content) -> Result<NativeBrick, ManifestError> { NativeBrick::new(move || items.read()) }
"""
SCHEMA = 'pub const ALL: &[Spec] = &[Spec {\n        name: "step",\n}];\n'


class Consistency(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))

    def write(self, name, content=""):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content)

    def check(self, rule):
        return list(rule(self.root))

    def test_the_real_tree(self):
        for rule in consistency.RULES:
            with self.subTest(rule=rule.__name__):
                self.assertEqual(list(rule(ROOT)), [])

    def test_the_real_tree_is_really_read(self):
        # An empty search would pass every rule above.
        self.assertGreater(len(list(consistency.product_sources(ROOT))), 20)
        self.assertIn("step", consistency.command_names(ROOT))
        codes = {code for path in consistency.product_sources(ROOT)
                 for code in consistency.CODE.findall(consistency.product_text(path))}
        self.assertLessEqual({"platform.no_adapter", "scene.invalid_format", "runtime.failed"}, codes)
        self.assertIn("tools/process/sync.sh", {place.split(":")[0] for place, _ in consistency.shell_text(ROOT)})

    def test_only_a_checkout_can_pass(self):
        # A mistyped path is an empty tree, and an empty tree breaks no rule.
        for root, status in ((ROOT, 0), (self.root, 2), (self.root / "typo", 2)):
            with (self.subTest(root=root), mock.patch("sys.argv", ["consistency.py", str(root)]),
                  contextlib.redirect_stderr(io.StringIO()) as errors):
                self.assertEqual(consistency.main(), status)
                self.assertEqual("is not a Marrow checkout" in errors.getvalue(), status == 2)

    def test_a_brick_crate_is_a_product_crate(self):
        self.write("bricks/render-retro/Cargo.toml", '[package]\nname = "brick-render-retro"\n')
        self.write("bricks/render-retro/src/lib.rs", """
/// ```compile_fail
/// ```
#[allow(clippy::disallowed_methods)]
fn f() { fail("retro.no_palette"); flag("--palette"); }
""")
        self.write("docs/plans/07.md", "- [x] Add `bricks/render-retro/src/palette.rs`\n")
        for rule in (consistency.undocumented_codes, consistency.undocumented_settings,
                     consistency.missing_plan_files, consistency.loose_compile_failures, consistency.silenced_bans):
            with self.subTest(rule=rule.__name__):
                self.assertEqual(len(self.check(rule)), 1)
        # Cargo selects a package by its name, which need not be its folder's.
        self.assertEqual(self.check(consistency.unmutated_crates), ["checks/mutants.sh: add -p brick-render-retro"])
        self.assertEqual(self.check(consistency.unchecked_compile_failures),
                         ["checks/verify.sh: add -p brick-render-retro to the nightly documentation tests"])

    def test_a_ban_names_a_function_that_others_can_call(self):
        access = (ROOT / "engine/eng-gpu/src/access.rs").read_text()
        bans = tomllib.loads((ROOT / "clippy.toml").read_text())["disallowed-methods"]
        gpu = [ban for ban in bans if ban["path"].startswith("wgpu::")]
        self.assertEqual(len(gpu), 4)
        for ban in gpu:
            with self.subTest(ban=ban["path"]):
                # A renderer brick gets GpuAccess and Frame, and nothing else of eng-gpu.
                public = re.split(r"\binside eng-gpu\b", ban["reason"])[0]
                names = re.findall(r"\beng_gpu::(\w+)::(\w+)", public)
                self.assertTrue(names, ban["reason"])
                for owner, name in names:
                    blocks = re.findall(rf"^impl {owner}\b.*?^}}", access, re.M | re.S)
                    self.assertIn(f"    pub fn {name}(", "".join(blocks))
                for private in ("configure_surface", "acquire", "open_device"):
                    self.assertNotIn(private, public)

    def test_every_error_code_is_documented(self):
        self.write("tools/eng-control/src/schema.rs", SCHEMA)
        self.write("engine/eng-gpu/src/lib.rs", '''
// "comment.only" is not a code.
fn f() { fail("platform.no_adapter"); open("game.toml"); }
#[cfg(test)]
mod tests { fn g() { fail("fixture.bad_input"); } }
''')
        self.write("docs/lld/06-platform.md", "`platform.no_adapter_found`, `platform.*`\n")
        self.assertEqual(len(self.check(consistency.undocumented_codes)), 1)
        self.assertIn("`platform.no_adapter`", self.check(consistency.undocumented_codes)[0])
        # Only the LLD counts: a plan is history, and the rest explains the design.
        for page in ("docs/plans/06-platform.md", "docs/wiki/kernel.md", "docs/rust-guardrails.md", "README.md"):
            self.write(page, "`platform.no_adapter`\n")
            self.assertEqual(len(self.check(consistency.undocumented_codes)), 1, page)
        self.write("docs/lld/06-platform.md", "`platform.no_adapter`\n")
        self.assertEqual(self.check(consistency.undocumented_codes), [])

    def test_every_setting_is_documented(self):
        self.write("tools/eng-cli/src/lib.rs", 'match arg { "--frames" => 1, _ => 0 }')
        self.write("testing-suite/scenarios/src/gpu.rs", 'const NAME: &str = "ENG_WINDOWED_PROOF";')
        self.write("docs/lld/03-control-api.md", "`--frames-per-second`, `ENG_WINDOWED`")
        self.assertEqual(len(self.check(consistency.undocumented_settings)), 2)
        self.write("docs/lld/03-control-api.md", "`--frames N`, `ENG_WINDOWED_PROOF=1`")
        self.assertEqual(self.check(consistency.undocumented_settings), [])

    def test_every_command_has_a_row(self):
        self.write("tools/eng-control/src/schema.rs", SCHEMA)
        self.write("docs/lld/03-control-api.md", "`step` is mentioned, but not in the table.\n")
        self.assertEqual(len(self.check(consistency.undocumented_commands)), 1)
        self.write("docs/lld/03-control-api.md", "| `step` | Session |\n")
        self.assertEqual(self.check(consistency.undocumented_commands), [])

    def test_a_design_answers_every_vision_rule(self):
        rules = "## Vision check\n\n| Rule | Question |\n| --- | --- |\n| V1 | Who starts it? |\n| V2 | Who remembers? |\n"
        good = ("## Vision check\n\n| V1 | The entity sends the request itself ([events](#events)). |\n"
                "| V2 | Asks Ben: the brick would need a cache ([D042](d)). |\n")
        self.write("AGENTS.md", rules)
        page = "docs/lld/07-render-retro.md"
        for name, body, expected in (
            ("complete", good, []),
            ("no section", "# LLD 07\n", ["V1", "V2"]),
            ("a missing rule", good.replace("| V2 |", "| other |"), ["V2"]),
            ("a repeated rule", good + "| V1 | The entity sends it once more ([events](#events)). |\n", ["V1"]),
            ("an empty yes", good.replace("The entity sends the request itself ([events](#events)).", "Yes ([a](b))"), ["V1"]),
            ("no evidence", good.replace("([events](#events))", "as always"), ["V1"]),
            ("a rule from elsewhere", good.replace("## Vision check", "## Other"), ["V1", "V2"]),
        ):
            with self.subTest(name):
                self.write(page, "**Draft.**\n\n" + body)
                errors = self.check(consistency.unfit_designs)
                self.assertEqual([re.search(r"\bV\d+\b", error)[0] for error in errors], expected)

    def test_a_new_vision_rule_reopens_every_design(self):
        self.write("AGENTS.md", "## Vision check\n\n| V1 | Who starts it? |\n")
        self.write("docs/lld/08-input.md", "**Draft.**\n\n## Vision check\n\n| V1 | The host sends each key press ([flow](#flow)). |\n")
        self.assertEqual(self.check(consistency.unfit_designs), [])
        self.write("AGENTS.md", "## Vision check\n\n| V1 | Who starts it? |\n| V2 | Who remembers? |\n")
        self.assertEqual(len(self.check(consistency.unfit_designs)), 1)
        # Without the rules, every design would pass.
        self.write("AGENTS.md", "## Mission\n")
        self.assertEqual(len(self.check(consistency.unfit_designs)), 1)

    def test_an_outline_answers_once_it_has_a_plan(self):
        self.write("AGENTS.md", "## Vision check\n\n| V1 | Who starts it? |\n")
        self.write("docs/lld/06-platform.md", "**Approved.** It came before the rule.\n")
        self.write("docs/lld/08-input.md", "# LLD 08\n\n**Outline.** Needs 01.\n")
        self.assertEqual(self.check(consistency.unfit_designs), [])
        self.write("docs/plans/08-input.md", "# Plan\n")
        self.assertEqual(len(self.check(consistency.unfit_designs)), 1)

    def test_the_vision_check_cannot_be_dropped(self):
        for rule in ("unfit_designs", "unreviewed_designs", "asking_renderers", "removed_gates"):
            self.assertIn(getattr(consistency, rule), consistency.RULES)
        rules = re.findall(r"^\| V(\d+) \|", consistency.section((ROOT / "AGENTS.md").read_text(), "Vision check"), re.M)
        # Rules are only ever added. Raise the floor with each new one.
        self.assertGreaterEqual(len(rules), 10)
        self.assertEqual(rules, [str(number) for number in range(1, len(rules) + 1)])
        # A design is never excused later.
        self.assertEqual(consistency.BEFORE_VISION_CHECK,
                         {"00", "01", "01a", "02", "03", "04", "05", "06", "10a", "15a"})
        self.assertEqual(self.check(consistency.removed_gates), [
            "checks/verify.sh: run `python3 checks/consistency.py` on a line of its own",
            "checks/verify.sh: keep test_consistency in the unittest line",
            "checks/verify.sh: keep test_vision_review in the unittest line",
            ".github/workflows/guardrails.yml: run `bash checks/verify.sh` on every pull_request, "
            "with no condition and no continue-on-error"])

    def test_a_gate_that_is_switched_off_is_missing(self):
        verify, workflow = (ROOT / "checks/verify.sh").read_text(), (ROOT / ".github/workflows/guardrails.yml").read_text()
        gate, step = "python3 checks/consistency.py", "      - run: bash checks/verify.sh\n"
        for name, script, ci, count in (
            ("as it is", verify, workflow, 0),
            ("commented out", verify.replace(gate, "# " + gate), workflow, 1),
            ("ignored failure", verify.replace(gate, gate + " || true"), workflow, 1),
            ("no set -e", verify.replace("set -euo pipefail", ""), workflow, 1),
            ("no test", verify.replace(" test_consistency", ""), workflow, 1),
            ("step gone", verify, workflow.replace(step, ""), 1),
            ("step commented out", verify, workflow.replace(step, "#" + step), 1),
            ("step may fail", verify, workflow.replace(step, step + "        continue-on-error: true\n"), 1),
            ("step has a condition", verify, workflow.replace(step, step + "        if: false\n"), 1),
            ("not on pull requests", verify, workflow.replace("  pull_request:\n", ""), 1),
            ("only some paths", verify, workflow.replace("  pull_request:\n", "  pull_request:\n    paths: [kernel/**]\n"), 1),
        ):
            with self.subTest(name):
                self.write("checks/verify.sh", script)
                self.write(".github/workflows/guardrails.yml", ci)
                self.assertEqual(len(self.check(consistency.removed_gates)), count)

    def test_a_brick_that_draws_sends_nothing(self):
        draws = '[systems.present]\nphase = "draw"\nreceives = ["retro/DrawSprite"]\n'
        self.write("bricks/retro/brick.toml", draws)
        self.write("bricks/tween/brick.toml", '[systems.run]\nphase = "simulate"\nsends = ["tween/Moved"]\n')
        self.assertEqual(self.check(consistency.asking_renderers), [])
        self.write("bricks/retro/brick.toml", draws + '[systems.ask]\nphase = "prepare"\nsends = ["retro/Refresh"]\n')
        errors = self.check(consistency.asking_renderers)
        self.assertEqual(len(errors), 1)
        self.assertIn("retro/Refresh", errors[0])
        # Agents copy the test bricks, so they keep the rule too.
        self.write("bricks/retro/brick.toml", draws)
        self.write("testing-suite/bricks/screen/brick.toml", '[systems.ask]\nphase = "prepare"\nsends = ["screen/Refresh"]\n[systems.line]\nphase = "draw"\n')
        self.assertEqual(len(self.check(consistency.asking_renderers)), 1)

    def test_a_brick_that_reads_content_sends_nothing(self):
        manifest = "bricks/audio/brick.toml"
        reads = '[systems.play]\nphase = "simulate"\n'
        self.write("Cargo.toml", '[workspace.dependencies]\ncontent = { package = "eng-assets", path = "engine/eng-assets" }')
        for dependency in ('[dependencies]\ncontent.workspace = true',
                           '[dependencies]\neng-assets = { path = "../../engine/eng-assets" }',
                           '[target."cfg(unix)".dependencies]\nart = { package = "eng-assets", version = "1" }'):
            self.write("bricks/audio/Cargo.toml", dependency)
            self.write(manifest, reads + 'sends = ["audio/Done"]\n')
            errors = self.check(consistency.asking_renderers)
            self.assertEqual(len(errors), 1)
            self.assertIn("audio/Done", errors[0])
            self.assertIn("eng-assets", errors[0])
            self.write(manifest, reads)
            self.assertEqual(self.check(consistency.asking_renderers), [])

    def write_a_game_with_a_content_brick(self):
        self.write("Cargo.toml", """
[workspace]
members = ["kernel/eng-brick", "engine/eng-assets", "bricks/paint", "testing-suite/scenarios"]
resolver = "3"
""")
        self.write("engine/eng-assets/Cargo.toml", '[package]\nname = "eng-assets"\nversion = "0.1.0"\nedition = "2024"\n')
        self.write("engine/eng-assets/src/lib.rs", """
#[derive(Clone, Copy)]
pub struct Content;
impl Content { pub fn read(&self) -> u32 { 42 } }
""")
        self.write("kernel/eng-brick/Cargo.toml", '[package]\nname = "eng-brick"\nversion = "0.1.0"\nedition = "2024"\n')
        self.write("kernel/eng-brick/src/lib.rs", """
pub struct ManifestError;
pub struct NativeBrick(Box<dyn Fn() -> u32>);
impl NativeBrick {
    pub fn new(system: impl Fn() -> u32 + 'static) -> Result<Self, ManifestError> { Ok(Self(Box::new(system))) }
    pub fn run(&self) -> u32 { (self.0)() }
}
""")
        for folder, name in [("bricks/paint", "paint"), ("testing-suite/scenarios", "gallery")]:
            self.write(f"{folder}/Cargo.toml", f"""
[package]
name = "{name}"
version = "0.1.0"
edition = "2024"
[dependencies]
art = {{ package = "eng-assets", path = "../../engine/eng-assets" }}
eng-brick = {{ path = "../../kernel/eng-brick" }}
""" + ('paint = { path = "../../bricks/paint" }\n' if name == "gallery" else ""))
        self.write("bricks/paint/brick.toml", '[systems.paint]\nphase = "draw"\n')
        self.write("bricks/paint/src/lib.rs", CONTENT_BRICK)
        self.write("Cargo.lock", 'version = 4\n' + ''.join(
            f'[[package]]\nname = "{name}"\nversion = "0.1.0"\n' +
            (f'dependencies = {json.dumps(needs)}\n' if needs else '')
            for name, needs in (("eng-assets", []), ("eng-brick", []), ("gallery", ["eng-assets", "eng-brick", "paint"]),
                                ("paint", ["eng-assets", "eng-brick"]))))

    def test_entities_cannot_read_content(self):
        self.assertIn(consistency.entity_content_reads, consistency.RULES)
        self.write_a_game_with_a_content_brick()
        game = "testing-suite/scenarios/src/lib.rs"
        host = """use art::Content as Assets;
pub fn build(items: Assets, link: fn(Assets)) { link(items) }
pub fn every_tick(_: impl Fn() -> u32) {}
pub struct Events;
impl Events { pub fn read(&self) -> u32 { 1 } }
pub fn listen(events: Events) { every_tick(move || events.read()) }
"""
        self.write(game, host)
        self.assertEqual(self.check(consistency.entity_content_reads), [])
        for read in ("items.read()", "Assets::read(&items)"):
            with self.subTest(read=read):
                self.write(game, host + f"pub fn define(items: Assets) {{ every_tick(move || {read}) }}")
                errors = self.check(consistency.entity_content_reads)
                self.assertEqual(len(errors), 1)
                self.assertIn("Content::read", errors[0])
                self.assertIn("pass Content to a brick", errors[0])
                self.assertIn(f"{game}:7", errors[0])

    def test_a_brick_cannot_read_content_for_an_entity(self):
        self.write_a_game_with_a_content_brick()
        brick, game = "bricks/paint/src/lib.rs", "testing-suite/scenarios/src/lib.rs"
        self.write("bricks/paint/src/shades.rs", "pub fn shade(items: art::Content) -> u32 { items.read() }\n")
        self.write(game, "use eng_brick::{ManifestError, NativeBrick};\n"
                   "pub fn build(items: art::Content) -> Result<NativeBrick, ManifestError> { paint::brick(items) }\n")
        inside = CONTENT_BRICK + "mod shades;\npub(crate) fn twice(items: art::Content) -> u32 { shades::shade(items) * 2 }\n"
        self.write(brick, inside)
        self.assertEqual(self.check(consistency.entity_content_reads), [])
        method = "impl Shades {\n    pub fn shade(&self) -> u32 { self.0.read() }\n}\n"
        for exposed, call, named in (
            ("pub fn shade(items: art::Content) -> u32 { items.read() }\n", "paint::shade(items)", "fn shade"),
            ("use art::Content as Art;\npub fn shade(\n    items: Art,\n) -> u32 {\n    items.read()\n}\n",
             "paint::shade(items)", "fn shade"),
            ("pub struct Shades(pub art::Content);\n" + method, "paint::Shades(items).shade()", "fn shade"),
            ("pub mod shades;\n", "paint::shades::shade(items)", "mod shades"),
            ("mod shades;\npub use shades::shade;\n", "paint::shade(items)", "use shades"),
            ("mod shades;\npub use {shades::shade};\n", "paint::shade(items)", "use {shades"),
            ('pub extern "C" fn shade(items: &art::Content) -> u32 {\n    items.read()\n}\n', "paint::shade(&items)",
             'extern "C" fn shade'),
            ("pub trait Shade {\n    fn shade(&self) -> u32;\n}\n"
             "impl Shade for art::Content {\n    fn shade(&self) -> u32 { self.read() }\n}\n",
             "paint::Shade::shade(&items)", "trait Shade"),
        ):
            with self.subTest(exposed=exposed):
                self.write(brick, CONTENT_BRICK + exposed)
                self.write(game, f"pub fn define(items: art::Content) -> u32 {{ {call} }}\n")
                errors = self.check(consistency.entity_content_reads)
                self.assertEqual(len(errors), 1)
                self.assertIn(f"{brick}: ", errors[0])
                self.assertIn(f"pub {named}", errors[0])
                self.assertIn("return NativeBrick", errors[0])

    def test_a_constructor_may_name_the_path_of_native_brick(self):
        self.write_a_game_with_a_content_brick()
        self.write("bricks/paint/src/kinds.rs", "pub use eng_brick::{ManifestError, NativeBrick};\n")
        self.write("testing-suite/scenarios/src/lib.rs",
                   "pub fn build(items: art::Content) -> eng_brick::NativeBrick { paint::brick(items) }\n"
                   "pub fn attempt(items: art::Content) -> Result<eng_brick::NativeBrick, eng_brick::ManifestError> "
                   "{ paint::try_brick(items) }\n")
        for path in ("eng_brick", "::eng_brick", "crate::kinds", "self::kinds"):
            with self.subTest(path=path):
                self.write("bricks/paint/src/lib.rs", f"""mod kinds;
pub fn brick(items: art::Content) -> {path}::NativeBrick {{
    match try_brick(items) {{ Ok(brick) => brick, Err(_) => std::process::abort() }}
}}
pub fn try_brick(items: art::Content) -> Result<{path}::NativeBrick, {path}::ManifestError> {{
    kinds::NativeBrick::new(move || items.read())
}}
""")
                self.assertEqual(self.check(consistency.entity_content_reads), [])

    def test_a_ticked_step_names_files_that_exist(self):
        self.write("docs/plans/04.md", "- [ ] Add `tools/a/tests/later.rs`\n- [x] Add `tools/a/tests/graph.rs`\n")
        self.assertEqual(len(self.check(consistency.missing_plan_files)), 1)
        self.write("tools/a/tests/graph.rs")
        self.assertEqual(self.check(consistency.missing_plan_files), [])

    def test_a_finished_task_made_its_files(self):
        task = "### Task 3: The store\n\n- Create: `engine/a/src/access.rs`, `engine/a/src/store.rs` (new), `src/lib.rs`\n"
        self.write("engine/a/src/access.rs")
        self.write("docs/plans/06.md", task + "\n- [x] One\n- [ ] Two\n\n### Task 4\n\n- [x] Three\n")
        self.assertEqual(self.check(consistency.missing_plan_files), [])
        self.write("docs/plans/06.md", task + "\n- [x] One\n- [x] Two\n\n### Task 4\n\n- [ ] Three\n")
        self.assertEqual(len(self.check(consistency.missing_plan_files)), 1)
        self.assertIn("engine/a/src/store.rs", self.check(consistency.missing_plan_files)[0])
        self.write("engine/a/src/store.rs")
        self.assertEqual(self.check(consistency.missing_plan_files), [])

    def test_nothing_is_built_before_its_plan_is_approved(self):
        self.write("docs/lld/06.md", "Approved; plan in [plan 06](../plans/06.md) awaiting approval.\n")
        self.write("docs/plans/06.md", "- Create: `engine/eng-gpu/Cargo.toml`, `src/lib.rs`\n")
        self.assertEqual(self.check(consistency.built_before_approval), [])
        self.write("engine/eng-gpu/Cargo.toml")
        self.assertEqual(len(self.check(consistency.built_before_approval)), 1)
        self.write("docs/lld/06.md", "Approved; [plan 06](../plans/06.md) approved.\n")
        self.assertEqual(self.check(consistency.built_before_approval), [])

    def test_a_compile_failure_names_its_error(self):
        self.write("kernel/eng-core/src/lib.rs", "/// ```compile_fail\n/// ```\n")
        self.assertEqual(len(self.check(consistency.loose_compile_failures)), 1)
        self.write("kernel/eng-core/src/lib.rs", "/// ```compile_fail,E0277\n/// ```\n")
        self.assertEqual(self.check(consistency.loose_compile_failures), [])
        # The code is compared only where verify.sh runs nightly.
        self.write("checks/verify.sh", 'cargo +"$nightly" test --doc -p eng-brick\ncargo test --doc -p eng-core\n')
        self.assertEqual(len(self.check(consistency.unchecked_compile_failures)), 1)
        self.write("checks/verify.sh", '# cargo +"$nightly" test --doc -p eng-core\n')
        self.assertEqual(len(self.check(consistency.unchecked_compile_failures)), 1)
        self.write("checks/verify.sh", 'cargo +"$nightly" test --doc -p eng-brick -p eng-core\n')
        self.assertEqual(self.check(consistency.unchecked_compile_failures), [])

    def test_a_banned_call_has_one_home(self):
        place = "engine/eng-platform/src/windowed.rs"
        ban = '#[expect(\n    clippy::disallowed_methods,\n    reason = "One [parser]."\n)]\n'
        home = f"{ban}pub fn adapter_override_from_env() {{\n    read();\n}}\n"
        self.write(place, home)
        self.assertEqual(self.check(consistency.silenced_bans), [])
        for extra in (
            f"{ban}#[inline]\n/// Again.\npub(crate) fn second() {{}}\n",
            f"fn second() {{\n    {ban}    let value = read();\n}}\n",
            "#[allow(clippy::disallowed_methods)]\nfn second() {}\n",
            "#![allow(clippy::disallowed_methods)]\n",
            "#[allow(clippy::disallowed_methods)]\nmod helpers {\n    fn second() {}\n}\n",
            "#[allow(clippy::disallowed_methods)]\nimpl Host {\n    fn second() {}\n}\n",
            "mod inner {\n    #[allow(clippy::disallowed_methods)]\n    static HOOK: fn() = read;\n}\n",
            "#[allow(clippy::all)]\nfn second() {}\n",
            '#[expect(clippy::map_err_ignore, reason = "short")]\nfn second() {}\n',
        ):
            with self.subTest(extra=extra):
                self.write(place, home + extra)
                self.assertEqual(len(self.check(consistency.silenced_bans)), 1)
        # A statement inside the owner is the owner's.
        self.write(place, f"pub fn adapter_override_from_env() {{\n    if true {{\n        {ban}        let v = read();\n    }}\n}}\n")
        self.assertEqual(self.check(consistency.silenced_bans), [])
        # Naming the lint in a reason, or denying it, silences nothing.
        self.write(place, home + '#[expect(dead_code, reason = "not clippy::disallowed_methods")]\nfn a() {}\n'
                   "#[deny(clippy::disallowed_methods)]\nfn b() {}\n")
        self.assertEqual(self.check(consistency.silenced_bans), [])
        self.write(place, "pub fn adapter_override_from_env() {}\n")
        self.assertEqual(len(self.check(consistency.silenced_bans)), 1)

    def test_an_approval_keeps_its_source(self):
        record = "# Log\n\n## D900\n\n- **Source:** {}\n"
        for source, accepted in (
            ("Ben approved it in chat on 2026-12-28 ([plan](p.md)).", False),
            ('Ben approved it in chat on 2026-12-28 ("aprove").', True),
            ("Ben merged [PR 33](https://example.com) and approved the LLD.", True),
            ("Issue 51 and its review.", True),
            ("Ben approved it, after a long review,\n  in chat on 2026-12-28.", False),
            ('Ben approved it, after a long review,\n  in chat on 2026-12-28: "yes".', True),
            ("Ben in chat on 2026-12-24 ([trace](t.md)), accepting both.", False),
            ("Ben in a call on 2026-12-29 ([trace](t.md)).", False),
            ('Ben in a call on 2026-12-29: "add them to the guardrails".', True),
        ):
            with self.subTest(source=source):
                self.write("docs/wiki/decisions.md", record.format(source))
                self.assertEqual(self.check(consistency.unsourced_approvals) == [], accepted)
        self.write("docs/lld/06.md", "**Approved by Ben on 2026-12-28.**\n")
        self.assertEqual(len(self.check(consistency.unsourced_approvals)), 1)
        self.write("docs/lld/06.md", "**Approved by Ben on 2026-12-28** ([D900](../wiki/decisions.md#d900)).\n")
        self.assertEqual(self.check(consistency.unsourced_approvals), [])
        # The record of one approval does not vouch for another beside it.
        both = ('**Approved by Ben ([D900](../wiki/decisions.md#d900)); [plan](p.md) approved by Ben in chat'
                ' on 2026-12-28{}.** Needs "nothing".\n')
        self.write("docs/lld/06.md", both.format(""))
        self.assertEqual(len(self.check(consistency.unsourced_approvals)), 1)
        for words in (' ("Yes, I approved it")', ' ("Yes. Go ahead.")', ': "Yes"', ' — "Yes"', ' – "Yes"'):
            with self.subTest(words=words):
                self.write("docs/lld/06.md", both.format(words))
                self.assertEqual(self.check(consistency.unsourced_approvals), [])
        self.write("docs/lld/06.md", "Ready.\n")
        for text, accepted in (("Ben approved the scope in chat on 24 December 2026.", False),
                               ('Ben approved the scope in chat on 24 December 2026: "go".', True),
                               ("Ben approved the scope in chat. The [trace](../wiki/traceability.md#1-x) has it.", True)):
            with self.subTest(text=text):
                self.write("docs/plans/02.md", text + "\n")
                self.assertEqual(self.check(consistency.unsourced_approvals) == [], accepted)

    def test_shell_names_stay_literal(self):
        for line, accepted in (
            ("for name in $names; do", False),
            ("for d in $(ls plugins); do", False),
            ("for f in $@; do", False),
            ('for x in "$a" $names; do', False),
            ('for name in "${names[@]}"; do', True),
            ("echo \"$names\" | grep -qx \"$(basename \"$d\")\" || rm -rf \"$d\"", False),
            ('grep --fixed-strings "$name" list', True),
            ('grep -F -e "$name" list', True),
            ('grep -qe "$name" list', False),
            ('grep word "$file"', True),
            ('grep -e "$name" -e other list', False),
            ("grep -e 'literal' -e '\\$HOME' \"$file\"", True),
            ("grep -e '$HOME' \"$file\"", True),
            ('grep "it\'s $name \'here\'" list', False),
            ('grep "\\\\$name" list', False),
            ('grep "\\$name" list', True),
            ('grep -m 1 "$name" list', False),
            ('grep -m 1 word "$file"', True),
            ('grep -A2 word "$file"', True),
            ('grep -f "$patterns" "$file"', True),
            ('grep -e"$name" list', False),
            ('grep -xe"$name" list', False),
            ('grep -Fe"$name" list', True),
            ('grep -e"a $name" list', False),
            ('grep --regexp="a $name" list', False),
            ('grep -m1 "$name" list', False),
            ('grep -m1 word "$file"', True),
            ('grep -- -x"$name" list', False),
            ('grep -qE "^(a|$name)$" list', False),
            ('grep -qE "a;b&$name" list', False),
            ("grep -qE '^(a|b)$' \"$file\"", True),
            ('grep -q word list | sed "s/$name//"', True),
            ('found=$(grep -c word list) && echo "$name"', True),
            ('grep -q \\\n    "$name" list', False),
            ('grep -q word list # not "$name"', True),
            # Only a command counts, not a message or a pattern that says grep.
            ('echo "Missing grep" >&2; exit "$code"', True),
            ('echo "Use grep $name to check the list"', True),
            ('grep -F "grep $name" list', True),
            ('echo "$(grep "$name" list)"', False),
            ('if ! LC_ALL=C grep -q "$name" list; then', False),
            ('find . -print0 | xargs -0 grep "$name"', False),
            ('      - run: grep "$name" list', False),
            ('(cd lints && grep "$name" list)', False),
            ('grep -q "$(printf "a # b")$name" list', False),
            ('name=${line%% #*}; grep -q "$name" list', False),
            # Backticks run a command too, and a path names the same grep.
            ('found=`grep "$name" list`', False),
            ('found=`grep -F "$name" list`; echo "$found"', True),
            ('echo "`grep "$name" list`"', False),
            ('grep "`cat name`" list', False),
            ("grep '`cat name`' list", True),
            ("echo 'Use `grep $name` here'", True),
            ('/usr/bin/grep "$name" list', False),
            ('/usr/bin/grep -F "$name" list', True),
            ('egrep-like "$name" list', True),
            ("for f in checks/*.sh; do echo \"$f\"; done", True),
            ('echo "$names" | grep -qx "$base" || rm -rf "$d"', False),
            ('echo "$names" | grep -qxF -- "$base" || rm -rf "$d"', True),
            ("dpkg -L mesa | grep -E '\\.json$' | head -n 1", True),
            ("if ! ls /usr/share/*.json /etc/*.json >/dev/null; then", False),
            ('found=`ls *.json`', False),
            ('if ! /bin/ls "$dir"/*.json; then', False),
            ("echo 'Use `ls dir` here'", True),
            ("echo 'First; ls dir'", True),
            ("ls >list", True),
            ('grep <list -x "$name"', False),
            ('grep &>log "$name" list', False),
            ('grep -xF "$name" <<<"$names"', True),
            ("for name in `cat names`; do", False),
            ("for name in a b; do echo `date`; done", True),
            ('if ! compgen -G "/usr/share/*.json" >/dev/null; then', True),
            ("cargo tools --false-ls x", True),
            ("# for name in $names", True),
        ):
            with self.subTest(line=line):
                self.write("checks/a.sh", line + "\n")
                self.assertEqual(self.check(consistency.shell_traps) == [], accepted)

    def test_the_mutation_gate_covers_every_product_crate(self):
        self.write("checks/mutants.sh", "cargo mutants -p eng-core\n")
        self.write("kernel/eng-core/Cargo.toml")
        self.assertEqual(self.check(consistency.unmutated_crates), [])
        self.write("engine/eng-gpu/Cargo.toml")
        missing = ["checks/mutants.sh: add -p eng-gpu"]
        self.assertEqual(self.check(consistency.unmutated_crates), missing)
        # Only what the command really gets counts.
        for script, expected in (("cargo mutants -p eng-core\n# was -p eng-gpu\n", missing),
                                 ("cargo mutants -p eng-core # -p eng-gpu\n", missing),
                                 ("cargo mutants -p eng-core\necho cargo mutants -p eng-gpu\n", missing),
                                 ("cargo mutants -p eng-core -- --locked -p eng-gpu\n", missing),
                                 ("cargo mutants -p eng-core && echo -p eng-gpu\n", missing),
                                 ("cargo mutants -p eng-core > -p eng-gpu\n", missing),
                                 ("cargo mutants -p eng-core -p eng-gpu>log\n", []),
                                 ("cargo mutants -p eng-core 2>&1 -p eng-gpu 2>>log | tee log\n", []),
                                 ("cargo mutants -p eng-core &>log -p eng-gpu\n", []),
                                 ("cargo mutants -p eng-core & echo -p eng-gpu\n", missing),
                                 ("cargo mutants -p eng-core \">\" -p eng-gpu\n", []),
                                 ("echo \\\\\ncargo mutants -p eng-core -p eng-gpu\n", []),
                                 ("cargo mutants --in-diff \"$diff\" \\\n    -p eng-core \\\n    -p eng-gpu\n", [])):
            with self.subTest(script=script):
                self.write("checks/mutants.sh", script)
                self.assertEqual(self.check(consistency.unmutated_crates), expected)

    def test_the_mutation_gate_is_not_made_faster_by_believing_more(self):
        for script, refused in (
                ("cargo mutants -p eng-core --timeout-multiplier 3 -- --locked\n", None),
                ("cargo mutants -p eng-core ${missed:+--iterate}\n", None),
                ("# cargo mutants --in-place\necho cargo mutants --in-place\ncargo mutants -p eng-core\n", None),
                ("cargo mutants -p eng-core -- --locked --in-place\n", None),
                ("cargo mutants --in-place -p eng-core\n", "--in-place"),
                ("cargo mutants --in-diff \"$diff_file\" \\\n    -p eng-core \\\n    --in-place\n", "--in-place"),
                ("cargo mutants -p eng-core --baseline skip\n", "--baseline"),
                ("cargo mutants -p eng-core --baseline=skip\n", "--baseline"),
                ("cargo mutants -p eng-core --iterate\n", "--iterate"),
                # The check reads a word as the shell does.
                ("cargo mutants -p eng-core \"--in-place\"\n", "--in-place"),
                ("cargo mutants -p eng-core '--in-place'\n", "--in-place"),
                ("cargo mutants -p eng-core --in-pla\\ce\n", "--in-place"),
                ("cargo mutants -p eng-core \"--baseline=skip\"\n", "--baseline"),
                # A word it cannot read may hold any flag.
                ("fast=--in-place\ncargo mutants -p eng-core $fast\n", "$fast"),
                ("cargo mutants -p eng-core $missed_only\n", "$missed_only"),
                (": \"${missed_only:=--in-place}\"\ncargo mutants -p eng-core $missed_only\n", "$missed_only"),
                ("cargo mutants -p eng-core ${missed:+--in-place}\n", "${missed:+--in-place}"),
                # With :- the word is passed when nobody asked for --missed.
                ("cargo mutants -p eng-core ${missed:---iterate}\n", "${missed:---iterate}"),
                # Other words try fewer mutants, or none.
                ("cargo mutants -p eng-core --shard 0/8\n", "--shard"),
                ("cargo mutants -p eng-core --list\n", "--list"),
                ("cargo mutants -p eng-core --check\n", "--check"),
                ("cargo mutants -p eng-core -E .\n", "-E"),
                # What the script really holds.
                ("if [ \"$(cargo mutants --version 2>/dev/null)\" != \"cargo-mutants 27.1.0\" ]; then exit 1; fi\n"
                 "missed=\"\"\nmissed=1\n"
                 "cargo mutants --no-config --in-diff \"$diff_file\" ${missed:+--iterate} --timeout-multiplier 3 "
                 "--jobs 4 \\\n"
                 "    -p eng-core --output target/mutants -- --locked || status=$?\n", None)):
            with self.subTest(script=script):
                self.write("checks/mutants.sh", script)
                found = self.check(consistency.trusting_mutation_gate)
                self.assertEqual(len(found), 0 if refused is None else 1, found)
                if refused:
                    self.assertTrue(found[0].startswith(f"checks/mutants.sh: remove {refused}; "), found)

    def test_a_temporary_file_is_named_for_its_process(self):
        own = 'let out = std::env::temp_dir().join(format!("marrow-lines-{}", std::process::id()));\n'
        split = ('let missing = std::env::temp_dir()\n    .join(format!("marrow-none-{}", std::process::id()))\n'
                 '    .join("bug.jsonl");\n')
        self.write("tools/eng-control/tests/recording.rs", own + split)
        self.write("kernel/eng-core/src/lib.rs", "// std::env::temp_dir().join(\"in-a-comment\")\n")
        self.assertEqual(self.check(consistency.shared_temporary_files), [])

        how = ("name the file with std::process::id() where the folder is asked for, as in "
               "temp_dir().join(format!(\"name-{}\", std::process::id())), and do not hold the folder in a "
               "variable; checks/mutants.sh runs the tests of several mutants at once, and two would write the "
               "same file")
        for line, shared in enumerate((
                'let out = std::env::temp_dir().join("marrow_session_record_failed.jsonl");',
                'let out = std::env::temp_dir().join(format!("marrow-{tag}"));',
                'let out = std::env::temp_dir().join(/* std::process::id() */ "marrow-fresh");',
                'let out = std::env::temp_dir()\n    .join("shared")\n    .join(format!("{}", std::process::id()));',
                # A folder held in a variable hides what is joined to it.
                'let folder = std::env::temp_dir();'), 1):
            with self.subTest(shared=shared):
                self.write("tools/eng-control/tests/session.rs", "\n" * (line - 1) + shared + "\n")
                self.assertEqual(self.check(consistency.shared_temporary_files),
                                 [f"tools/eng-control/tests/session.rs:{line}: {how}"])

        # Two tests of one crate may run in one process, so the process does not tell their files apart.
        self.write("tools/eng-control/tests/session.rs", "\n" + own)
        self.assertEqual(self.check(consistency.shared_temporary_files), [
            "tools/eng-control/tests/session.rs:2: give this temporary file another name than "
            "tools/eng-control/tests/recording.rs:1 has; tests of one crate can run in one process"])
        # Another crate is another process.
        self.write("tools/eng-control/tests/session.rs")
        self.write("engine/eng-scene/tests/spawn.rs", own)
        self.assertEqual(self.check(consistency.shared_temporary_files), [])

    def test_the_pages_of_a_downloaded_archive_are_read(self):
        self.write("docs/a.md", "# A\n")
        self.write(".gitignore", "# generated docs\n/.process\n")
        self.write(".process/PROCESS.md", "# Generated\n")
        with mock.patch("subprocess.run", side_effect=FileNotFoundError("git")):
            self.assertEqual(consistency.markdown_files(self.root), [self.root / "docs/a.md"])

    def test_a_checkout_that_git_refuses_says_why(self):
        self.write(".git", "gitdir: nowhere\n")
        refusal = subprocess.run(["git", "-C", str(self.root), "rev-parse"], capture_output=True, text=True,
                                 env={**os.environ, "LC_ALL": "C"}).stderr.strip()
        self.assertTrue(refusal)
        with self.assertRaises(SystemExit) as stopped:
            consistency.markdown_files(self.root)
        self.assertEqual(str(stopped.exception), f"consistency: git cannot read {self.root}: {refusal}")

    def test_links_work_for_outsiders(self):
        subprocess.run(["git", "init", "-q", str(self.root)], check=True)
        self.write(".gitignore", "# generated docs\n/target/\n/lints/target/\n/.process\n")
        self.write(".superpowers/sdd/.gitignore", "*\n")
        private = "https://github.com/benforcapita/marrow-engine"
        for text, accepted in (
            (f"[PR 1]({private}/pull/1)", False),
            (f"[issue 2]({private}/issues/2)", False),
            (f"[code]({private}/blob/main/README.md)", False),
            (f"[PR 1]: {private}/pull/1", False),
            (f"See {private}.", False),
            ("[code](https://raw.githubusercontent.com/benforcapita/marrow-engine/main/a.rs)", False),
            ("[lang](https://github.com/benforcapita/narrow-lang)", False),
            ("[process](../.process/PROCESS.md)", False),
            ("[process]: ../.process/PROCESS.md", False),
            ('<a href="../target/graph.html">graph</a>', False),
            ("[brief](../.superpowers/sdd/brief.md)", False),
            (f"```md\n[PR 1]({private}/pull/1) [process](../.process/PROCESS.md)\n```", True),
            ('<a href="../target/">folder</a>', False),
            ('<a href="/.process/PROCESS.md">process</a>', False),
            ('<a href="//example.com/target/a.md">elsewhere</a>', True),
            ("[process](../.process//PROCESS.md#a//b)", False),
            (f"```markdown``` is a language.\n[PR 1]({private}/pull/1)", False),
            (f"```sh\ngit clone {private}\n```", False),
            (f"````md\n```\n[PR 1]({private}/pull/1)\n```\n````", True),
            (f"```sh\necho '```'\n```\n[PR 1]({private}/pull/1)\n\n```sh\nls\n```", False),
            ("[page](../docs/b.md)", True),
            ("[outside](../../target/a.md)", True),
            ("[PR 1](https://github.com/benforcapita/marrow-public/commit/abc)", True),
            ("See https://github.com/benforcapita/marrow-public.", True),
            ("[plugin](https://github.com/obra/superpowers)", True),
            ("[target](https://example.com/target/page)", True),
            ("[design](lld/target.md#target)", True),
            ("PR 1 of `marrow-engine`, issue 2 and `.process/PROCESS.md`", True),
        ):
            with self.subTest(text=text):
                self.write("docs/a.md", f"# A\n\n{text}\n")
                found = self.check(consistency.private_links)
                self.assertEqual(found == [], accepted, found)
                line = text[:text.find(private)].count("\n") + 3 if private in text else 3
                self.assertTrue(all(error.startswith(f"docs/a.md:{line}: ") for error in found), found)
        # A block that nobody closed, on the last line of the page.
        self.write("docs/a.md", f"```sh\ngit clone {private}")
        self.assertEqual(len(self.check(consistency.private_links)), 1)
        # Generated copies are never published.
        self.write("docs/a.md")
        self.write(".process/plugin/README.md", f"[PR 1]({private}/pull/1)")
        # A tool's folder can ignore itself.
        self.write(".superpowers/sdd/brief.md", f"[PR 1]({private}/pull/1)")
        self.assertEqual(self.check(consistency.private_links), [])


if __name__ == "__main__":
    unittest.main()
