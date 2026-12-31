"""`checks/mutants.sh`: what it asks cargo-mutants to do. A stand-in for Cargo
keeps the words, so no mutant is built here."""
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NOT_THE_GATE = "not the gate"
COMMITTED = "+pub fn one() -> u8 { 2 - 1 }\n"
EDITED = "+pub fn two() -> u8 { 3 - 1 }\n"
CARGO = """#!/bin/sh
if [ "$1 $2" = "mutants --version" ]; then
    echo "cargo-mutants 27.1.0"
    exit 0
fi
printf '%s\\n' "$@" > "$MUTANTS_WORDS"
printf '%s' "${CARGO_PROFILE_TEST_DEBUG:-}" > "$MUTANTS_WORDS.debug"
while [ $# -gt 1 ]; do
    if [ "$1" = "--in-diff" ]; then
        cp "$2" "$MUTANTS_WORDS.diff"
    fi
    shift
done
# cargo-mutants sets the old results aside and starts new ones, unless the diff
# holds no mutant: then it leaves the folder as it was.
if [ -z "${MUTANTS_NONE:-}" ]; then
    rm -rf target/mutants/mutants.out.old
    if [ -d target/mutants/mutants.out ]; then
        mv target/mutants/mutants.out target/mutants/mutants.out.old
    fi
    mkdir -p target/mutants/mutants.out
fi
exit "${MUTANTS_STATUS:-0}"
"""


def without_packages(asked):
    """The words without each `-p` and its crate: checks/consistency.py keeps that list."""
    return [word for before, word in zip([None, *asked], asked) if "-p" not in (before, word)]


class MutationGate(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp, True)
        # A repository where main has one commit, the branch a second in one
        # crate, and another crate an edit that is not committed.
        self.repo = self.tmp / "repo"
        (self.repo / "checks").mkdir(parents=True)
        for name in ("mutants.sh", "env.sh"):
            shutil.copy(ROOT / "checks" / name, self.repo / "checks" / name)
        kernel, tool = self.repo / "kernel/eng-core/src/lib.rs", self.repo / "tools/eng-cli/src/lib.rs"
        for source, start in ((kernel, "pub fn one() -> u8 { 1 }\n"), (tool, "pub fn two() -> u8 { 2 }\n")):
            source.parent.mkdir(parents=True)
            source.write_text(start)
        commit = ["-c", "user.name=test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false",
                  "commit", "-q", "-m"]
        self.git("init", "-q")
        self.git("add", "-A")
        self.git(*commit, "main")
        self.git("update-ref", "refs/remotes/origin/main", "HEAD")
        kernel.write_text(COMMITTED[1:])
        self.git(*commit, "branch", "-a")
        tool.write_text(EDITED[1:])
        # The tools the script looks for, none of them real.
        tools = self.tmp / "tools"
        tools.mkdir()
        for name, text in (("cargo", CARGO), ("rustc", "#!/bin/sh\n"), ("rustup", "#!/bin/sh\n")):
            (tools / name).write_text(text)
            (tools / name).chmod(0o755)
        self.words = self.tmp / "words"
        self.env = {**os.environ, "PATH": f"{tools}{os.pathsep}{os.environ['PATH']}",
                    "MUTANTS_WORDS": str(self.words)}

    def git(self, *words):
        # Without the settings of whoever runs the tests, such as a folder of hooks.
        quiet = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}
        return subprocess.run(["git", "-C", str(self.repo), *words], check=True, capture_output=True, text=True,
                              env=quiet).stdout.strip()

    def gate(self, *arguments, status=0, settings=(), no_mutant=False):
        """Runs the script, under these personal git settings. Gives its exit
        status, what it printed, and what cargo-mutants was asked, or None when
        it was never called."""
        git = {"GIT_CONFIG_COUNT": str(len(settings))}
        for place, (key, value) in enumerate(settings):
            git |= {f"GIT_CONFIG_KEY_{place}": key, f"GIT_CONFIG_VALUE_{place}": value}
        result = subprocess.run(["bash", str(self.repo / "checks/mutants.sh"), *arguments],
                                env={**self.env, **git, "MUTANTS_STATUS": str(status), "MUTANTS_NONE": "1" * no_mutant},
                                capture_output=True, text=True)
        asked = self.words.read_text().splitlines() if self.words.exists() else None
        self.words.unlink(missing_ok=True)
        return result.returncode, result.stdout + result.stderr, asked

    def gate_words(self, *only_when_missed):
        """Every word the gate may pass, in order. One more word, such as a
        shard or a list, would let a run pass that tried fewer mutants."""
        return ["mutants", "--no-config", "--in-diff", f"{self.repo}/target/branch.diff", *only_when_missed,
                "--timeout-multiplier", "3", "--jobs", "4", "--output", "target/mutants", "--", "--locked"]

    def test_the_gate_tries_every_mutant_of_the_diff(self):
        # Without a base it is the whole branch against main, in every crate,
        # with what is not committed yet.
        status, printed, asked = self.gate()
        self.assertEqual(status, 0, printed)
        self.assertEqual(without_packages(asked), self.gate_words())
        self.assertNotIn(NOT_THE_GATE, printed)
        diff = Path(f"{self.words}.diff").read_text()
        self.assertIn(COMMITTED, diff)
        self.assertIn(EDITED, diff)
        # With a base it is what changed since that commit.
        status, printed, asked = self.gate("HEAD")
        self.assertEqual(status, 0, printed)
        self.assertEqual(without_packages(asked), self.gate_words())
        diff = Path(f"{self.words}.diff").read_text()
        self.assertNotIn(COMMITTED, diff)
        self.assertIn(EDITED, diff)
        # No test reads debug symbols, and every mutant would build them again.
        self.assertEqual(Path(f"{self.words}.debug").read_text(), "none")

    def test_personal_git_settings_do_not_change_the_diff(self):
        tool = self.tmp / "tools/show"
        tool.write_text("#!/bin/sh\necho shown by a tool\n")
        tool.chmod(0o755)
        attributes = []
        for name, line in (("binary", "*.rs binary\n"), ("no-diff", "*.rs -diff\n")):
            (self.tmp / name).write_text(line)
            attributes.append(("core.attributesFile", str(self.tmp / name)))
        for setting in (("color.ui", "always"), ("color.diff", "always"), ("diff.mnemonicPrefix", "true"),
                        ("diff.noprefix", "true"), ("diff.external", str(tool)), *attributes):
            with self.subTest(setting=setting):
                status, printed, _ = self.gate(settings=[setting])
                self.assertEqual(status, 0, printed)
                diff = Path(f"{self.words}.diff").read_text()
                self.assertTrue(diff.startswith("diff --git a/kernel/eng-core/src/lib.rs b/kernel/eng-core/src/lib.rs\n"), diff)
                self.assertIn("\n" + COMMITTED, diff)
                self.assertIn("\n" + EDITED, diff)

    def test_a_fix_loop_repeats_what_was_missed_and_says_it_is_not_the_gate(self):
        # Without an earlier run there is nothing to repeat, and every mutant would run.
        status, printed, asked = self.gate("--missed", "HEAD")
        self.assertEqual(status, 1)
        self.assertIsNone(asked)
        self.assertIn("bash checks/mutants.sh without --missed first", printed)
        # Nor with results that do not say which commit they started from.
        (self.repo / "target/mutants/mutants.out").mkdir(parents=True)
        status, printed, asked = self.gate("--missed", "HEAD")
        self.assertEqual(status, 1)
        self.assertIsNone(asked)
        self.assertIn("bash checks/mutants.sh without --missed first", printed)
        # After a run of one task, it repeats that task and not the whole branch.
        self.assertEqual(self.gate("HEAD", status=2)[0], 2)
        for arguments in ((), ("HEAD",)):
            with self.subTest(arguments=arguments):
                status, printed, asked = self.gate("--missed", *arguments)
                self.assertEqual(status, 0, printed)
                self.assertEqual(without_packages(asked), self.gate_words("--iterate"))
                self.assertIn(NOT_THE_GATE, printed)
                diff = Path(f"{self.words}.diff").read_text()
                self.assertNotIn(COMMITTED, diff)
                self.assertIn(EDITED, diff)
        # Another base is another run, with mutants that the last one never tried.
        status, printed, asked = self.gate("--missed", "origin/main")
        self.assertEqual(status, 1)
        self.assertIsNone(asked)
        self.assertIn("The last run did not start from origin/main", printed)
        # A mutant that is still missed fails it, and the reminder stays.
        status, printed, asked = self.gate("--missed", status=2)
        self.assertEqual(status, 2)
        self.assertIn(NOT_THE_GATE, printed)
        self.assertNotIn(COMMITTED, Path(f"{self.words}.diff").read_text())
        # After a run of the whole branch, it repeats the whole branch.
        self.assertEqual(self.gate(status=2)[0], 2)
        self.assertEqual(self.gate("--missed")[0], 0)
        self.assertIn(COMMITTED, Path(f"{self.words}.diff").read_text())
        # A run that finds no mutant leaves the older results, so they keep their own commit:
        # with the newer one, the mutant that the whole branch missed would be outside the diff.
        self.assertEqual(self.gate("HEAD", no_mutant=True)[0], 0)
        self.assertEqual(self.gate("--missed", no_mutant=True)[0], 0)
        self.assertIn(COMMITTED, Path(f"{self.words}.diff").read_text())
        # Results that lost their commit, as a stopped run leaves them, do not take the next run's.
        (self.repo / "target/mutants/mutants.out/base").unlink()
        self.assertEqual(self.gate("HEAD", no_mutant=True)[0], 0)
        status, printed, asked = self.gate("--missed")
        self.assertEqual(status, 1)
        self.assertIsNone(asked)
        self.assertIn("bash checks/mutants.sh without --missed first", printed)

    def test_what_cargo_mutants_answers_is_what_the_script_answers(self):
        for answer in (1, 2, 3, 4, 5, 6, 7, 70):
            with self.subTest(answer=answer):
                self.assertEqual(self.gate("HEAD", status=answer)[0], answer)

    def test_a_word_it_does_not_know_stops_it_before_any_mutant(self):
        for arguments in (("HEAD", "--missed"), ("--mised",), ("--missed", "--missed"), ("--iterate", "HEAD"),
                          ("missed",), ("origin/mian",)):
            with self.subTest(arguments=arguments):
                status, printed, asked = self.gate(*arguments)
                self.assertNotEqual(status, 0)
                self.assertIsNone(asked)
                self.assertIn("checks/mutants.sh [--missed] [base]", printed)

    def test_a_base_that_shares_no_commit_with_the_branch_says_so(self):
        empty = self.git("hash-object", "-t", "tree", "/dev/null")
        lonely = self.git("-c", "user.name=test", "-c", "user.email=test@example.com", "commit-tree", empty, "-m",
                          "lonely")
        self.git("update-ref", "refs/heads/lonely", lonely)
        status, printed, asked = self.gate("lonely")
        self.assertEqual(status, 1)
        self.assertIsNone(asked)
        self.assertIn("lonely shares no commit with this branch", printed)


if __name__ == "__main__":
    unittest.main()
