import copy
import io
import json
import subprocess
import sys
import tempfile
import unittest
from contextlib import chdir, redirect_stderr
from pathlib import Path
from unittest.mock import patch

from architecture import (adapter_leaks, loose_pins, main, nested_clippy_configs, release_wraps, slow_ticks, unrun_tests, unshared_pins,
                          violations)


def graph(*edges, members=("eng-cli", "eng-core")):
    nodes = {}
    for parent, dep, kind in edges:
        nodes.setdefault(dep, [])
        nodes.setdefault(parent, []).append({
            "name": "renamed", "pkg": dep, "dep_kinds": [{"kind": kind}],
        })
    return {
        "workspace_members": list(members),
        "packages": [
            {"id": name, "name": name,
             "source": "registry" if name in ("bevy", "bevy_ecs", "wgpu", "winit") else None}
            for name in nodes
        ],
        "resolve": {"nodes": [{"id": name, "deps": deps} for name, deps in nodes.items()]},
    }


class Wiring(unittest.TestCase):
    def test_main_accepts_the_real_tree(self):
        root = Path(__file__).resolve().parent.parent
        result = subprocess.run(
            [sys.executable, "checks/architecture.py"], cwd=root, capture_output=True, text=True
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.write("Cargo.toml", """
[workspace.dependencies]
bevy_ecs = { version = "=0.20.1", default-features = false }
wgpu = { version = "=31.0.1", default-features = false, features = ["std", "vulkan", "wgsl"] }
winit = { version = "=0.30.13", default-features = false, features = ["rwh_06"] }
[profile.release]
overflow-checks = true
[profile.dev.package.bevy_ecs]
opt-level = 2
[profile.dev.package.eng-core]
opt-level = 2
""")

    def write(self, name, content):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content)
        return path

    def run_main(self, metadata=None):
        if metadata is None:
            metadata = graph(members=())
        stderr = io.StringIO()
        with (chdir(self.root), redirect_stderr(stderr), patch.object(sys, "argv", ["architecture.py"]),
              patch("architecture.subprocess.check_output", side_effect=["host: fixture\n", json.dumps(metadata)])):
            status = main()
        return status, stderr.getvalue()

    def test_wgpu_workspace_pin_is_enforced(self):
        for label, wgpu_line in (
            ("non-exact version", 'wgpu = { version = "31.0.1", default-features = false }'),
            ("default features enabled", 'wgpu = { version = "=31.0.1" }'),
        ):
            with self.subTest(case=label):
                self.write("Cargo.toml", f"""
[workspace.dependencies]
bevy_ecs = {{ version = "=0.20.1", default-features = false }}
{wgpu_line}
winit = {{ version = "=0.30.13", default-features = false, features = ["rwh_06"] }}
[profile.release]
overflow-checks = true
""")
                status, diagnostic = self.run_main()
                self.assertEqual(status, 1)
                self.assertIn("pin workspace wgpu to =X.Y.Z with default features off", diagnostic)

    def test_winit_workspace_pin_is_enforced(self):
        for label, winit_line in (
            ("non-exact version", 'winit = { version = "0.30.13", default-features = false }'),
            ("default features enabled", 'winit = { version = "=0.30.13" }'),
        ):
            with self.subTest(case=label):
                self.write("Cargo.toml", f"""
[workspace.dependencies]
bevy_ecs = {{ version = "=0.20.1", default-features = false }}
wgpu = {{ version = "=31.0.1", default-features = false, features = ["std", "vulkan", "wgsl"] }}
{winit_line}
[profile.release]
overflow-checks = true
""")
                status, diagnostic = self.run_main()
                self.assertEqual(status, 1)
                self.assertIn("pin workspace winit to =X.Y.Z with default features off", diagnostic)

    def test_a_new_workspace_dependency_is_pinned_without_being_listed(self):
        base = (self.root / "Cargo.toml").read_text()
        for line, accepted in (
            ('cpal = { version = "=0.18.2", default-features = false }', True),
            ('cpal = { version = "0.18", default-features = false }', False),
            ('cpal = { version = "=0.18.2" }', False),
            ('cpal = "=0.18.2"', False),
            # Cargo turns the defaults back on when a list names them.
            ('cpal = { version = "=0.18.2", default-features = false, features = ["default"] }', False),
        ):
            with self.subTest(line=line):
                self.write("Cargo.toml", base.replace("[profile.release]", f"{line}\n[profile.release]"))
                status, diagnostic = self.run_main()
                self.assertEqual(status, 0 if accepted else 1, diagnostic)
                self.assertEqual("pin workspace cpal to =X.Y.Z" in diagnostic, not accepted)

    def test_a_missing_required_pin_is_reported(self):
        self.assertEqual(len(list(loose_pins({}))), 3)

    def test_any_member_inherits_any_pin(self):
        pins = {"cpal": {"version": "=0.18.2", "default-features": False}}
        shared = {"dependencies": {"cpal": {"workspace": True}, "serde": "1"}}
        self.assertEqual(list(unshared_pins("eng-audio", shared, pins)), [])
        for own in (
            {"dependencies": {"cpal": "0.18"}},
            {"dev-dependencies": {"cpal": {"version": "=0.18.1"}}},
            {"dependencies": {"sound": {"package": "cpal", "version": "=0.18.1"}}},
            {"target": {"cfg(unix)": {"dependencies": {"cpal": "0.18"}}}},
        ):
            with self.subTest(manifest=own):
                self.assertEqual(list(unshared_pins("eng-audio", own, pins)),
                                 ["eng-audio: inherit the workspace cpal pin"])
        loud = {"dependencies": {"cpal": {"workspace": True, "default-features": True}}}
        self.assertEqual(list(unshared_pins("eng-audio", loud, pins)), [
            "eng-audio: remove default-features = true from cpal; the workspace pin turns them off"])
        for loud in (
            {"dependencies": {"cpal": {"workspace": True, "features": ["asio", "default"]}}},
            {"target": {"cfg(unix)": {"dev-dependencies": {"cpal": {"workspace": True, "features": ["default"]}}}}},
            {"dependencies": {"cpal": {"workspace": True}}, "features": {"sound": ["cpal/default"]}},
            {"dependencies": {"cpal": {"workspace": True, "optional": True}}, "features": {"sound": ["cpal?/default"]}},
        ):
            with self.subTest(manifest=loud):
                self.assertEqual(list(unshared_pins("eng-audio", loud, pins)), [
                    "eng-audio: remove the feature \"default\" of cpal; the workspace pin turns it off"])
        self.assertEqual(list(unshared_pins("eng-audio", {"dependencies": {
            "cpal": {"workspace": True, "features": ["asio"]}}}, pins)), [])
        renamed = {"sound": {"package": "cpal", "version": "=0.18.2", "default-features": False}}
        self.assertEqual(list(unshared_pins("eng-audio", {"dependencies": {"cpal": "0.18"}}, renamed)),
                         ["eng-audio: inherit the workspace cpal pin"])
        # A crate the workspace does not know yet must be pinned there first.
        for own in ({"dependencies": {"rodio": "0.23"}},
                    {"dev-dependencies": {"rodio": {"git": "https://example.com/rodio"}}},
                    {"build-dependencies": {"sound": {"package": "rodio", "version": "=0.23.0"}}}):
            with self.subTest(manifest=own):
                self.assertEqual(list(unshared_pins("eng-audio", own, pins)),
                                 ["eng-audio: pin rodio in [workspace.dependencies] and inherit it"])
        self.assertEqual(list(unshared_pins("eng-audio", {"dependencies": {
            "eng-core": {"path": "../eng-core"}, "toml": {"version": "1", "features": ["parse"]}},
            "features": {"default": ["loud"], "loud": ["eng-core/default"]}}, pins)), [])
        self.assertEqual(list(unshared_pins("eng-gpu", {}, pins)), ["eng-gpu: inherit the workspace wgpu pin"])

    def test_winit_crate_must_inherit_workspace_pin(self):
        manifest = self.write("engine/eng-platform/Cargo.toml", """
[package]
name = "eng-platform"
[dependencies]
winit = "=0.30.13"
[lints]
workspace = true
""")
        metadata = graph(("eng-platform", "winit", None), members=("eng-platform",))
        for package in metadata["packages"]:
            if package["name"] == "eng-platform":
                package["manifest_path"] = str(manifest)
        status, diagnostic = self.run_main(metadata=metadata)
        self.assertEqual(status, 1)
        self.assertIn("inherit the workspace winit pin", diagnostic)

    def test_wgpu_crate_must_inherit_workspace_pin(self):
        manifest = self.write("engine/eng-gpu/Cargo.toml", """
[package]
name = "eng-gpu"
[dependencies]
wgpu = "=31.0.1"
[lints]
workspace = true
""")
        metadata = graph(("eng-gpu", "wgpu", None), members=("eng-gpu",))
        for package in metadata["packages"]:
            if package["name"] == "eng-gpu":
                package["manifest_path"] = str(manifest)
        status, diagnostic = self.run_main(metadata)
        self.assertEqual(status, 1)
        self.assertIn("inherit the workspace wgpu pin", diagnostic)

    def test_main_reports_each_checker_violation(self):
        manifest = self.write("cli/Cargo.toml", "[lints]\nworkspace = true\n")
        metadata = graph(("eng-cli", "packer", None), members=("eng-cli",))
        metadata["packages"][1]["manifest_path"] = str(manifest)
        self.write("kernel/eng-core/src/events.rs", "use bevy_ecs::prelude::World;")
        self.write(".cargo/config.toml", "[profile.release]\noverflow-checks = false\n")
        self.write("cli/clippy.toml", "disallowed-types = []\n")

        status, diagnostic = self.run_main(metadata)
        self.assertEqual(status, 1)
        for expected in ("eng-cli -> packer", "kernel/eng-core/src/events.rs",
                         ".cargo/config.toml", "cli/clippy.toml"):
            with self.subTest(expected=expected):
                self.assertIn(expected, diagnostic)

    def test_cargo_config_cannot_disable_release_overflow_checks(self):
        cases = (
            ("config.toml", "[profile.release]\noverflow-checks = false\n", "profile.release"),
            ("config", "[profile.release.package.eng-core]\noverflow-checks = false\n",
             "profile.release.package.eng-core"),
            ("config.toml", '[build]\nrustflags = "-C overflow-checks=no"\n', "build.rustflags"),
            ("config.toml", '[target.fixture]\nrustflags = ["-Coverflow-checks=off"]\n',
             "target.fixture.rustflags"),
            ("config.toml", '[build]\nrustflags = ["-C", "overflow-checks=false"]\n', "build.rustflags"),
            ("config.toml", '[build]\nrustflags = "--codegen=overflow-checks=no"\n', "build.rustflags"),
            ("config.toml", '[build]\nrustflags = ["--codegen", "overflow-checks=no"]\n', "build.rustflags"),
            ("config.toml", '[build]\nrustflags = "-C overflow_checks=no"\n', "build.rustflags"),
            ("config.toml", '[build]\nrustflags = ["--codegen=overflow_checks=no"]\n', "build.rustflags"),
            ("config.toml", '[build]\nrustflags = ["-C", "overflow_checks=false"]\n', "build.rustflags"),
            ("config.toml", '[build]\nrustflags = ["-Coverflow_checks=off"]\n', "build.rustflags"),
        )
        for filename, content, key in cases:
            with self.subTest(content=content):
                path = self.write(f".cargo/{filename}", content)
                status, diagnostic = self.run_main()
                path.unlink()
                self.assertEqual(status, 1, diagnostic)
                self.assertIn(f".cargo/{filename}", diagnostic)
                self.assertIn(key, diagnostic)

    def test_cargo_config_checks_transitive_includes(self):
        self.write(".cargo/config", 'include = "profiles/base.toml"\n')
        self.write(".cargo/profiles/base.toml", '''
include = [{ path = "optional.toml", optional = true }, { path = "release.toml" }]
[build]
rustflags = ["--codegen", "overflow_checks=yes"]
''')
        path = ".cargo/profiles/release.toml"
        self.write(path, "[profile.release.build-override]\noverflow-checks = true\n")
        self.assertEqual(self.run_main(), (0, ""))
        self.write(path, "[profile.release.build-override]\noverflow-checks = false\n")
        status, diagnostic = self.run_main()
        self.assertEqual(status, 1, diagnostic)
        self.assertIn(f"{path}: [profile.release.build-override]", diagnostic)

    def test_cargo_config_rejects_unresolvable_includes(self):
        self.write(".cargo/config.toml", 'include = ["other.toml"]\n')
        status, diagnostic = self.run_main()
        self.assertEqual(status, 1, diagnostic)
        self.assertIn(".cargo/other.toml", diagnostic)

    def test_cargo_config_rejects_include_cycles(self):
        self.write(".cargo/config.toml", 'include = ["other.toml"]\n')
        self.write(".cargo/other.toml", 'include = ["./config.toml"]\n')
        status, diagnostic = self.run_main()
        self.assertEqual(status, 1, diagnostic)
        self.assertIn("include cycle", diagnostic)

    def test_clippy_config_must_be_at_the_root(self):
        for path in ("clippy.toml", "target/cache/.clippy.toml", ".git/fixtures/clippy.toml"):
            self.write(path, "disallowed-types = []\n")
        self.assertEqual(self.run_main(), (0, ""))
        for path in ("lints/clippy.toml", "kernel/eng-core/.clippy.toml"):
            with self.subTest(path=path):
                nested = self.write(path, "disallowed-types = []\n")
                status, diagnostic = self.run_main()
                nested.unlink()
                self.assertEqual(status, 1, diagnostic)
                self.assertIn(path, diagnostic)


class Boundaries(unittest.TestCase):
    base = (("eng-cli", "eng-control", None), ("eng-control", "eng-core", None))

    def test_build_tools_are_not_runtime_dependencies(self):
        data = graph(*self.base, ("eng-core", "bevy_ecs", None), ("eng-cli", "packer", "build"))
        self.assertEqual(list(violations(data)), [])

    def test_indirect_tool_import(self):
        errors = list(violations(graph(*self.base, ("eng-core", "packer", None))))
        self.assertTrue(any("eng-cli -> eng-control -> eng-core -> packer" in error for error in errors))

    def test_kernel_cannot_import_a_brick(self):
        errors = list(violations(graph(*self.base, ("eng-core", "testing-weapon", None))))
        self.assertTrue(any("eng-core -> testing-weapon" in error for error in errors))

    def test_test_bricks_cannot_import_each_other(self):
        members = ("testing-weapon", "testing-collision", "testing-environment", "eng-core")
        shared = [("testing-weapon", "testing-environment", None),
                  ("testing-collision", "testing-environment", None),
                  ("testing-environment", "eng-core", None)]
        self.assertEqual(list(violations(graph(*shared, members=members))), [])
        crossed = graph(*shared, ("testing-weapon", "testing-collision", None), members=members)
        self.assertTrue(any("testing-weapon -> testing-collision" in e for e in violations(crossed)))

    def test_renamed_bevy_is_still_bevy(self):
        errors = list(violations(graph(*self.base, ("eng-core", "bevy", None))))
        self.assertTrue(any("eng-core -> bevy:" in error for error in errors))

    def test_ecs_is_private_even_when_renamed(self):
        for kind in (None, "dev", "build"):
            with self.subTest(kind=kind):
                errors = list(violations(graph(*self.base, ("eng-cli", "bevy_ecs", kind))))
                self.assertTrue(any("eng-cli -> bevy_ecs" in error for error in errors))

    def test_bevy_stays_in_the_adapter(self):
        with tempfile.TemporaryDirectory() as root:
            source = Path(root)
            (source / "ecs/adapter").mkdir(parents=True)
            for allowed in ("ecs/adapter.rs", "ecs/adapter/query.rs"):
                (source / allowed).write_text("use bevy_ecs::prelude::World;")
            self.assertEqual(list(adapter_leaks(source)), [])
            (source / "events.rs").write_text("use bevy_ecs::prelude::World;")
            self.assertEqual(len(list(adapter_leaks(source))), 1)

    def test_release_stops_on_overflow_like_development(self):
        self.assertEqual(list(release_wraps({"profile": {"release": {"overflow-checks": True}}})), [])
        for workspace in ({}, {"profile": {"release": {"overflow-checks": False}}}):
            with self.subTest(workspace=workspace):
                self.assertEqual(len(list(release_wraps(workspace))), 1)

    def test_a_test_file_that_one_program_gathers_is_named_there(self):
        crate = Path(self.enterContext(tempfile.TemporaryDirectory())) / "tools/eng-control"
        (crate / "tests").mkdir(parents=True)
        gathered = {"package": {"autotests": False}, "test": [{"name": "all", "path": "tests/all.rs"}]}
        for name in ("capture", "replay"):
            (crate / "tests" / f"{name}.rs").write_text("#[test]\nfn it_runs() {}\n")
        (crate / "tests/all.rs").write_text("// One program for every file here.\nmod capture;\nmod replay;\n")
        self.assertEqual(list(unrun_tests(crate, gathered)), [])
        # Cargo finds the files by itself unless it is told not to.
        self.assertEqual(list(unrun_tests(crate, {"package": {}})), [])

        (crate / "tests/all.rs").write_text("mod capture;\n// mod replay;\n")
        self.assertEqual(list(unrun_tests(crate, gathered)), [
            f"{crate}/tests/replay.rs: add `mod replay;` to {crate}/tests/all.rs; Cargo runs no test file of "
            "this crate that the program does not name"])
        self.assertEqual(list(unrun_tests(crate, {"package": {"autotests": False}})), [
            f"{crate}/tests/{name}.rs: name it in a [[test]] of {crate}/Cargo.toml; Cargo runs no test file of "
            "this crate that the program does not name" for name in ("all", "capture", "replay")])
        # A key that can switch the program off, a second program, and a folder that Cargo no longer finds.
        why = "Cargo runs no test file of this crate that the program does not name"
        (crate / "tests/all.rs").write_text("mod capture;\nmod replay;\n")
        for key, value in (("test", False), ("harness", True), ("required-features", ["slow"])):
            with self.subTest(key=key):
                self.assertEqual(
                    list(unrun_tests(crate, gathered | {"test": [gathered["test"][0] | {key: value}]})),
                    [f"{crate}/Cargo.toml: remove `{key}` from [[test]]; keep `name` and `path` only, so that the "
                     "gathered program always runs"])
        # In another folder, `mod replay;` would name another file.
        for path in ("tests/gathered/all.rs", "gathered/all.rs"):
            with self.subTest(path=path):
                self.assertEqual(
                    list(unrun_tests(crate, gathered | {"test": [{"name": "all", "path": path}]}))[:1],
                    [f"{crate}/Cargo.toml: keep the gathered program at tests/all.rs, where each `mod` line names "
                     "a file of tests/"])
        (crate / "tests/other.rs").write_text("mod replay;\n")
        self.assertEqual(
            list(unrun_tests(crate, gathered | {"test": [*gathered["test"], {"name": "other", "test": False}]})),
            [f"{crate}/Cargo.toml: keep one [[test]] where autotests is false; a second program can name a file "
             "and never run"])
        (crate / "tests/other.rs").unlink()
        (crate / "tests/extra").mkdir()
        (crate / "tests/extra/main.rs").write_text("#[test]\nfn it_runs() {}\n")
        (crate / "tests/all.rs").write_text("mod capture;\nmod replay;\n")
        self.assertEqual(list(unrun_tests(crate, gathered)), [
            f"{crate}/tests/extra/main.rs: move it to {crate}/tests/extra.rs and add `mod extra;` to "
            f"{crate}/tests/all.rs; {why}"])
        self.assertEqual(list(unrun_tests(crate, {"package": {}})), [])
        (crate / "tests/extra/main.rs").unlink()
        # A line that switches a file off is not a `mod` line.
        (crate / "tests/all.rs").write_text("mod capture;\n#[cfg(any())]\nmod replay;\n")
        self.assertEqual(list(unrun_tests(crate, gathered)), [
            f"{crate}/tests/all.rs:2: keep only `mod name;` lines and comments here, so that every file it "
            "names runs"])

    def test_a_compiler_flag_does_not_undo_the_optimised_tick_loop(self):
        fast = {"profile": {"dev": {"package": {"bevy_ecs": {"opt-level": 2}, "eng-core": {"opt-level": 2}}}}}
        self.assertEqual(list(slow_ticks(fast, [(".cargo/config.toml", {"build": {"rustflags": ["-C", "debuginfo=0"]}})])), [])
        for config, where in (
                ({"build": {"rustflags": ["-C", "opt-level=0"]}}, "build.rustflags"),
                ({"build": {"rustflags": "-Copt-level=1"}}, "build.rustflags"),
                # rustc reads an underscore as the same flag.
                ({"build": {"rustflags": ["-C", "opt_level=0"]}}, "build.rustflags"),
                ({"target": {"aarch64-apple-darwin": {"rustflags": ["--codegen", "opt-level=0"]}}},
                 "target.aarch64-apple-darwin.rustflags"),
                ({"profile": {"dev": {"rustflags": ["-C", "opt-level=0"]}}}, "profile.dev.rustflags"),
                ({"profile": {"test": {"rustflags": ["-C", "opt-level=0"]}}}, "profile.test.rustflags")):
            with self.subTest(config=config):
                self.assertEqual(list(slow_ticks(fast, [(".cargo/config.toml", config)])), [
                    f"remove opt-level from {where} in .cargo/config.toml; tests play up to a million ticks, and "
                    "checks/mutants.sh plays them again for each mutant"])

    def test_the_tick_loop_is_optimised_where_tests_play_it(self):
        def workspace(**levels):
            return {"profile": {"dev": {"package": {name.replace("_core", "-core"): {"opt-level": level}
                                                    for name, level in levels.items()}}}}
        for levels in ({"bevy_ecs": 2, "eng_core": 2}, {"bevy_ecs": 3, "eng_core": 2}):
            with self.subTest(levels=levels):
                self.assertEqual(list(slow_ticks(workspace(**levels))), [])
        self.assertEqual(list(slow_ticks({})), [
            "set opt-level = 2 under [profile.dev.package.bevy_ecs] in Cargo.toml; tests play up to a million "
            "ticks, and checks/mutants.sh plays them again for each mutant",
            "set opt-level = 2 under [profile.dev.package.eng-core] in Cargo.toml; tests play up to a million "
            "ticks, and checks/mutants.sh plays them again for each mutant",
        ])
        for levels in ({"bevy_ecs": 2}, {"bevy_ecs": 2, "eng_core": 1}, {"bevy_ecs": 2, "eng_core": 0},
                       {"bevy_ecs": "s", "eng_core": 2}):
            with self.subTest(levels=levels):
                self.assertEqual(len(list(slow_ticks(workspace(**levels)))), 1)
        # Tests are built with the test profile, and a Cargo config can set either.
        good = workspace(bevy_ecs=2, eng_core=2)
        slow = {"package": {"eng-core": {"opt-level": 0}}}
        self.assertEqual(list(slow_ticks({"profile": {**good["profile"], "test": slow}})), [
            "remove opt-level = 0 from [profile.test.package.eng-core] in Cargo.toml; tests play up to a million "
            "ticks, and checks/mutants.sh plays them again for each mutant"])
        for profile in ("dev", "test"):
            with self.subTest(profile=profile):
                self.assertEqual(list(slow_ticks(good, [(".cargo/config.toml", {"profile": {profile: slow}})])), [
                    f"remove opt-level = 0 from [profile.{profile}.package.eng-core] in .cargo/config.toml; tests "
                    "play up to a million ticks, and checks/mutants.sh plays them again for each mutant"])
        fast = {"profile": {"test": {"package": {"eng-core": {"opt-level": 3}, "eng-cli": {"opt-level": 0}}}}}
        self.assertEqual(list(slow_ticks({"profile": {**good["profile"], **fast["profile"]}},
                                         [(".cargo/config.toml", fast)])), [])

    def test_a_clippy_configuration_below_the_root_is_an_override(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for path in ("clippy.toml", "tools/eng-cli/clippy.toml", "target/copy/clippy.toml",
                         # A worktree inside this checkout is another tree, with its own root file.
                         ".claude/worktrees/other/.git", ".claude/worktrees/other/clippy.toml",
                         ".claude/worktrees/other/tools/eng-cli/.clippy.toml"):
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text("")
            self.assertEqual(list(nested_clippy_configs(root)), [
                f"{root.as_posix()}/tools/eng-cli/clippy.toml: use the workspace root clippy.toml; do not override it"])

    def test_the_optimised_tick_loop_keeps_the_checks_of_a_development_build(self):
        good = {"profile": {"dev": {"package": {"bevy_ecs": {"opt-level": 2}, "eng-core": {"opt-level": 2}}}}}

        def with_setting(profile, package, key, value):
            manifest = copy.deepcopy(good)
            table = manifest["profile"].setdefault(profile, {})
            if package:
                table = table.setdefault("package", {}).setdefault(package, {})
            table[key] = value
            return manifest

        for key in ("debug-assertions", "overflow-checks"):
            for profile in ("dev", "test"):
                for package in (None, "eng-core", "*"):
                    where = f"[profile.{profile}{'.package.' + package if package else ''}]"
                    with self.subTest(key=key, where=where):
                        off = with_setting(profile, package, key, False)
                        for found, source in ((slow_ticks(off), "Cargo.toml"),
                                              (slow_ticks(good, [(".cargo/config.toml", off)]), ".cargo/config.toml")):
                            self.assertEqual(list(found), [
                                f"remove {key} = false from {where} in {source}; the tests rely on the overflow "
                                "and debug checks of a development build"])
                        self.assertEqual(list(slow_ticks(with_setting(profile, package, key, True))), [])

    def test_release_overrides_cannot_turn_off_overflow_checks(self):
        profile = {
            "release": {
                "overflow-checks": True,
                "package": {"eng-core": {"overflow-checks": False}, "eng-cli": {"overflow-checks": True}},
                "build-override": {"overflow-checks": False},
            },
            "ship": {"inherits": "release"},
            "ship-fast": {"inherits": "ship", "overflow-checks": False},
            "dev": {"overflow-checks": False},
        }
        diagnostics = "\n".join(release_wraps({"profile": profile}))
        for section in ("profile.release.package.eng-core", "profile.release.build-override",
                        "profile.ship-fast"):
            with self.subTest(section=section):
                self.assertIn(section, diagnostics)
        self.assertNotIn("profile.release.package.eng-cli", diagnostics)
        self.assertNotIn("profile.dev", diagnostics)

    def test_bench_and_its_descendants_cannot_disable_release_overflow_checks(self):
        workspace = {"profile": {"release": {"overflow-checks": True}}}
        config = {"profile": {
            "bench": {"overflow-checks": False},
            "measure": {"inherits": "bench", "package": {"eng-core": {"overflow-checks": False}}},
        }}
        diagnostics = "\n".join(release_wraps(workspace, [(".cargo/config.toml", config)]))
        self.assertIn("[profile.bench]", diagnostics)
        self.assertIn("[profile.measure.package.eng-core]", diagnostics)

    def test_eng_scene_depends_only_on_eng_core(self):
        accepted = list(violations(graph(
            ("eng-scene", "eng-core", None),
            members=("eng-scene", "eng-core"),
        )))
        self.assertEqual(accepted, [])
        for forbidden in ("bevy_ecs", "eng-brick", "eng-control"):
            with self.subTest(forbidden=forbidden):
                errors = list(violations(graph(
                    ("eng-scene", forbidden, None),
                    members=("eng-scene",),
                )))
                self.assertTrue(any(f"eng-scene -> {forbidden}" in error for error in errors))
        reverse = list(violations(graph(
            ("eng-core", "eng-scene", None),
            members=("eng-core",),
        )))
        self.assertTrue(any("eng-core -> eng-scene" in error for error in reverse))

    def test_eng_cli_reaches_scenes_only_through_eng_control(self):
        routed = list(violations(graph(
            ("eng-cli", "eng-control", None),
            ("eng-control", "eng-scene", None),
            ("eng-scene", "eng-core", None),
            members=("eng-cli", "eng-control", "eng-scene", "eng-core"),
        )))
        self.assertEqual(routed, [])
        direct = list(violations(graph(
            ("eng-cli", "eng-scene", None),
            members=("eng-cli",),
        )))
        self.assertTrue(any("eng-cli -> eng-scene" in error for error in direct))
        for hop in ("eng-core", "eng-brick"):
            with self.subTest(hop=hop):
                errors = list(violations(graph(
                    ("eng-cli", hop, None),
                    members=("eng-cli",),
                )))
                self.assertTrue(any(f"eng-cli -> {hop}" in error for error in errors))

    def test_eng_cli_reaches_assets_only_through_eng_control(self):
        routed = graph(
            ("eng-cli", "eng-control", None),
            ("eng-control", "eng-assets", None),
            members=("eng-cli", "eng-control", "eng-assets"),
        )
        self.assertEqual(list(violations(routed)), [])
        for kind in (None, "dev", "build"):
            with self.subTest(kind=kind):
                direct = graph(("eng-cli", "eng-assets", kind), members=("eng-cli",))
                self.assertTrue(any("eng-cli -> eng-assets" in error for error in violations(direct)))

    def test_eng_assets_depends_on_nothing_of_ours(self):
        for forbidden in ("eng-core", "eng-brick", "eng-gpu", "eng-control"):
            with self.subTest(forbidden=forbidden):
                errors = list(violations(graph(("eng-assets", forbidden, None), members=("eng-assets",))))
                self.assertTrue(errors and "eng-assets" in errors[0], errors)

    def test_the_input_brick_knows_the_kernel_and_nothing_else(self):
        accepted = list(violations(graph(("input", "eng-core", None), ("input", "eng-brick", None),
                                         members=("input", "eng-brick", "eng-core"))))
        self.assertEqual(accepted, [])
        for forbidden in ("eng-platform", "eng-control", "render-retro"):
            with self.subTest(forbidden=forbidden):
                errors = list(violations(graph(("input", forbidden, None), members=("input",))))
                self.assertTrue(any(f"input -> {forbidden}" in error for error in errors), errors)

    def test_eng_gpu_is_kernel_free(self):
        accepted = list(violations(graph(
            ("eng-gpu", "wgpu", None),
            members=("eng-gpu",),
        )))
        self.assertEqual(accepted, [])
        for forbidden in ("eng-core", "eng-brick", "testing-environment", "eng-control"):
            with self.subTest(forbidden=forbidden):
                errors = list(violations(graph(
                    ("eng-gpu", forbidden, None),
                    members=("eng-gpu",),
                )))
                self.assertTrue(any(f"eng-gpu -> {forbidden}" in error for error in errors))
        reverse = list(violations(graph(
            ("eng-core", "eng-gpu", None),
            members=("eng-core",),
        )))
        self.assertTrue(any("eng-core -> eng-gpu" in error for error in reverse))

    def test_eng_platform_edges_are_exactly_the_gpu_crate(self):
        accepted = list(violations(graph(
            ("eng-platform", "eng-gpu", None),
            ("eng-platform", "winit", None),
            members=("eng-platform",),
        )))
        self.assertEqual(accepted, [])
        for forbidden in ("eng-brick", "eng-control", "testing-environment", "testing-renderer"):
            with self.subTest(forbidden=forbidden):
                errors = list(violations(graph(
                    ("eng-platform", forbidden, None),
                    members=("eng-platform",),
                )))
                self.assertTrue(any(f"eng-platform -> {forbidden}" in error for error in errors))
        for consumer in ("testing-suite",):
            with self.subTest(consumer=consumer):
                errors = list(violations(graph(
                    (consumer, "eng-platform", None),
                    members=(consumer,),
                )))
                self.assertEqual(errors, [])
        for stranger in ("testing-renderer", "eng-cli", "eng-control"):
            with self.subTest(stranger=stranger):
                errors = list(violations(graph(
                    (stranger, "eng-platform", None),
                    members=(stranger,),
                )))
                self.assertTrue(any(f"{stranger} -> eng-platform" in error for error in errors))

    def test_only_the_platform_layer_names_winit(self):
        accepted = list(violations(graph(
            ("eng-platform", "winit", None),
            members=("eng-platform",),
        )))
        self.assertEqual(accepted, [])
        for beggar in ("eng-gpu", "testing-renderer", "testing-suite", "eng-cli"):
            with self.subTest(beggar=beggar):
                errors = list(violations(graph(
                    (beggar, "winit", None),
                    members=(beggar,),
                )))
                self.assertTrue(any(f"{beggar} -> winit" in error for error in errors))

    def test_gpu_access_reaches_renderer_bricks_only(self):
        edges = [
            ("testing-renderer", "eng-core", None),
            ("testing-renderer", "eng-brick", None),
            ("testing-renderer", "eng-gpu", None),
            ("testing-renderer", "wgpu", None),
            ("input", "eng-core", None),
            ("input", "eng-brick", None),
            ("testing-suite", "eng-gpu", None),
            ("eng-gpu", "wgpu", None),
        ]
        members = ("testing-renderer", "input", "testing-suite", "eng-gpu")
        self.assertEqual(list(violations(graph(*edges, members=members))), [])
        for beggar in ("testing-spawner", "testing-weapon", "testing-collision",
                       "testing-screen", "testing-faulty", "testing-checker", "input"):
            with self.subTest(brick=beggar):
                errors = list(violations(graph(
                    (beggar, "eng-gpu", None),
                    members=(beggar,),
                )))
                self.assertTrue(any(f"{beggar} -> eng-gpu" in error for error in errors))

    def test_only_the_gpu_layer_and_renderers_name_wgpu(self):
        for allowed in ("eng-gpu", "testing-renderer"):
            with self.subTest(allowed=allowed):
                errors = list(violations(graph(
                    (allowed, "wgpu", None),
                    members=(allowed,),
                )))
                self.assertEqual(errors, [])
        for forbidden in ("testing-spawner", "input", "testing-suite",
                          "eng-cli", "eng-control", "eng-core", "eng-brick", "eng-scene"):
            with self.subTest(forbidden=forbidden):
                errors = list(violations(graph(
                    (forbidden, "wgpu", None),
                    members=(forbidden,),
                )))
                self.assertTrue(any(f"{forbidden} -> wgpu" in error for error in errors))
                subcrate = list(violations(graph(
                    (forbidden, "wgpu-core", None),
                    members=(forbidden,),
                )))
                self.assertTrue(any(f"{forbidden} -> wgpu-core" in error for error in subcrate))

    def test_eng_control_and_cli_boundaries(self):
        self.assertEqual(
            list(violations(graph(
                ("eng-cli", "eng-control", None),
                ("eng-control", "eng-core", None),
                ("eng-control", "eng-brick", None),
                ("eng-brick", "eng-core", None),
                members=("eng-cli", "eng-control", "eng-brick", "eng-core"),
            ))),
            [],
        )
        errors = list(violations(graph(
            ("testing-spawner", "eng-control", None),
            members=("testing-spawner",),
        )))
        self.assertTrue(any("testing-spawner -> eng-control" in e for e in errors))
        core_control = list(violations(graph(
            ("eng-core", "eng-control", None),
            members=("eng-core",),
        )))
        self.assertTrue(any("eng-core -> eng-control" in e for e in core_control))
        for forbidden in ("eng-core", "eng-brick"):
            with self.subTest(forbidden=forbidden):
                direct = list(violations(graph(
                    ("eng-cli", forbidden, None),
                    members=("eng-cli",),
                )))
                self.assertTrue(any(f"eng-cli -> {forbidden}" in e for e in direct))
