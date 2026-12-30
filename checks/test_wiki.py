import re
import unittest
from datetime import date
from pathlib import Path

import consistency


LOG = Path("docs/wiki/decisions.md")


class Wiki(unittest.TestCase):
    def test_records(self):
        index, *records = LOG.read_text().split("\n## ")
        self.assertTrue(records, "Decision log is empty")
        seen = set()
        for record in records:
            key, _, body = record.partition("\n")
            with self.subTest(decision=key):
                self.assertRegex(key, r"^D\d{3,}$")
                self.assertNotIn(key, seen, "Duplicate decision ID")
                seen.add(key)
                self.assertIn(f"](#{key.lower()})", index, "Add a link to the topic table")
                fields = dict(re.findall(r"^- \*\*(\w+):\*\* (.+)$", body, re.M))
                for name in ("Title", "Recorded", "Status", "Source", "Decision", "Why", "Impact"):
                    self.assertTrue(fields.get(name, "").strip(), f"Missing {name}")
                date.fromisoformat(fields["Recorded"])
                self.assertIn(fields["Status"], {"Proposed", "Accepted", "Implemented", "Superseded", "Rejected"})
                self.assertIn("](", fields["Source"], "Link a source for the decision")

    def test_wiki_links(self):
        pages = consistency.markdown_files(Path())
        self.assertIn(Path("checks/vision_cases/render-retro-first-draft.md"), pages)
        for page in pages:
            text = re.sub(r"```.*?```", "", page.read_text(), flags=re.S)
            for link in re.findall(r"\]\(([^)]+)\)", text):
                if link.startswith(("http:", "https:", "mailto:")):
                    continue
                with self.subTest(page=page, link=link):
                    name, _, anchor = link.partition("#")
                    target = page.parent / name if name else page
                    self.assertTrue(target.is_file(), f"Missing file: {target}")
                    if anchor:
                        headings = re.findall(r"^#+ (.+)$", target.read_text(), re.M)
                        slugs = [re.sub(r"[^\w -]", "", h.lower()).replace(" ", "-") for h in headings]
                        self.assertIn(anchor, slugs, f"Missing heading: {link}")
