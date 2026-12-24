import tempfile
import unittest
from pathlib import Path

from architecture import adapter_leaks, release_wraps, violations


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
            {"id": name, "name": name, "source": "registry" if name in ("bevy", "bevy_ecs") else None}
            for name in nodes
        ],
        "resolve": {"nodes": [{"id": name, "deps": deps} for name, deps in nodes.items()]},
    }


class Wiring(unittest.TestCase):
    def test_main_runs_every_checker_on_the_real_tree(self):
        import subprocess
        import sys

        root = Path(__file__).resolve().parent.parent
        result = subprocess.run(
            [sys.executable, "checks/architecture.py"], cwd=root, capture_output=True, text=True
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)


class Boundaries(unittest.TestCase):
    base = ("eng-cli", "eng-core", None)

    def test_build_tools_are_not_runtime_dependencies(self):
        data = graph(self.base, ("eng-core", "bevy_ecs", None), ("eng-cli", "packer", "build"))
        self.assertEqual(list(violations(data)), [])

    def test_indirect_tool_import(self):
        errors = list(violations(graph(self.base, ("eng-core", "packer", None))))
        self.assertTrue(any("eng-cli -> eng-core -> packer" in error for error in errors))

    def test_kernel_cannot_import_a_brick(self):
        errors = list(violations(graph(self.base, ("eng-core", "testing-weapon", None))))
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
        errors = list(violations(graph(self.base, ("eng-core", "bevy", None))))
        self.assertTrue(any("eng-core -> bevy:" in error for error in errors))

    def test_ecs_is_private_even_when_renamed(self):
        for kind in (None, "dev", "build"):
            with self.subTest(kind=kind):
                errors = list(violations(graph(self.base, ("eng-cli", "bevy_ecs", kind))))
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
