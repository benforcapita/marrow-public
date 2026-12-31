import json
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path


REPO = Path(__file__).resolve().parent.parent
SYNC = REPO / "tools" / "process" / "sync.sh"
PROCESS_MD = REPO / "tools" / "process" / "PROCESS.md"

SHA_A = "a" * 40
SHA_B = "b" * 40
SHA_C = "c" * 40
CARRIED = {"name": "demo", "url": "https://github.com/example/demo", "path": "", "sha": SHA_A}


def write_config(root, plugins):
    devin = root / ".devin"
    devin.mkdir(exist_ok=True)
    (devin / "config.json").write_text(json.dumps({"requiredPlugins": plugins}, indent=2) + "\n")


def override(sha):
    return {"source": "github", "repo": "example/demo", "sha": sha}


def fill_cache(home, slug, sha, skill, text):
    # Devin cache directory names are the repo + subdir slug plus a hex hash.
    target = home / ".local/share/devin/cli/plugins_cache/cache" / f"{slug}-deadbeef" / sha / "skills" / skill
    target.mkdir(parents=True)
    (target / "SKILL.md").write_text(text)


def fill_demo_cache(home, sha):
    fill_cache(home, "github.com_example_demo", sha, "demo", f"# demo {sha}\n")


def pins_in(root, filename="pins.json"):
    data = json.loads((root / ".process" / filename).read_text())
    return {p["name"]: p["sha"] for p in data["plugins"]}


def demo_skill(project):
    return project / ".process/plugins/demo/skills/demo/SKILL.md"


class ProcessSync(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.home = self.tmp / "home"
        self.home.mkdir()
        fill_demo_cache(self.home, SHA_A)
        fill_demo_cache(self.home, SHA_B)
        self.project = self.tmp / "receiving"
        self.project.mkdir()
        self.env = {**os.environ, "HOME": str(self.home)}

    def run_sync(self, script, *args):
        return subprocess.run(
            ["bash", str(script), *args],
            cwd=self.project,
            env=self.env,
            capture_output=True,
            text=True,
        )

    def sync_ok(self, script, *args):
        result = self.run_sync(script, *args)
        self.assertEqual(result.returncode, 0, result.stderr)
        return result

    def make_bundle(self, sha=SHA_A, marker="# demo stale\n"):
        carried = {**CARRIED, "sha": sha}
        bundle = self.project / ".process"
        bundle.mkdir()
        shutil.copy(SYNC, bundle / "sync.sh")
        shutil.copy(PROCESS_MD, bundle / "PROCESS.md")
        (bundle / "pins.json").write_text(json.dumps({"plugins": [carried]}, indent=2) + "\n")
        # A real copied bundle also carries vendored.json from its last sync.
        (bundle / "vendored.json").write_text(json.dumps({"plugins": [carried]}, indent=2) + "\n")
        # A real copied bundle carries the plugin files too. The marker shows
        # whether a sync replaced them.
        skill = bundle / "plugins" / "demo" / "skills" / "demo"
        skill.mkdir(parents=True)
        (skill / "SKILL.md").write_text(marker)
        return bundle / "sync.sh"

    def make_tracked(self):
        tracked = self.project / "tools" / "process"
        tracked.mkdir(parents=True)
        shutil.copy(SYNC, tracked / "sync.sh")
        shutil.copy(PROCESS_MD, tracked / "PROCESS.md")
        return tracked / "sync.sh"

    def test_bundled_sync_with_an_empty_receiving_config_keeps_carried_pins(self):
        script = self.make_bundle()
        write_config(self.project, [])
        self.sync_ok(script)
        self.assertEqual(pins_in(self.project), {"demo": SHA_A}, "carried pins erased")
        self.assertEqual(demo_skill(self.project).read_text(), f"# demo {SHA_A}\n", "sync copied nothing")
        self.assertFalse((self.tmp / ".process").exists(), "sync wrote outside the project")
        self.sync_ok(script, "--check")

    def test_check_flags_an_override_as_stale_and_a_resync_follows_it(self):
        script = self.make_bundle()
        write_config(self.project, [override(SHA_B)])
        check = self.run_sync(script, "--check")
        self.assertEqual(check.returncode, 1, "override not flagged")
        self.assertIn("stale", check.stderr)
        self.assertIn(".process/sync.sh", check.stderr, "bundled message must name the bundled script")
        self.sync_ok(script)
        self.assertEqual(pins_in(self.project), {"demo": SHA_A}, "carried record must not take the override")
        self.assertEqual(pins_in(self.project, "vendored.json"), {"demo": SHA_B}, "override not vendored")
        self.assertEqual(demo_skill(self.project).read_text(), f"# demo {SHA_B}\n", "new files never arrived")
        self.sync_ok(script, "--check")

    def test_reverting_an_override_restores_the_carried_pin(self):
        script = self.make_bundle()
        write_config(self.project, [override(SHA_B)])
        self.sync_ok(script)
        write_config(self.project, [])
        check = self.run_sync(script, "--check")
        self.assertEqual(check.returncode, 1, "reverted override not flagged")
        self.sync_ok(script)
        self.assertEqual(pins_in(self.project), {"demo": SHA_A})
        self.assertEqual(pins_in(self.project, "vendored.json"), {"demo": SHA_A})
        self.assertEqual(demo_skill(self.project).read_text(), f"# demo {SHA_A}\n")
        self.sync_ok(script, "--check")

    def test_bundled_sync_without_a_receiving_config_uses_carried_pins(self):
        script = self.make_bundle()
        self.sync_ok(script)
        self.assertEqual(pins_in(self.project), {"demo": SHA_A})
        self.assertEqual(demo_skill(self.project).read_text(), f"# demo {SHA_A}\n")
        self.assertFalse((self.tmp / ".process").exists(), "sync wrote outside the project")

    def test_tracked_mode_writes_into_the_project_root(self):
        script = self.make_tracked()
        write_config(self.project, [override(SHA_A)])
        self.sync_ok(script)
        self.assertTrue(demo_skill(self.project).is_file())
        self.assertEqual(pins_in(self.project), {"demo": SHA_A})
        self.sync_ok(script, "--check")

    def test_cache_entries_are_matched_by_repo_subdirectory_and_commit(self):
        # Two distinct plugins from subdirectories of one repository at one
        # commit, where one subdirectory name is the start of the other: each
        # destination must get its own files, never the other plugin's.
        for subdir, marker in (("plug", "# one\n"), ("plug-extra", "# two\n")):
            fill_cache(self.home, f"github.com_example_multi_{subdir}", SHA_C, subdir, marker)
        write_config(
            self.project,
            [
                {"source": "git-subdir", "url": "https://github.com/example/multi", "path": subdir, "sha": SHA_C}
                for subdir in ("plug", "plug-extra")
            ],
        )
        script = self.make_tracked()
        self.sync_ok(script)
        for subdir, marker in (("plug", "# one\n"), ("plug-extra", "# two\n")):
            skill = self.project / ".process/plugins" / subdir / "skills" / subdir / "SKILL.md"
            self.assertEqual(skill.read_text(), marker, f"{subdir} got the wrong plugin's files")

    def test_check_rejects_incomplete_or_extra_plugin_folders(self):
        script = self.make_tracked()
        write_config(self.project, [override(SHA_A)])
        self.sync_ok(script)
        shutil.rmtree(self.project / ".process/plugins/demo/skills")
        self.assertEqual(self.run_sync(script, "--check").returncode, 1, "missing skills pass --check")
        self.sync_ok(script)
        (self.project / ".process/plugins/stray").mkdir()
        self.assertEqual(self.run_sync(script, "--check").returncode, 1, "extra plugin passes --check")

    def test_tracked_check_compares_the_process_files(self):
        script = self.make_tracked()
        write_config(self.project, [override(SHA_A)])
        self.sync_ok(script)
        with open(self.project / ".process/PROCESS.md", "a") as f:
            f.write("edited downstream\n")
        self.assertEqual(self.run_sync(script, "--check").returncode, 1, "edited PROCESS.md passes --check")
        self.sync_ok(script)
        with open(self.project / ".process/sync.sh", "a") as f:
            f.write("# edited downstream\n")
        self.assertEqual(self.run_sync(script, "--check").returncode, 1, "edited sync.sh passes --check")
        self.sync_ok(script)
        (self.project / ".process/pins.json").write_text(
            json.dumps({"plugins": [{**CARRIED, "sha": SHA_B}]}, indent=2) + "\n"
        )
        self.assertEqual(self.run_sync(script, "--check").returncode, 1, "stale pins.json passes --check")

    def test_removed_plugins_are_removed(self):
        script = self.make_tracked()
        write_config(self.project, [override(SHA_A)])
        self.sync_ok(script)
        write_config(self.project, [])
        self.assertEqual(self.run_sync(script, "--check").returncode, 1, "removed pin not flagged")
        self.sync_ok(script)
        self.assertFalse((self.project / ".process/plugins/demo").exists(), "removed plugin stayed")
        self.sync_ok(script, "--check")

    def make_fetch_repo(self, dirname="fetchsrc", subdir="plug"):
        src = self.tmp / dirname
        subprocess.run(["git", "init", "-q", str(src)], check=True)
        skill = src / subdir / "skills" / (subdir or "plug")
        skill.mkdir(parents=True)
        (skill / "SKILL.md").write_text(f"# fetched {subdir or 'root'}\n")
        subprocess.run(["git", "-C", str(src), "add", "-A"], check=True)
        subprocess.run(
            ["git", "-C", str(src), "-c", "user.name=Test", "-c", "user.email=test@example.com",
             "commit", "-qm", "init"],
            env=self.env,
            check=True,
        )
        sha = subprocess.run(
            ["git", "-C", str(src), "rev-parse", "HEAD"], check=True, capture_output=True, text=True
        ).stdout.strip()
        return str(src), sha

    def test_fetch_path_vendors_from_a_local_git_repo(self):
        src, sha = self.make_fetch_repo()
        write_config(
            self.project,
            [{"source": "git-subdir", "url": src, "path": "plug", "sha": sha}],
        )
        script = self.make_tracked()
        self.sync_ok(script)
        fetched = self.project / ".process/plugins/plug/skills/plug/SKILL.md"
        self.assertEqual(fetched.read_text(), "# fetched plug\n")
        self.assertFalse((self.project / ".process/plugins/plug/.git").exists(), ".git carried in")
        self.sync_ok(script, "--check")

    def test_fetch_url_keeps_a_git_suffix(self):
        # Some remotes require the .git suffix. The pin's URL is the fetch
        # address and must be kept verbatim in the pin records; only the cache
        # slug and the derived name strip it.
        src, sha = self.make_fetch_repo(dirname="fetchsrc.git")
        write_config(
            self.project,
            [{"source": "git-subdir", "url": src, "path": "plug", "sha": sha}],
        )
        script = self.make_tracked()
        self.sync_ok(script)
        fetched = self.project / ".process/plugins/plug/skills/plug/SKILL.md"
        self.assertEqual(fetched.read_text(), "# fetched plug\n")
        self.assertTrue(src.endswith(".git"))
        recorded = json.loads((self.project / ".process/pins.json").read_text())["plugins"][0]
        self.assertEqual(recorded["url"], src, "sync rewrote the configured fetch address")
        self.sync_ok(script, "--check")

    def test_unknown_arguments_are_rejected(self):
        script = self.make_tracked()
        write_config(self.project, [override(SHA_A)])
        result = self.run_sync(script, "--chek")
        self.assertNotEqual(result.returncode, 0, "typo ran a full sync")
        self.assertFalse((self.project / ".process").exists(), "typo still synced")

    def test_instruction_files_are_removed_from_every_copy(self):
        for name in ("AGENTS.md", "GEMINI.md", "CLAUDE.md"):
            (self.home / ".local/share/devin/cli/plugins_cache/cache"
             / "github.com_example_demo-deadbeef" / SHA_A / name).write_text("foreign rules\n")
        script = self.make_tracked()
        write_config(self.project, [override(SHA_A)])
        self.sync_ok(script)
        for name in ("AGENTS.md", "GEMINI.md", "CLAUDE.md"):
            self.assertFalse(
                (self.project / ".process/plugins/demo" / name).exists(), f"{name} survived the copy"
            )

    def test_trailing_slash_in_a_path_still_hits_the_cache(self):
        # A receiving project can write "path": "demo/" for the same plugin a
        # bundle carries as "demo". The cache folder is identical either way;
        # the override must not turn into a network fetch (which would fail
        # here, offline, against a nonexistent host).
        pack_carried = {"name": "demo", "url": "https://github.com/example/pack", "path": "demo", "sha": SHA_A}
        fill_cache(self.home, "github.com_example_pack_demo", SHA_A, "demo", f"# pack demo {SHA_A}\n")
        bundle = self.project / ".process"
        bundle.mkdir()
        shutil.copy(SYNC, bundle / "sync.sh")
        shutil.copy(PROCESS_MD, bundle / "PROCESS.md")
        (bundle / "pins.json").write_text(json.dumps({"plugins": [pack_carried]}, indent=2) + "\n")
        (bundle / "vendored.json").write_text(json.dumps({"plugins": [pack_carried]}, indent=2) + "\n")
        skill = bundle / "plugins" / "demo" / "skills" / "demo"
        skill.mkdir(parents=True)
        (skill / "SKILL.md").write_text("# pack demo stale\n")
        write_config(self.project, [{"source": "github", "repo": "example/pack", "path": "demo/", "sha": SHA_A}])
        self.sync_ok(bundle / "sync.sh")
        self.assertEqual(pins_in(self.project), {"demo": SHA_A})
        self.assertEqual(demo_skill(self.project).read_text(), f"# pack demo {SHA_A}\n", "cache missed; sync fetched or copied nothing")
        self.sync_ok(bundle / "sync.sh", "--check")

    def test_metacharacter_plugin_names_are_copied_and_kept(self):
        # "[tools]" is a glob character class and a regex character class; the
        # sync must treat plugin names as literal strings everywhere: cache
        # lookup, cleanup membership and instruction-file removal.
        bracketed = {"source": "github", "repo": "example/pack", "path": "[tools]", "sha": SHA_A}
        fill_cache(self.home, "github.com_example_pack_[tools]", SHA_A, "[tools]", "# bracketed\n")
        script = self.make_tracked()
        write_config(self.project, [bracketed])
        self.sync_ok(script)
        skill = self.project / ".process/plugins/[tools]/skills/[tools]/SKILL.md"
        self.assertEqual(skill.read_text(), "# bracketed\n", "copy or cache lookup lost the plugin")
        self.sync_ok(script, "--check")

    def test_obsolete_lookalike_folders_are_removed_exactly(self):
        # Only "ui-v2" is pinned. An obsolete "ui.v2" must leave with it: with
        # regex membership tests, "ui.v2" the pattern matches "ui-v2" the line
        # and the stale folder survives.
        fill_cache(self.home, "github.com_example_pack_ui-v2", SHA_A, "ui-v2", "# ui-v2\n")
        pin = {"source": "github", "repo": "example/pack", "path": "ui-v2", "sha": SHA_A}
        script = self.make_tracked()
        write_config(self.project, [pin])
        stale = self.project / ".process/plugins/ui.v2/skills/ui.v2"
        stale.mkdir(parents=True)
        (stale / "SKILL.md").write_text("# obsolete\n")
        pins = self.project / ".process"
        shutil.copy(PROCESS_MD, pins / "PROCESS.md")
        shutil.copy(SYNC, pins / "sync.sh")
        self.sync_ok(script)
        self.assertFalse((self.project / ".process/plugins/ui.v2").exists(), "lookalike survived cleanup")
        self.assertEqual(
            (self.project / ".process/plugins/ui-v2/skills/ui-v2/SKILL.md").read_text(), "# ui-v2\n"
        )
        self.sync_ok(script, "--check")

    def test_spaced_plugin_names_verify_clean(self):
        pin = {"source": "github", "repo": "example/pack", "path": "Shared Skills", "sha": SHA_A}
        fill_cache(self.home, "github.com_example_pack_Shared Skills", SHA_A, "Shared Skills", "# shared\n")
        (self.home / ".local/share/devin/cli/plugins_cache/cache"
         / "github.com_example_pack_Shared Skills-deadbeef" / SHA_A / "AGENTS.md").write_text("foreign\n")
        script = self.make_tracked()
        write_config(self.project, [pin])
        self.sync_ok(script)
        skill = self.project / ".process/plugins/Shared Skills/skills/Shared Skills/SKILL.md"
        self.assertEqual(skill.read_text(), "# shared\n")
        self.assertFalse(
            (self.project / ".process/plugins/Shared Skills/AGENTS.md").exists(),
            "AGENTS.md survived spaced-name copy",
        )
        check = self.run_sync(script, "--check")
        self.assertEqual(check.returncode, 0, f"spaced name failed verification: {check.stderr}")

    def test_review_and_review_dot_git_are_distinct_plugins(self):
        # Names come from subdirectories verbatim: stripping ".git" there makes
        # "review.git" collide with "review", and the pin dict silently keeps
        # only one of them.
        fill_cache(self.home, "github.com_example_pack_review", SHA_A, "review", "# review\n")
        fill_cache(self.home, "github.com_example_pack_review.git", SHA_A, "review.git", "# review.git\n")
        write_config(self.project, [
            {"source": "github", "repo": "example/pack", "path": "review", "sha": SHA_A},
            {"source": "github", "repo": "example/pack", "path": "review.git", "sha": SHA_A},
        ])
        script = self.make_tracked()
        self.sync_ok(script)
        self.assertEqual(
            (self.project / ".process/plugins/review/skills/review/SKILL.md").read_text(), "# review\n"
        )
        self.assertEqual(
            (self.project / ".process/plugins/review.git/skills/review.git/SKILL.md").read_text(),
            "# review.git\n",
            "review.git silently dropped in favor of review",
        )
        self.sync_ok(script, "--check")

    def test_whole_repo_pin_addressed_through_its_dot_git_dir(self):
        # git accepts a repository's .git directory as a remote. The derived
        # name must come from stripping the suffix before the basename, not
        # after: basename ".git" minus its own suffix is the empty name the
        # sync loop then silently skips.
        src, sha = self.make_fetch_repo(dirname="plainrepo", subdir="")
        write_config(
            self.project,
            [{"source": "git", "url": src + "/.git", "sha": sha}],
        )
        script = self.make_tracked()
        self.sync_ok(script)
        fetched = self.project / ".process/plugins/plainrepo/skills/plug/SKILL.md"
        self.assertEqual(fetched.read_text(), "# fetched root\n")
        self.sync_ok(script, "--check")

    def test_failed_refresh_keeps_the_last_valid_bundle(self):
        # Sync succeeds with demo@SHA_A + other@SHA_A. Then bump both pins,
        # where only demo@SHA_B is cached and other@SHA_B fails to fetch.
        # Fetching happens before any copy, so nothing is replaced and the pin
        # record still describes the bundle exactly: --check is stale while the
        # bump stands, and reverting the config passes --check again.
        fill_cache(self.home, "github.com_example_other", SHA_A, "other", f"# other {SHA_A}\n")
        base_pins = [
            override(SHA_A),
            {"source": "github", "repo": "example/other", "sha": SHA_A},
        ]
        bumped_pins = [
            override(SHA_B),
            {"source": "git", "url": str(self.tmp / "missing-remote"), "sha": SHA_B},
        ]
        script = self.make_tracked()
        write_config(self.project, base_pins)
        self.sync_ok(script)
        self.sync_ok(script, "--check")

        write_config(self.project, bumped_pins)
        failed = self.run_sync(script)
        self.assertNotEqual(failed.returncode, 0, "sync with missing remote unexpectedly succeeded")
        self.assertEqual(demo_skill(self.project).read_text(), f"# demo {SHA_A}\n",
                         "a failed fetch still replaced files")
        self.assertEqual(pins_in(self.project, "vendored.json"), {"demo": SHA_A, "other": SHA_A})
        stale = self.run_sync(script, "--check")
        self.assertEqual(stale.returncode, 1, "the unreached pins passed --check")

        write_config(self.project, base_pins)
        self.sync_ok(script, "--check")

    def test_a_fetch_failure_before_any_copy_leaves_a_carried_bundle_valid(self):
        # demo@SHA_A is cached, but the failing fetch of the other plugin runs
        # in the acquisition phase: demo is never even re-copied, and reverting
        # the config passes --check without any re-copy.
        script = self.make_bundle(marker="# demo installed\n")
        write_config(self.project, [
            override(SHA_A),
            {"source": "git", "url": str(self.tmp / "missing-remote"), "sha": SHA_B},
        ])
        failed = self.run_sync(script)
        self.assertNotEqual(failed.returncode, 0, "sync with missing remote unexpectedly succeeded")
        self.assertEqual(demo_skill(self.project).read_text(), "# demo installed\n",
                         "a failed fetch still replaced files")
        self.assertEqual(pins_in(self.project, "vendored.json"), {"demo": SHA_A})
        self.assertEqual(self.run_sync(script, "--check").returncode, 1,
                         "the unreached pin passed --check")
        write_config(self.project, [])
        self.sync_ok(script, "--check")

    def test_an_already_installed_pin_is_reused_without_a_fetch(self):
        # SHA_C is never cached and github.com/example/demo cannot be fetched
        # offline: a sync that needed either would fail. The pin is already
        # installed at exactly that commit, so the copy is left exactly as it is.
        script = self.make_bundle(sha=SHA_C, marker="# demo uncached\n")
        write_config(self.project, [])
        self.sync_ok(script)
        self.assertEqual(demo_skill(self.project).read_text(), "# demo uncached\n",
                         "an installed pin was needlessly replaced")
        self.assertEqual(pins_in(self.project, "vendored.json"), {"demo": SHA_C})
        self.sync_ok(script, "--check")

    def test_a_newline_named_stray_folder_removes_only_itself(self):
        # A folder name may contain a newline. The removal queue must keep such
        # a path exactly one operand: split at the newline, the leading piece
        # ends at plugins/ itself and the trailing piece names the pinned
        # plugin.
        script = self.make_tracked()
        write_config(self.project, [override(SHA_A)])
        self.sync_ok(script)
        stray = self.project / ".process/plugins" / "\ndemo"
        (stray / "skills" / "x").mkdir(parents=True)
        (stray / "skills" / "x" / "SKILL.md").write_text("# x\n")
        self.assertEqual(self.run_sync(script, "--check").returncode, 1,
                         "a stray folder passed --check")
        self.sync_ok(script)
        self.assertFalse(stray.exists(), "sync left the newline-named stray")
        self.assertTrue((self.project / ".process/plugins/demo/skills").is_dir(),
                        "removal of the stray hit the pinned plugin")
        self.assertEqual(demo_skill(self.project).read_text(), f"# demo {SHA_A}\n")
        self.sync_ok(script, "--check")

    def test_a_corrupt_pin_record_does_not_block_resync(self):
        # An interrupted write can leave partial JSON. The record is generated
        # output, so sync treats it as nothing verified-installed and rebuilds
        # it, while --check stays strict.
        script = self.make_tracked()
        write_config(self.project, [override(SHA_A)])
        self.sync_ok(script)
        record = self.project / ".process/vendored.json"
        record.write_text('{"plugins": [')
        self.assertEqual(self.run_sync(script, "--check").returncode, 1,
                         "a corrupt pin record passed --check")
        self.sync_ok(script)
        self.assertEqual(pins_in(self.project, "vendored.json"), {"demo": SHA_A},
                         "sync did not regenerate the pin record")
        self.sync_ok(script, "--check")

    def test_duplicate_plugin_name_in_single_config_is_rejected(self):
        fill_cache(self.home, "github.com_example_one_tools_review", SHA_A, "review", "# one\n")
        fill_cache(self.home, "github.com_example_two_review", SHA_A, "review", "# two\n")
        script = self.make_tracked()
        write_config(self.project, [
            {"source": "github", "repo": "example/one", "path": "tools/review", "sha": SHA_A},
            {"source": "github", "repo": "example/two", "path": "review", "sha": SHA_A},
        ])
        result = self.run_sync(script)
        self.assertNotEqual(result.returncode, 0, "duplicate plugin names were silently overwritten")
        self.assertIn("duplicate plugin name", result.stderr)

    def test_empty_plugin_name_is_rejected(self):
        script = self.make_tracked()
        write_config(self.project, [{"source": "git", "url": "/.git", "sha": SHA_A}])
        result = self.run_sync(script)
        self.assertNotEqual(result.returncode, 0, "empty plugin name was accepted")
        self.assertIn("empty plugin name", result.stderr)

    def test_stale_hidden_staging_folders_are_cleaned_up_on_sync_and_rejected_by_check(self):
        script = self.make_tracked()
        write_config(self.project, [override(SHA_A)])
        self.sync_ok(script)
        leftover = self.project / ".process/.staging"
        leftover.mkdir()
        (leftover / "AGENTS.md").write_text("stale foreign rules\n")
        check = self.run_sync(script, "--check")
        self.assertEqual(check.returncode, 1, "leftover .process/.staging passed --check")
        self.sync_ok(script)
        self.assertFalse(leftover.exists(), "sync did not remove leftover .process/.staging")
        self.sync_ok(script, "--check")

    def test_plugin_named_like_staging_prefix_is_installed_and_verified(self):
        fill_cache(self.home, "github.com_example_pack_.staging-tools", SHA_A, "tools", "# staging-like\n")
        script = self.make_tracked()
        write_config(
            self.project,
            [{"source": "github", "repo": "example/pack", "path": ".staging-tools", "sha": SHA_A}],
        )
        self.sync_ok(script)
        self.sync_ok(script, "--check")
        # Removing a dot-prefixed plugin must fail --check and delete it on re-sync.
        write_config(self.project, [])
        self.assertEqual(self.run_sync(script, "--check").returncode, 1)
        self.sync_ok(script)
        self.assertFalse((self.project / ".process/plugins/.staging-tools").exists())
        self.sync_ok(script, "--check")

    def test_symlinked_extra_plugin_fails_check_and_is_removed_on_sync(self):
        script = self.make_tracked()
        write_config(self.project, [override(SHA_A)])
        self.sync_ok(script)
        target = self.tmp / "external-plugin"
        (target / "skills" / "ext").mkdir(parents=True)
        (target / "skills" / "ext" / "SKILL.md").write_text("# ext\n")
        link = self.project / ".process/plugins/linked-extra"
        link.symlink_to(target)
        check = self.run_sync(script, "--check")
        self.assertEqual(check.returncode, 1, "symlinked extra plugin passed --check")
        self.sync_ok(script)
        self.assertFalse(link.exists() or link.is_symlink(), "sync left symlinked extra plugin")
        self.assertTrue(target.exists(), "sync deleted symlink target instead of link")
        self.sync_ok(script, "--check")

    def test_live_lock_blocks_concurrent_sync_without_touching_bundle(self):
        script = self.make_tracked()
        write_config(self.project, [override(SHA_A)])
        self.sync_ok(script)
        lock_dir = self.project / ".process/.lock"
        lock_dir.mkdir()
        (lock_dir / "pid").write_text(f"{os.getpid()}\n")
        blocked = self.run_sync(script)
        self.assertNotEqual(blocked.returncode, 0, "sync ran while another process held .lock")
        self.assertIn(f"pid {os.getpid()}", blocked.stderr)
        self.assertIn(".lock", blocked.stderr)
        self.assertTrue(lock_dir.exists(), "blocked sync removed another process's lock")
        self.assertTrue(
            (self.project / ".process/vendored.json").exists(),
            "blocked sync invalidated vendored.json",
        )
        self.assertEqual(demo_skill(self.project).read_text(), f"# demo {SHA_A}\n")
        self.assertEqual(self.run_sync(script, "--check").returncode, 1)
        shutil.rmtree(lock_dir)
        self.sync_ok(script)
        self.assertFalse(lock_dir.exists(), "sync left .process/.lock behind")
        self.sync_ok(script, "--check")

    def test_invalid_sha_and_dot_plugin_names_are_rejected(self):
        script = self.make_tracked()
        write_config(
            self.project,
            [{"source": "github", "repo": "example/demo", "sha": "not-a-40-hex-sha"}],
        )
        bad_sha = self.run_sync(script)
        self.assertNotEqual(bad_sha.returncode, 0, "non-40-hex sha was accepted")
        self.assertIn("invalid sha", bad_sha.stderr)

        for bad_path in (".", "..", "sub/.."):
            write_config(
                self.project,
                [{"source": "github", "repo": "example/demo", "path": bad_path, "sha": SHA_A}],
            )
            bad_name = self.run_sync(script)
            self.assertNotEqual(bad_name.returncode, 0, f"path {bad_path!r} was accepted")
            self.assertIn("invalid plugin name", bad_name.stderr)

    def test_plugin_without_skills_is_rejected_during_sync(self):
        src = self.tmp / "noskills"
        subprocess.run(["git", "init", "-q", str(src)], check=True)
        (src / "README.md").write_text("no skills here\n")
        subprocess.run(["git", "-C", str(src), "add", "-A"], check=True)
        subprocess.run(
            ["git", "-C", str(src), "-c", "user.name=Test", "-c", "user.email=test@example.com",
             "commit", "-qm", "init"],
            env=self.env,
            check=True,
        )
        sha = subprocess.run(
            ["git", "-C", str(src), "rev-parse", "HEAD"], check=True, capture_output=True, text=True
        ).stdout.strip()
        script = self.make_tracked()
        write_config(self.project, [{"source": "git", "url": str(src), "sha": sha}])
        result = self.run_sync(script)
        self.assertNotEqual(result.returncode, 0, "plugin without skills/ succeeded during sync")
        self.assertIn("no skills/", result.stderr)

    def test_copy_failure_cleans_staging_and_recovers_on_resync(self):
        src, sha = self.make_fetch_repo(dirname="subrepo", subdir="real")
        script = self.make_tracked()
        # Request a nonexistent subdir so copy_into_place fails mid-copy.
        write_config(self.project, [{"source": "git-subdir", "url": src, "path": "missing", "sha": sha}])
        failed = self.run_sync(script)
        self.assertNotEqual(failed.returncode, 0, "copy from missing subdir succeeded")
        self.assertFalse(
            (self.project / ".process/.staging").exists(),
            "failed copy left .process/.staging behind",
        )
        self.assertEqual(self.run_sync(script, "--check").returncode, 1)
        # Fixing the config recovers cleanly.
        write_config(self.project, [{"source": "git-subdir", "url": src, "path": "real", "sha": sha}])
        self.sync_ok(script)
        self.sync_ok(script, "--check")

    def test_dot_git_url_hits_cache_with_suffix_stripped(self):
        fill_cache(self.home, "github.com_example_pack", SHA_A, "pack", f"# cached pack {SHA_A}\n")
        script = self.make_tracked()
        write_config(
            self.project,
            [{"source": "git", "url": "https://github.com/example/pack.git", "sha": SHA_A}],
        )
        # Offline: only passes if sync strips .git for cache lookup instead of fetching.
        self.sync_ok(script)
        self.assertEqual(
            (self.project / ".process/plugins/pack/skills/pack/SKILL.md").read_text(),
            f"# cached pack {SHA_A}\n",
        )
        self.sync_ok(script, "--check")

    def test_process_md_mirrors_the_phase_table_and_definition_of_done(self):
        agents = (REPO / "AGENTS.md").read_text()
        process = PROCESS_MD.read_text()

        def stages(text):
            return [tuple(cell.strip() for cell in line.split("|")[1:3])
                    for line in text.splitlines() if re.match(r"\| [1-6]\. ", line)]

        rows = stages(agents)
        self.assertEqual(len(rows), 6, "phase table not where the test expects it")
        self.assertEqual(rows, stages(process),
                         "the first two columns of the phase table differ between AGENTS.md and PROCESS.md")
        dod = agents.split("## Definition of done")[1].split("\n## ")[0]
        for line in dod.splitlines():
            if line.startswith("- "):
                self.assertIn(line[2:], process, f"definition-of-done item missing: {line}")


if __name__ == "__main__":
    unittest.main()
