import contextlib
import io
import re
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest import mock

import consistency


ROOT = Path(__file__).resolve().parent.parent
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
            ("for f in checks/*.sh; do echo \"$f\"; done", True),
            ('echo "$names" | grep -qx "$base" || rm -rf "$d"', False),
            ('echo "$names" | grep -qxF -- "$base" || rm -rf "$d"', True),
            ("dpkg -L mesa | grep -E '\\.json$' | head -n 1", True),
            ("if ! ls /usr/share/*.json /etc/*.json >/dev/null; then", False),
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
                                 ("echo \\\\\ncargo mutants -p eng-core -p eng-gpu\n", []),
                                 ("cargo mutants --in-diff \"$diff\" \\\n    -p eng-core \\\n    -p eng-gpu\n", [])):
            with self.subTest(script=script):
                self.write("checks/mutants.sh", script)
                self.assertEqual(self.check(consistency.unmutated_crates), expected)


if __name__ == "__main__":
    unittest.main()
