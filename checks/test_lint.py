import json
import os
import subprocess
import tomllib
import unittest
from pathlib import Path


class ProjectLints(unittest.TestCase):
    def test_missing_library_fails_closed(self):
        result = subprocess.run(
            ["cargo", "dylint", "--no-metadata", "--all", "--fail-on-no-libraries"],
            capture_output=True, text=True,
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("No libraries were found", result.stderr)

    def test_scoped_diagnostics(self):
        fixture = Path("checks/fixtures")
        command = [
            "cargo", "dylint", "--manifest-path", str(fixture / "Cargo.toml"),
            "--all", "--fail-on-no-libraries", "--", "--locked",
        ]
        subprocess.run(command, check=True)
        for feature, source in (
            ("invalid", "simulation.rs"),
            ("invalid-brick", "brick.rs"),
            ("invalid-host", "platform.rs"),
            ("invalid-alias", "alias.rs"),
            ("invalid-nostd", "nostd.rs"),
            ("invalid-external", "external.rs"),
            ("invalid-override", "override.rs"),
            ("invalid-external-override", "silenced.rs"),
        ):
            with self.subTest(feature=feature):
                self.check_rejections(command, feature, fixture / source)

    def test_clippy_rules(self):
        fixture = Path("checks/fixtures")
        command = ["cargo", "clippy", "--manifest-path", str(fixture / "Cargo.toml"), "--locked"]
        env = {**os.environ, "CLIPPY_CONF_DIR": str(Path.cwd()), "RUSTFLAGS": "-D warnings"}
        subprocess.run(command, check=True, env=env)
        for feature, source in (("invalid-order", "order.rs"), ("invalid-order-override", "levels.rs"),
                                ("invalid-calls", "calls.rs")):
            with self.subTest(feature=feature):
                self.check_rejections(command, feature, fixture / source, env)

    def test_fixtures_forbid_what_the_workspace_forbids(self):
        fixture = tomllib.loads(Path("checks/fixtures/Cargo.toml").read_text())["lints"]
        workspace = tomllib.loads(Path("Cargo.toml").read_text())["workspace"]["lints"]
        for tool, lint in (("rust", "unsafe_code"), ("clippy", "disallowed_types")):
            self.assertEqual(fixture[tool][lint], "forbid")
            self.assertEqual(workspace[tool].get(lint), "forbid", lint)
        # deny, not forbid: each banned call has one sanctioned caller.
        for lint in ("disallowed_methods", "map_err_ignore"):
            self.assertEqual(fixture["clippy"][lint], "deny")
            self.assertEqual(workspace["clippy"].get(lint), "deny", lint)

    def check_rejections(self, command, feature, path, env=None):
        source = path.name
        expected = [(n, line.split("// reject ")[1].strip())
                    for n, line in enumerate(path.read_text().splitlines(), 1) if "// reject " in line]
        self.assertTrue(expected, "no negative fixtures found")
        result = subprocess.run(
            [*command, "--features", feature, "--message-format=json"],
            capture_output=True, text=True, env=env,
        )
        self.assertNotEqual(result.returncode, 0, "invalid fixture compiled")
        rejected = []
        for line in result.stdout.splitlines():
            event = json.loads(line)
            if event["reason"] != "compiler-message":
                continue
            message = event["message"]
            if message["level"] != "error":
                continue
            for span in message["spans"]:
                if span["is_primary"]:
                    # Report a macro from another crate where the fixture calls it.
                    while Path(span["file_name"]).name != source and span["expansion"]:
                        span = span["expansion"]["span"]
                    self.assertEqual(Path(span["file_name"]).name, source, message["message"])
                    code = (message.get("code") or {}).get("code")
                    self.assertIsNotNone(code, message["message"])
                    rejected.append((span["line_start"], code))
        # A std macro such as thread_local! expands to several items on one line.
        self.assertEqual(sorted(set(rejected)), expected, result.stderr + result.stdout)
