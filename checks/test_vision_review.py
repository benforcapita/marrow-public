import contextlib
import io
import json
import os
import tempfile
import tomllib
import unittest
import urllib.error
from pathlib import Path
from unittest import mock

import consistency
import vision_review


ROOT = Path(__file__).resolve().parent.parent
RULES = "## Vision check\n\n| V1 | Who starts it? |\n| V2 | Is it agnostic? |\n"
QUESTIONS = """model = "jev-1.16.0"
[[question]]
rule = "V1"
name = "asks"
ask = "Does a brick ask?"
yes = "It asks."
no = "It reads."
[[question]]
rule = "V2"
name = "knows"
ask = "Does a brick know its user?"
yes = "It does."
no = "It does not."
"""
DESIGN = ("# LLD 08\n\n**Draft.**\n\n## Vision check\n\n| V1 | AUTHOR CLAIM ([a](#b)). |\n\n"
          "## Events\n\nThe host sends each key press.\n")


def reply(**chances):
    return {"model": "jev-1.16.0", "answers": {
        name: {"type": "noul", "noul": chance} if name in ("asks", "knows") else
        {"type": "choice", "probabilities": {"breaks": chance, "follows": 0, "unrelated": 0}}
        for name, chance in chances.items()}}


class VisionReview(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.home = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(mock.patch.dict(os.environ, {"TYPESAFE_API_KEY": "secret-key", "XDG_CONFIG_HOME": str(self.home)}))
        for name, text in (("AGENTS.md", RULES), ("checks/vision_questions.toml", QUESTIONS),
                           ("docs/lld/08-input.md", DESIGN)):
            self.write(name, text)

    def write(self, name, text):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def run_main(self, *arguments, answer=None, error=None):
        self.sent, arguments = [], arguments or ("review",)

        def send(request, timeout):
            self.sent.append(request)
            if error:
                raise error
            given = answer[len(self.sent) - 1] if isinstance(answer, list) else answer
            return io.BytesIO(json.dumps(given).encode())
        with (mock.patch("urllib.request.urlopen", send), mock.patch("time.sleep"),
              contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()) as err):
            status = vision_review.main([*arguments], self.root)
        self.output = out.getvalue() + err.getvalue()
        return status

    def test_a_design_that_fits_leaves_a_record_that_the_gate_accepts(self):
        self.assertEqual(len(list(consistency.unreviewed_designs(self.root))), 1)
        self.assertEqual(self.run_main(answer=reply(asks=0.04, knows=0.4)), 0)
        self.assertEqual(list(consistency.unreviewed_designs(self.root)), [])
        self.assertIn("unsure", self.output)
        sent = json.loads(self.sent[0].data)
        self.assertEqual(sent["model"], "jev-1.16.0")
        self.assertIn("The host sends each key press.", sent["state"])
        # The author's own answers would lead the reviewer.
        self.assertNotIn("AUTHOR CLAIM", sent["state"])
        self.assertEqual(sent["questions"]["asks"], {"type": "noul", "instructions": "Does a brick ask?",
                                                     "criteria": {"true": "It asks.", "false": "It reads."}})

    def test_a_conflict_fails_here_and_in_the_gate(self):
        self.assertEqual(self.run_main(answer=reply(asks=0.93, knows=0.1)), 1)
        self.assertIn("V1", self.output)
        self.assertIn("Does a brick ask?", self.output)
        self.assertEqual(len(list(consistency.unreviewed_designs(self.root))), 1)

    def test_a_review_is_for_one_text_one_set_of_rules_and_one_set_of_questions(self):
        self.run_main(answer=reply(asks=0.1, knows=0.1))
        for name, old, new, count in (
            ("docs/lld/08-input.md", "**Draft.**", "**Approved.**", 0),
            ("docs/lld/08-input.md", "AUTHOR CLAIM", "Another claim", 0),
            ("docs/lld/08-input.md", "The host sends", "The brick asks for", 1),
            # Only the status in bold is left out of the text before the first heading.
            ("docs/lld/08-input.md", "**Draft.**", "**Draft.** The brick polls.", 1),
            ("docs/lld/08-input.md", "**Draft.**", "**Draft.**\n\nThe brick polls.", 1),
            ("docs/lld/08-input.md", "**Draft.**", "**The brick polls.**", 1),
            ("AGENTS.md", "Who starts it?", "Who starts it, and why?", 1),
            ("checks/vision_questions.toml", "Does a brick ask?", "Does it poll?", 1),
        ):
            with self.subTest(new):
                before = (self.root / name).read_text()
                self.write(name, before.replace(old, new))
                self.assertEqual(len(list(consistency.unreviewed_designs(self.root))), count)
                self.write(name, before)

    def test_only_a_real_status_line_is_left_out(self):
        for status in ("**Draft.**", "**Outline.** Needs 01.", "**Approved by Ben on 2026-12-29 ([D1](../wiki/decisions.md#d001)).** Needs 01.",
                       "**Draft for Ben's review.**", "**Implemented ([D1](../wiki/decisions.md#d001)).**",
                       "**Approved by Ben on 2026-12-29 ([D1](../wiki/decisions.md#d001)), with [plan 07](../plans/07-render-retro.md). PRs 1 and 2 are built.**",
                       "**Approved by Ben on 2026-12-29, with [plan 07](./../plans/07-render-retro.md).**",
                       "**Approved by Ben on 24 December 2026** ([trace](t.md)).",
                       "**Approved by Ben on 2026-12-28 with Q1=B ([D1](../wiki/decisions.md#d001)); [plan 06](../plans/06-platform.md) approved by Ben on 2026-12-28.**"):
            with self.subTest(status):
                self.assertNotIn("**", consistency.reviewed_text(f"# LLD\n\n{status}\n\n## Events\n\nIt reads.\n"))
        for body in ("# LLD\n\n**Draft behavior: the renderer polls.**\n\n## Events\n",
                     "## Events\n\n**Approved by Ben: the renderer polls.**\n",
                     "# LLD\n\n**Outline.**\n\n## Events\n\n**Draft.** The renderer polls.\n",
                     "**Implemented like this: the renderer polls.**\n",
                     "# LLD\n\n**Draft. The renderer polls every entity.**\n",
                     "# LLD\n\n**Approved by Ben on 2026-12-29. The renderer polls.**\n",
                     "# LLD\n\n**Approved by Ben on 2026-12-29 ([The renderer polls](d)), with a brick.**\n",
                     "# LLD\n\n**Implemented ([the renderer polls](d)).**\n",
                     "# LLD\n\n**Implemented ([D1](d-the-renderer-polls-entities \"the renderer polls\")).**\n"):
            with self.subTest(body):
                self.assertIn("the renderer polls", consistency.reviewed_text(body).lower())
        # A new wording has to be added to the filter, or the approval itself
        # would void the review. These three open with other words.
        for page in sorted((ROOT / "docs/lld").glob("*.md")):
            if page.name not in {"01-kernel-runtime.md", "01a-ecs-adapter.md", "02-brick-system.md"}:
                with self.subTest(page.name):
                    intro = page.read_text().split("\n## ")[0]
                    self.assertNotEqual(consistency.reviewed_text(intro), intro)
        # An address with words in it is no page of ours.
        self.assertIn("polls-every-entity", consistency.reviewed_text("**Implemented ([D1](https://example.com/polls-every-entity)).**\n"))
        # A second one is not the status.
        self.assertIn("**Draft.**", consistency.reviewed_text("**Outline.**\n\n## Events\n\n**Draft.** It polls.\n"))

    def test_an_edit_during_the_review_voids_it(self):
        page, answer = self.root / "docs/lld/08-input.md", json.dumps(reply(asks=0.1, knows=0.1)).encode()

        def send(request, timeout):
            page.write_text(page.read_text() + "\nThe brick polls.\n")
            return io.BytesIO(answer)
        with (mock.patch("urllib.request.urlopen", send), contextlib.redirect_stdout(io.StringIO()),
              contextlib.redirect_stderr(io.StringIO()) as problem):
            self.assertEqual(vision_review.main(["review"], self.root), 2)
        self.assertIn("changed while", problem.getvalue())
        self.assertFalse((self.root / "docs/reviews/08-input.json").exists())

    def test_an_edited_record_does_not_pass(self):
        self.run_main(answer=reply(asks=0.93, knows=0.1))
        path = self.root / "docs/reviews/08-input.json"
        record = json.loads(path.read_text())
        for name, change in (("result only", lambda answers: answers["asks"].update(result="fits")),
                             ("answer removed", lambda answers: answers.pop("asks"))):
            with self.subTest(name):
                edited = json.loads(json.dumps(record))
                change(edited["answers"])
                path.write_text(json.dumps(edited))
                self.assertEqual(len(list(consistency.unreviewed_designs(self.root))), 1)
        path.write_text("not json")
        self.assertEqual(len(list(consistency.unreviewed_designs(self.root))), 1)

    def test_no_answer_is_never_a_pass(self):
        broken = urllib.error.HTTPError("https://api.typesafe.ai", 401, "Unauthorized", {}, io.BytesIO(b"no"))
        self.addCleanup(broken.close)
        for name, given in (("refused", {"error": broken}), ("offline", {"error": urllib.error.URLError("down")}),
                            ("a question left out", {"answer": reply(asks=0.1)}),
                            ("not a probability", {"answer": reply(asks=0.1, knows=7)})):
            with self.subTest(name):
                self.assertEqual(self.run_main(**given), 2)
                self.assertFalse((self.root / "docs/reviews/08-input.json").exists())
                self.assertNotIn("secret-key", self.output)
        with mock.patch.dict(os.environ, {"TYPESAFE_API_KEY": ""}):
            self.assertEqual(self.run_main(), 2)
            self.assertIn("checks/vision key", self.output)
            self.assertEqual(self.sent, [])

    def test_a_busy_service_is_asked_again(self):
        busy = urllib.error.HTTPError("https://api.typesafe.ai", 429, "Busy", {}, io.BytesIO(b""))
        self.addCleanup(busy.close)
        self.assertEqual(self.run_main(error=busy), 2)
        self.assertEqual(len(self.sent), vision_review.ATTEMPTS)

    def test_the_key_is_asked_once_and_kept_private(self):
        with mock.patch.dict(os.environ, {"TYPESAFE_API_KEY": ""}):
            with mock.patch("getpass.getpass", return_value=" typed-key \n"):
                self.assertEqual(self.run_main("key", answer={"models": []}), 0)
            self.assertEqual(self.sent[0].full_url, "https://api.typesafe.ai/v1/models")
            saved = self.home / "marrow/typesafe_key"
            self.assertEqual((saved.read_text(), saved.stat().st_mode & 0o777), ("typed-key", 0o600))
            self.assertNotIn("typed-key", self.output)
            self.assertEqual(self.run_main(answer=reply(asks=0.1, knows=0.1)), 0)
            self.assertEqual(self.sent[0].headers["Authorization"], "Bearer typed-key")
            # A key that TypeSafe refuses does not replace one that works.
            refused = urllib.error.HTTPError("https://api.typesafe.ai", 401, "Unauthorized", {}, io.BytesIO(b""))
            self.addCleanup(refused.close)
            with mock.patch("getpass.getpass", return_value="wrong"):
                self.assertEqual(self.run_main("key", error=refused), 2)
            self.assertEqual(saved.read_text(), "typed-key")
        self.run_main(answer=reply(asks=0.1, knows=0.1))
        self.assertEqual(self.sent[0].headers["Authorization"], "Bearer secret-key")

    def test_one_design_can_be_reviewed_while_it_is_an_outline(self):
        self.write("docs/lld/09-narrow.md", "**Outline.** Needs 02.\n\n## Flow\n\nIt compiles.\n")
        self.assertEqual(self.run_main("review", "09", answer=reply(asks=0.1, knows=0.1)), 0)
        self.assertEqual(len(self.sent), 3)
        self.assertTrue((self.root / "docs/reviews/09-narrow.json").is_file())
        for wrong in (("review", "77"), ("reviw",), ("review", "08", "09"), ("status", "08")):
            with self.subTest(wrong):
                self.assertEqual(self.run_main(*wrong, answer=reply(asks=0.1, knows=0.1)), 2)
                self.assertEqual(self.sent, [])

    def test_status_needs_no_key_and_no_network(self):
        with mock.patch.dict(os.environ, {"TYPESAFE_API_KEY": ""}):
            self.assertEqual(self.run_main("status"), 1)
        self.assertIn("08-input.md: needs a review", self.output)
        self.run_main(answer=reply(asks=0.1, knows=0.1))
        self.assertEqual(self.run_main("status"), 0)
        self.assertEqual(self.sent, [])
        self.assertIn("08-input.md: reviewed", self.output)

    def decide(self):
        self.write("AGENTS.md", "## Design principles (in priority order)\n\n1. **Light.** Few crates ([D1](d)).\n\n" + RULES)
        self.write("docs/wiki/decisions.md", "# Log\n" + "".join(
            f"\n## {key}\n\n- **Title:** {title}\n- **Status:** {status}\n- **Decision:** {text}\n"
            for key, title, status, text in (("D036", "Bricks are independent", "Accepted", "Entities use bricks."),
                                             ("D023", "Remove at once", "Superseded", "Same tick."),
                                             ("D051", "Latest tick", "Implemented", "Drawing reads it."))))

    def test_a_design_is_compared_with_the_architecture_and_every_decision_in_force(self):
        self.decide()
        names = [name for name, _ in consistency.statements(self.root)]
        self.assertEqual(names, ["design-principles-1", "D036", "D051"])
        fine = {"asks": 0.1, "knows": 0.1, "design-principles-1": 0.1, "D036": 0.1, "D051": 0.2}
        self.assertEqual(self.run_main(answer=reply(**fine)), 0)
        question = json.loads(self.sent[0].data)["questions"]["D036"]
        self.assertEqual(question["instructions"]["rule"], "Bricks are independent. Entities use bricks.")
        self.assertEqual(list(consistency.unreviewed_designs(self.root)), [])
        self.assertEqual(self.run_main(answer=reply(**fine | {"D036": 0.9})), 1)
        self.assertIn("Entities use bricks.", self.output)
        # One decision is a noisier question than a vision rule, so it needs more.
        self.assertEqual(self.run_main(answer=reply(**fine | {"D036": 0.8})), 0)
        self.assertIn("unsure    0.80  D036", self.output)
        self.run_main(answer=reply(**fine | {"D036": 0.9}))
        self.assertEqual(len(list(consistency.unreviewed_designs(self.root))), 1)
        # A review that skipped a decision is no review.
        self.assertEqual(self.run_main(answer=reply(asks=0.1, knows=0.1)), 2)

    def test_the_middle_of_three_answers_counts(self):
        self.assertEqual(self.run_main(answer=[reply(asks=chance, knows=0.1) for chance in (0.75, 0.2, 0.6)]), 0)
        self.assertIn("unsure    0.60", self.output)
        self.assertEqual(self.run_main(answer=[reply(asks=chance, knows=0.1) for chance in (0.75, 0.2, 0.8)]), 1)

    def test_decisions_about_how_we_work_are_left_out(self):
        self.decide()
        log = self.root / "docs/wiki/decisions.md"
        log.write_text(log.read_text().replace("# Log\n", "# Log\n\n| Development | [Latest](#d051) |\n| Product | [Bricks](#d036) |\n"))
        self.assertEqual([name for name, _ in consistency.statements(self.root)], ["design-principles-1", "D036"])

    def test_a_new_decision_reopens_every_design(self):
        self.decide()
        fine = {"asks": 0.1, "knows": 0.1, "design-principles-1": 0.1, "D036": 0.1, "D051": 0.2}
        self.run_main(answer=reply(**fine))
        log = self.root / "docs/wiki/decisions.md"
        log.write_text(log.read_text() + "\n## D069\n\n- **Title:** Ask\n- **Status:** Accepted\n- **Decision:** Entities ask.\n")
        self.assertEqual(len(list(consistency.unreviewed_designs(self.root))), 1)

    def test_a_long_log_is_sent_in_parts(self):
        self.decide()
        with mock.patch.object(vision_review, "ROOM", 1):
            self.run_main(answer=reply(**{"asks": 0.1, "knows": 0.1, "design-principles-1": 0.1, "D036": 0.1, "D051": 0.2}))
        self.assertEqual([len(json.loads(request.data)["questions"]) for request in self.sent], [1] * 15)

    def test_drafts_are_compared_without_a_record(self):
        self.write("a.md", "## Events\n\nThe brick asks.\n")
        self.write("b.md", "## Events\n\nThe entity asks.\n")
        paths = [str(self.root / name) for name in ("a.md", "b.md")]
        self.assertEqual(self.run_main("compare", *paths, answer=reply(asks=0.9, knows=0.4)), 0)
        self.assertEqual(len(self.sent), 6)
        self.assertIn("1 conflicts, 1 unsure", self.output)
        self.assertFalse((self.root / "docs/reviews").exists())
        self.assertEqual(self.run_main("compare", paths[0], answer={}), 2)
        self.assertEqual(self.run_main("compare", paths[0], "missing.md", answer={}), 2)

    def test_the_real_architecture_and_log_are_read(self):
        found = dict(consistency.statements(ROOT))
        for name in ("the-rule-everything-follows-1", "design-principles-2", "architecture-summary-1", "rules-for-brick-code-1", "D036", "D069"):
            self.assertIn(name, found)
        self.assertNotIn("D023", found)
        self.assertNotIn("D085", found)
        self.assertNotIn("](", "".join(found.values()))

    def test_calibration_needs_every_known_answer(self):
        self.write("checks/vision_cases.toml", '[[case]]\nname = "asks"\nbreaks = ["V1"]\ntext = "A brick asks."\n')
        self.assertEqual(self.run_main("calibrate", answer=reply(asks=0.9, knows=0.1)), 0)
        self.assertEqual(self.run_main("calibrate", answer=reply(asks=0.5, knows=0.1)), 1)
        self.assertEqual(self.run_main("calibrate", answer=reply(asks=0.9, knows=0.8)), 1)

    def test_every_rule_has_a_question_and_the_real_mistake_is_a_case(self):
        _, rules = consistency.vision(ROOT)
        questions = tomllib.loads((ROOT / "checks/vision_questions.toml").read_text())["question"]
        self.assertEqual({question["rule"] for question in questions}, set(rules))
        self.assertEqual(len({question["name"] for question in questions}), len(questions))
        cases = tomllib.loads((ROOT / "checks/vision_cases.toml").read_text())["case"]
        self.assertEqual(cases[0]["breaks"], ["V1"])
        self.assertIn("The brick asks with `Refresh`", (ROOT / "checks" / cases[0]["file"]).read_text())
        self.assertTrue(any(not case["breaks"] for case in cases))


if __name__ == "__main__":
    unittest.main()
