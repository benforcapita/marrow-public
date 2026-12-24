import json
import os
import subprocess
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
        for feature, source in (("invalid", "simulation.rs"), ("invalid-brick", "brick.rs")):
            with self.subTest(feature=feature):
                self.check_rejections(command, feature, fixture / source)

    def test_random_order(self):
        fixture = Path("checks/fixtures")
        command = ["cargo", "clippy", "--manifest-path", str(fixture / "Cargo.toml"), "--locked"]
        env = {**os.environ, "CLIPPY_CONF_DIR": str(Path.cwd()), "RUSTFLAGS": "-D warnings"}
        subprocess.run(command, check=True, env=env)
        self.check_rejections(command, "invalid-order", fixture / "order.rs", env)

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
                    self.assertEqual(Path(span["file_name"]).name, source, message["message"])
                    code = (message.get("code") or {}).get("code")
                    self.assertIsNotNone(code, message["message"])
                    rejected.append((span["line_start"], code))
        self.assertEqual(sorted(rejected), expected, result.stderr + result.stdout)
