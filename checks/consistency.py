"""Check that the documents, the shell scripts and the gates match the code.

Every rule here comes from mistakes that reviews kept finding
(docs/rust-guardrails.md lists them). Run on another tree by passing its root:

    python3 checks/consistency.py path/to/checkout
"""

import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path


PRODUCT = ("kernel", "engine", "tools", "bricks")
CODE = re.compile(r'"([a-z][a-z0-9_]*\.[a-z][a-z0-9_]*)"')
# Literals shaped like a code that are file names.
FILE_SUFFIXES = {"toml", "rs", "json", "html", "mmd", "md", "txt", "lock", "sh"}
FLAG = re.compile(r'"(--[a-z][a-z-]*)"')
# Recorded before the rule: the words were not kept, and nobody may invent them.
UNQUOTED_APPROVALS = {"D030", "D031", "D032", "D050", "D054", "D059"}
# Designs from before the rule, and two parts of designs that are still outlines.
BEFORE_VISION_CHECK = {"00", "01", "01a", "02", "03", "04", "05", "06", "10a", "15a"}
# The parts of AGENTS.md whose list items every design is compared with.
ARCHITECTURE = ("The rule everything follows", "Design principles", "Architecture summary", "Rules for brick code")
PUBLIC_REPO = "marrow-public"
OWN_REPO = re.compile(r"\b(?:github|githubusercontent)\.com/(?:repos/)?benforcapita/([\w.-]+)", re.I)
# Inline links, reference definitions and HTML attributes.
LINK_TARGET = re.compile(r"""(?:\]\(\s*<?|^\s*\[[^\]]+\]:\s*<?|\b(?:href|src)=["'])([^\s)>"']+)""")
IN_CHAT = r"\bin (?:chat|a call)\b"
# The functions that may make a call banned in clippy.toml. A new one belongs
# here only when it cannot call one of these.
SANCTIONED = {
    "engine/eng-gpu/src/access.rs": {"next_texture"},
    "engine/eng-gpu/src/session.rs": {"wait_idle", "configure_surface", "open_candidate"},
    "engine/eng-gpu/tests/access.rs": {"lose"},
    "engine/eng-gpu/tests/session.rs": {"forcing_software_selects_a_cpu_adapter_or_fails_closed"},
    "engine/eng-platform/src/windowed.rs": {"adapter_override_from_env"},
    "testing-suite/bricks/renderer/tests/link.rs": {"lose"},
    "testing-suite/scenarios/src/gpu.rs": {"windowed_proof_enabled"},
    "tools/eng-control/src/jsonrpc.rs": {"open"},
}
ATTRIBUTE = re.compile(r'#!?\[(?:[^\]"]|"(?:[^"\\]|\\.)*")*\]')
FUNCTION = r"(?:pub(?:\([^)]*\))?\s+)?(?:(?:const|async|unsafe)\s+)*fn\s+(\w+)"
BRICK_DOOR = re.compile(r'^[ \t]*(pub\s+(?:(?:const|async|unsafe|extern(?:\s+"[^"]*")?)\s+)*'
                        r"(?:(?:fn|mod|trait)\s+\w+|use\b[^;]*))([^{;]*)", re.M)
BRICK_CRATE_PATH = r"(?:(?:::)?eng_brick::|(?:crate|self)::(?:\w+::)*)?"
RETURNS_BRICK = re.compile(rf"->\s*(?:{BRICK_CRATE_PATH}NativeBrick|Result<\s*{BRICK_CRATE_PATH}NativeBrick,"
                           rf"\s*{BRICK_CRATE_PATH}ManifestError,?\s*>)\s*(?:where\b.*)?\Z", re.S)


def product_sources(root):
    for top in PRODUCT:
        yield from sorted((root / top).glob("*/src/**/*.rs"))


def product_text(path):
    """The shipped part of a source file: no comments and no unit tests."""
    text = re.split(r"^#\[cfg\(test\)\]\s*\nmod ", path.read_text(), maxsplit=1, flags=re.M)[0]
    return re.sub(r"^\s*//.*$", "", text, flags=re.M)


def package(folder):
    """The name that `cargo -p` takes, which need not be the folder's."""
    manifest = tomllib.loads((folder / "Cargo.toml").read_text()) if (folder / "Cargo.toml").is_file() else {}
    return manifest.get("package", {}).get("name", folder.name)


def documents(root):
    """The designs own every name. Plans are history, and the wiki explains."""
    return "\n".join(page.read_text() for page in sorted((root / "docs/lld").glob("*.md")))


def named(text, name):
    """A longer name does not document a shorter one."""
    return re.search(rf"(?<![\w.-]){re.escape(name)}(?![\w-]|\.\w)", text) is not None


def command_names(root):
    schema = root / "tools/eng-control/src/schema.rs"
    if not schema.is_file():
        return []
    return re.findall(r'^\s*name: "([a-z.]+)",$', product_text(schema), re.M)


def undocumented_codes(root):
    docs = documents(root)
    commands = set(command_names(root))
    first_use = {}
    for path in product_sources(root):
        for code in CODE.findall(product_text(path)):
            if code.split(".")[1] not in FILE_SUFFIXES and code not in commands:
                first_use.setdefault(code, path.relative_to(root))
    for code, path in sorted(first_use.items()):
        if not named(docs, code):
            yield f"{path}: document the error code `{code}` in the LLD that owns it, under docs/lld"


def undocumented_settings(root):
    docs = documents(root)
    settings = {}
    sources = [*product_sources(root), *sorted((root / "testing-suite").glob("**/src/**/*.rs"))]
    for path in sources:
        text = product_text(path)
        for name in [*re.findall(r'"(ENG_[A-Z_]+)"', text), *FLAG.findall(text)]:
            settings.setdefault(name, path.relative_to(root))
    for name, path in sorted(settings.items()):
        if not named(docs, name):
            yield f"{path}: document `{name}` under docs/lld; a setting nobody can find does not exist"


def undocumented_commands(root):
    page = root / "docs/lld/03-control-api.md"
    rows = set(re.findall(r"^\| `([a-z.]+)` \|", page.read_text(), re.M)) if page.is_file() else set()
    for name in command_names(root):
        if name not in rows:
            yield f"docs/lld/03-control-api.md: add a row for the command `{name}` to the command table"


def created_files(text):
    """The files that `- Create:` lines name from the root of the repository."""
    return [name for names in re.findall(r"^\s*- Create: (.+)$", text, re.M)
            for name in re.findall(r"`([\w.-]+/[\w./-]+\.\w+)`", names) if not name.startswith("src/")]


def missing_plan_files(root):
    """A ticked step, or a task with every step ticked, says a file was made."""
    tops = "|".join((*PRODUCT, "testing-suite", "checks", "lints", "docs"))
    for plan in sorted((root / "docs/plans").glob("*.md")):
        for number, line in enumerate(plan.read_text().splitlines(), 1):
            if not re.match(r"\s*- \[x\] ", line):
                continue
            for name in re.findall(rf"`((?:{tops})/[\w./-]+\.\w+)`", line):
                if not (root / name).exists():
                    yield f"{plan.relative_to(root)}:{number}: the ticked step names {name}, which does not exist"
        for task in re.split(r"^(?=#{2,3} )", plan.read_text(), flags=re.M):
            if "- [x] " in task and "- [ ] " not in task:
                for name in created_files(task):
                    if not (root / name).exists():
                        yield (f"{plan.relative_to(root)}: {task.splitlines()[0].strip('# ')!r} is done, "
                               f"but {name} does not exist; correct the plan")


def built_before_approval(root):
    """A design that still waits for approval has no code yet."""
    for page in sorted((root / "docs/lld").glob("*.md")):
        for paragraph in re.split(r"\n\s*\n", page.read_text()):
            if not re.search(r"\bawait(?:s|ing)\b[^.|]*\bapproval\b", paragraph):
                continue
            for link in re.findall(r"\]\((\.\./plans/[\w.-]+\.md)\)", paragraph):
                plan = page.parent / link
                created = created_files(plan.read_text()) if plan.is_file() else []
                built = [name for name in created if (root / name).exists()]
                if built:
                    yield (f"{page.relative_to(root)}: {plan.name} awaits approval, but {built[0]} exists; "
                           "get the approval and record it")


def section(text, title):
    """The part of a page under one level-two heading."""
    found = re.search(rf"^## {re.escape(title)}\s*$(.*?)(?=^## |\Z)", text, re.M | re.S)
    return found[1] if found else ""


def vision(root):
    """The text of the vision check and the names of its rules."""
    agents = root / "AGENTS.md"
    text = section(agents.read_text(), "Vision check") if agents.is_file() else ""
    return text, re.findall(r"^\| (V\d+) \|", text, re.M)


def open_designs(root):
    """The designs that must fit the vision: every LLD that is more than an outline."""
    for page in sorted((root / "docs/lld").glob("*.md")):
        number = page.name.split("-")[0]
        outline = re.search(r"^\*\*Outline\.\*\*", page.read_text(), re.M)
        if number not in BEFORE_VISION_CHECK and not (
                outline and not list((root / "docs/plans").glob(f"{number}-*.md"))):
            yield page


def statements(root):
    """What every design is compared with: each architecture rule in AGENTS.md
    and each decision in force about the engine. Nobody has to remember to list a new one."""
    def plain(text):
        return re.sub(r"\*\*|\s*\((?:\[[^\]]*\]\([^)]*\)[, ]*(?:to )?)+\)", "", text)

    def unlink(text):
        return re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", plain(text)).strip()
    agents = (root / "AGENTS.md").read_text() if (root / "AGENTS.md").is_file() else ""
    for title in ARCHITECTURE:
        if heading := re.search(rf"^## ({re.escape(title)}.*?)\s*$", agents, re.M):
            for number, item in enumerate(re.findall(r"^(?:- |\d+\. )(.+)$", section(agents, heading[1]), re.M), 1):
                yield f"{title.lower().replace(' ', '-')}-{number}", unlink(item)
    log = root / "docs/wiki/decisions.md"
    text = log.read_text() if log.is_file() else ""
    # The topic table marks the decisions about how we work, not what we build.
    working = {name for row in re.findall(r"^\| Development \|.*$", text, re.M) for name in re.findall(r"\(#(d\d+)\)", row)}
    for record in text.split("\n## ")[1:]:
        name = record.split("\n", 1)[0].strip()
        fields = dict(re.findall(r"^- \*\*(\w+):\*\* (.+)$", record, re.M))
        if fields.get("Status") in ("Accepted", "Implemented") and name.lower() not in working:
            yield name, unlink(f"{fields['Title']}. {fields['Decision']}")


def reviewed_text(design):
    """What the reviewer reads: the design without its status in bold, which only
    approval changes, and without the author's own answers, which would lead it."""
    intro, heading, body = re.match(r"(.*?)((?:^## |\Z))(.*)", design, re.M | re.S).groups()
    # Only links, dates and these words, so that no sentence can hide in it.
    words = r"\[(?:D\d+|(?:LLD|plan) \d+[a-z]?)\]\((?:\.\.?/)*[\w/-]+\.md(?:#[\w-]+)?\)|\d[\d-]*|(?:January|February|March|April|May|June|July|August|September|October|November|December) \d{4}|Q\d+=[A-Z]\b|approved|by Ben on|for Ben's (?:review|approval)|plan|within|with|and|in|PRs?|is|are|built|[ .,;()]"
    status = rf"^\*\*(?:Draft|Outline|Approved|Implemented)(?:{words})*\*\*"
    text = re.sub(status, "", intro, count=1, flags=re.M) + heading + body
    return re.sub(r"^## Vision check\s*$.*?(?=^## |\Z)", "", text, flags=re.M | re.S)


def fingerprint(root, page):
    """Names everything a review answers: the rules, the questions, the
    architecture, the decisions in force and the design."""
    parts = (vision(root)[0], (root / "checks/vision_questions.toml").read_text(),
             json.dumps(list(statements(root))), reviewed_text(page.read_text()))
    return hashlib.sha256("\0".join(parts).encode()).hexdigest()


def verdict(chance, statement=False):
    """A vision question uses TypeSafe's first thresholds. One architecture rule
    or decision is a noisier question: designs that Ben approved reach 0.9."""
    conflict, doubt = (0.9, 0.7) if statement else (0.7, 0.3)
    return "conflicts" if chance >= conflict else "unsure" if chance > doubt else "fits"


def unreviewed_designs(root):
    """An independent model read this very text and found no conflict."""
    questions = root / "checks/vision_questions.toml"
    names = {question["name"] for question in tomllib.loads(questions.read_text())["question"]} if questions.is_file() else set()
    compared = {name for name, _ in statements(root)}
    for page in open_designs(root):
        try:
            record = json.loads((root / "docs/reviews" / f"{page.stem}.json").read_text())
            fits = (names and record["fingerprint"] == fingerprint(root, page) and set(record["answers"]) == names | compared
                    and all(verdict(answer["chance"], name in compared) != "conflicts"
                            for name, answer in record["answers"].items()))
        except (OSError, ValueError, KeyError, TypeError):
            fits = False
        if not fits:
            yield (f"{page.relative_to(root)}: run `checks/vision review` on the present text and "
                   "fix what it flags; its answer belongs in docs/reviews")


def unfit_designs(root):
    """A design says how it meets each rule of the vision before Ben reads it."""
    _, rules = vision(root)
    if not rules:
        yield "AGENTS.md: the Vision check table is missing, so no design can be checked"
        return
    for page in open_designs(root):
        answers = re.findall(r"^\| (V\d+) \| (.+) \|$", section(page.read_text(), "Vision check"), re.M)
        for rule in rules:
            given = [answer for name, answer in answers if name == rule]
            words = re.sub(r"\[[^\]]*\]\([^)]*\)", "", given[0]).split() if given else []
            if len(given) != 1 or len(words) < 5 or "](" not in given[0]:
                yield (f"{page.relative_to(root)}: answer {rule} once under `## Vision check`: say how the design "
                       "meets the rule in AGENTS.md and link the part that shows it, or start with `Asks Ben:`")


def reads_content(manifest, workspace):
    cargo = manifest.with_name("Cargo.toml")
    if not cargo.is_file():
        return False
    crate = tomllib.loads(cargo.read_text())
    for table in [crate, *crate.get("target", {}).values()]:
        for name, spec in table.get("dependencies", {}).items():
            if isinstance(spec, dict) and spec.get("workspace"):
                spec = workspace.get(name)
            package_name = spec.get("package", name) if isinstance(spec, dict) else name
            if package_name == "eng-assets":
                return True
    return False


def workspace_dependencies(root):
    cargo = root / "Cargo.toml"
    return tomllib.loads(cargo.read_text()).get("workspace", {}).get("dependencies", {}) if cargo.is_file() else {}


def brick_manifests(root):
    for folder in ("bricks", "testing-suite/bricks"):
        yield from sorted((root / folder).glob("*/brick.toml"))


def content_brick_doors(root):
    workspace = workspace_dependencies(root)
    for manifest in brick_manifests(root):
        if not reads_content(manifest, workspace):
            continue
        library = manifest.with_name("src") / "lib.rs"
        for item, signature in BRICK_DOOR.findall(product_text(library)):
            if not (re.search(r"\bfn\s", item) and RETURNS_BRICK.search(signature)):
                yield (f"{library.relative_to(root)}: {item} could read Content for an entity; a brick that depends on "
                       "eng-assets exposes its events and functions that return NativeBrick, so make this private "
                       "or pub(crate) (LLD 10)")


def entity_content_reads(root):
    yield from content_brick_doors(root)
    command = ["cargo", "clippy", "--locked", "--quiet", "--workspace", "--no-deps",
               "--manifest-path", str(root / "Cargo.toml")]
    for manifest in brick_manifests(root):
        if manifest.with_name("Cargo.toml").is_file():
            command.extend(["--exclude", package(manifest.parent)])
    command.extend(["--", "-Dclippy::disallowed_methods"])
    config = root / "clippy.toml"
    bans = tomllib.loads(config.read_text())["disallowed-methods"] if config.is_file() else []
    methods = [json.dumps(ban["path"]) for ban in bans]
    methods.append('{ path = "eng_assets::Content::read", reason = "pass Content to a brick and '
                   'let entities name items by ID (LLD 10)" }')
    with tempfile.TemporaryDirectory() as folder:
        (Path(folder) / "clippy.toml").write_text(f"disallowed-methods = [{', '.join(methods)}]\n")
        result = subprocess.run(command, env={**os.environ, "CLIPPY_CONF_DIR": folder},
                                capture_output=True, text=True)
    if result.returncode:
        yield result.stderr.strip()


def asking_renderers(root):
    """Entities ask to be drawn. A brick that draws has nothing to say (D069)."""
    workspace = workspace_dependencies(root)
    for manifest in brick_manifests(root):
        systems = tomllib.loads(manifest.read_text()).get("systems", {})
        if reads_content(manifest, workspace):
            reason = "a brick that depends on eng-assets must only read requests (LLD 10)"
        elif any(system.get("phase") == "draw" for system in systems.values()):
            reason = "a brick that draws only reads the requests that entities send (D069)"
        else:
            continue
        for system in systems.values():
            for event in system.get("sends", []):
                yield f"{manifest.relative_to(root)}: do not send {event}; {reason}"


def removed_gates(root):
    """This script and its tests each fail when the other stops running."""
    script, workflow = root / "checks/verify.sh", root / ".github/workflows/guardrails.yml"
    lines = [line.strip() for _, line in script_lines(script)] if script.is_file() else []
    if "python3 checks/consistency.py" not in lines or "set -euo pipefail" not in lines:
        yield "checks/verify.sh: run `python3 checks/consistency.py` on a line of its own"
    for name in ("test_consistency", "test_vision_review"):
        if not any(re.fullmatch(rf"PYTHONPATH=checks python3 -m unittest\b[^|;&]* {name}\b[^|;&]*", line)
                   for line in lines):
            yield f"checks/verify.sh: keep {name} in the unittest line"
    text = "\n".join(line for _, line in script_lines(workflow)) if workflow.is_file() else ""
    if not (re.search(r"^  pull_request:\s*$(?!\n    )", text, re.M)
            and re.search(r"^ +- run: bash checks/verify\.sh\s*$", text, re.M)
            and not re.search(r"^\s*(?:- )?(?:continue-on-error|if):", text, re.M)):
        yield (".github/workflows/guardrails.yml: run `bash checks/verify.sh` on every pull_request, "
               "with no condition and no continue-on-error")


def loose_compile_failures(root):
    """Without its error code an example passes on any mistake, a typo included."""
    for top in (*PRODUCT, "testing-suite"):
        for path in sorted((root / top).glob("**/src/**/*.rs")):
            for number, line in enumerate(path.read_text().splitlines(), 1):
                if re.search(r"```.*\bcompile_fail\b", line) and not re.search(r"\bE\d{4}\b", line):
                    yield f"{path.relative_to(root)}:{number}: name the expected error, as in ```compile_fail,E0277"


def unchecked_compile_failures(root):
    """Only the nightly run in verify.sh compares the error code."""
    listed = selected(root / "checks/verify.sh", r"cargo \+\S*nightly\S* test\b.*--doc\b")
    for path in product_sources(root):
        crate = package(root.joinpath(*path.relative_to(root).parts[:2]))
        if crate not in listed and re.search(r"```.*\bcompile_fail\b", path.read_text()):
            yield f"checks/verify.sh: add -p {crate} to the nightly documentation tests"
            listed.add(crate)


def exempted(text, start, end):
    """The function that an attribute exempts, or None for anything larger."""
    rest = re.sub(r'\A(?:\s|//[^\n]*\n|#\[(?:[^\]"]|"[^"]*")*\])*', "", text[end:])
    if owner := re.match(FUNCTION, rest):
        return owner[1]
    if re.match(r"(?:pub\b|unsafe\s+impl|(?:mod|impl|trait|struct|enum|use|macro_rules!|extern)\b)", rest):
        return None
    # A statement belongs to the function around it, which has not closed yet.
    # rustfmt puts that closing brace at the function's own indentation.
    column = start - (text.rfind("\n", 0, start) + 1)
    for function in reversed(list(re.finditer(rf"^([ \t]*){FUNCTION}[^\n]*", text[:start], re.M))):
        indent = function[1]
        if len(indent) < column:
            closed = function[0].endswith("}") or re.search(rf"^{indent}\}}", text[function.end():start], re.M)
            return None if closed else function[2]
    return None


def silenced_bans(root):
    """A banned call has one home. A second exemption is how it gets a second one."""
    found = {}
    for top in (*PRODUCT, "testing-suite"):
        for path in sorted((root / top).glob("**/*.rs")):
            if "target" in path.relative_to(root).parts:
                continue
            place, text = path.relative_to(root).as_posix(), path.read_text()
            for match in ATTRIBUTE.finditer(text):
                attribute = re.sub(r'"(?:[^"\\]|\\.)*"', "", match[0])
                if not re.search(r"\b(?:allow|expect|warn)\s*\(", attribute):
                    continue
                if group := re.search(r"\bclippy::(all|style|restriction|map_err_ignore)\b", attribute):
                    yield f"{place}: do not silence clippy::{group[1]}; fix the call"
                if "clippy::disallowed_methods" not in attribute:
                    continue
                whole = attribute[1] == "!"
                name = None if whole else exempted(text, match.start(), match.end())
                name = name or "an attribute wider than one function"
                found.setdefault(place, set()).add(name)
                if name not in SANCTIONED.get(place, ()):
                    yield (f"{place}: {name} silences clippy::disallowed_methods; call the function that "
                           "clippy.toml names, or add this one to SANCTIONED in checks/consistency.py")
    for place, names in SANCTIONED.items():
        if (root / place).is_file():
            for name in sorted(names - found.get(place, set())):
                yield f"checks/consistency.py: {name} in {place} no longer needs its place in SANCTIONED"


def unsourced_approvals(root):
    """A chat cannot be opened from the record, so the record keeps the words."""
    log = root / "docs/wiki/decisions.md"
    if log.is_file():
        for record in log.read_text().split("\n## ")[1:]:
            key = record.split("\n", 1)[0].strip()
            source = re.search(r"^- \*\*Source:\*\* (.+(?:\n(?!- \*\*|\n).+)*)", record, re.M)
            said = " ".join(source[1].split()) if source else ""
            claim = re.search(rf"\bBen\b.*{IN_CHAT}", said)
            if claim and not re.search(r'["“][^"“”]+["”]', said) and key not in UNQUOTED_APPROVALS:
                yield f"docs/wiki/decisions.md: {key} says Ben decided in chat; quote his words in Source"
    for folder in ("lld", "plans"):
        for page in sorted((root / "docs" / folder).glob("*.md")):
            for paragraph in re.split(r"\n\s*\n", page.read_text()):
                if re.search(r"\b[Aa]pproved by Ben\b", paragraph) and not re.search(
                        r"decisions\.md#d\d|traceability\.md#\d", paragraph):
                    line = paragraph.strip().splitlines()[0][:80]
                    yield f"{page.relative_to(root)}: link the decision or trace that records the approval: {line!r}"
                # The words follow at once, so a quote about something else does not count.
                flat = " ".join(paragraph.split())
                for claim in re.finditer(rf"\b(approved by Ben {IN_CHAT}|"
                                         rf"Ben (?:approved|accepted|confirmed)\b[^.;|]*?{IN_CHAT})", flat):
                    quoted = re.match(r'(?:,? on [\w ,-]+?)?\s*(?:[(:,—–]|--?)?\s*["“][^"“”]+["”]', flat[claim.end():])
                    traced = claim[1].startswith("Ben") and "traceability.md#" in flat
                    if not (quoted or traced):
                        yield f"{page.relative_to(root)}: quote Ben's words where it says he approved in chat"


def scan(text):
    """The characters that no backslash escapes, each with the quote around it,
    and the text of every $(...) or `...`. Inside these and ${...} counts as quoted."""
    chars, inner, quote, index, opened = [], [], None, 0, []
    while index < len(text):
        ch = text[index]
        if ch == "\\" and quote != "'":
            index += 1
        elif opened and quote is None and ch == opened[-1][0]:
            _, quote, start = opened.pop()
            if start:
                inner.append(text[start:index])
        elif ch == quote:
            quote = None
        elif quote is None and ch in "'\"":
            quote = ch
        else:
            chars.append((index, ch, quote or ('"' if opened else None)))
            if quote != "'" and text[index:index + 2] in ("$(", "${"):
                index += 1
                opened.append((")", quote, index + 1) if text[index] == "(" else ("}", quote, None))
                quote = None
            elif quote != "'" and ch == "`":
                opened.append(("`", quote, index + 1))
                quote = None
            elif opened and quote is None and ch == "(":
                opened.append((")", None, None))
        index += 1
    return chars, inner + [text[start:] for _, _, start in opened if start]


def commands(text):
    """The words of each command, those inside $(...) or `...` included, and
    without redirections, which the command never sees."""
    chars, inner = scan(text)
    words, start, operator, to_file = [], 0, None, False
    for index, ch, quote in [*chars, (len(text), ";", None)]:
        if quote is None and (ch.isspace() or ch in "|;&()<>"):
            word, start = text[start:index], index + 1
            if word:
                # The 2 of 2>log belongs to the redirection too.
                words += [] if to_file or ch in "<>" and word.isdigit() else [word]
                to_file = False
            # &>log sends all output to a file; it does not end the command.
            if ch in "<>" or text.startswith("&>", index):
                operator, to_file = index, True
            elif not ch.isspace() and not (ch in "&|" and operator == index - 1):
                if words:
                    yield words
                words, to_file = [], False
    for part in inner:
        yield from commands(part)


def script_lines(path):
    """The lines of a script as the shell joins them, without comments."""
    joined, start = "", 1
    for number, line in enumerate(path.read_text().splitlines(), 1):
        start = start if joined else number
        comment = next((index for index, ch, quote in scan(line)[0]
                        if ch == "#" and quote is None and (index == 0 or line[index - 1].isspace())), None)
        joined += line[:comment]
        if comment is None and re.search(r"(?<!\\)(?:\\\\)*\\$", line):
            joined = joined[:-1] + " "
            continue
        yield start, joined
        joined = ""
    if joined:
        yield start, joined


def shell_text(root):
    for path in [*sorted((root / "checks").glob("*.sh")), *sorted((root / "tools").glob("**/*.sh")),
                 *sorted((root / ".github/workflows").glob("*.y*ml"))]:
        for number, line in script_lines(path):
            yield f"{path.relative_to(root)}:{number}", line


def calls(script, command):
    """The words that the script really passes to this command, for each call."""
    for _, line in script_lines(script) if script.is_file() else ():
        for words in commands(line):
            # What follows -- goes to another program.
            own = words[:words.index("--")] if "--" in words else words
            if re.match(command, " ".join(own)):
                yield own


def selected(script, command):
    """The packages that the script really passes to this command."""
    return {name for own in calls(script, command) for flag, name in zip(own, own[1:]) if flag == "-p"}


def grep_patterns(words):
    """The patterns of a grep call, and whether they are taken literally."""
    literal, explicit, others, value_of = False, [], [], None
    for place, word in enumerate(words):
        if value_of:
            if value_of == "e":
                explicit.append(word)
            value_of = None
        elif word == "--":
            others += words[place + 1:]
            break
        elif word == "--fixed-strings":
            literal = True
        elif word.startswith("--regexp="):
            explicit.append(word)
        elif word in ("--regexp", "--max-count", "--context", "--after-context", "--before-context"):
            value_of = "e" if word == "--regexp" else "m"
        elif option := re.match(r"-([a-zA-Z]*?)([efmABC])", word):
            # The rest of the word is the option's value, or else the next word is.
            literal |= "F" in option[1]
            attached = word[option.end():]
            value_of = None if attached else option[2]
            if option[2] == "f":
                explicit.append("")
            elif option[2] == "e" and attached:
                explicit.append(attached)
        elif word.startswith("-"):
            literal |= re.match(r"-[a-zA-Z]*F", word) is not None
        else:
            others.append(word)
    return explicit or others[:1], literal


def has_shell_var(word):
    """Whether the shell expands a variable or a command in this word."""
    return any(quote != "'" and (ch == "`" or ch == "$" and re.match(r"[\w{(@*]", word[index + 1:]))
               for index, ch, quote in scan(word)[0])


# What may stand before a command, in a script or in a workflow step.
BEFORE_A_COMMAND = {"if", "then", "elif", "else", "while", "until", "do", "!", "{", "-", "run:"}


def shell_traps(root):
    """A name with a space, a star or a dot must stay one literal name."""
    for place, line in shell_text(root):
        unquoted = re.sub(r""""[^"]*"|'[^']*'""", "", line)
        if re.search(r"\bfor\s+\w+\s+in\s[^;]*[$`]", unquoted):
            yield f"{place}: read the names with `while IFS= read -r`; an unquoted list splits on spaces"
        for words in commands(line):
            first = next((index for index, word in enumerate(words) if word not in BEFORE_A_COMMAND), len(words))
            if re.fullmatch(r"(?:\S*/)?ls", "".join(words[first:first + 1])) and words[first + 1:]:
                yield f"{place}: use `compgen -G` or `[ -e ]`; `ls` fails when only one of its names is missing"
            call = next((index for index, word in enumerate(words) if re.fullmatch(r"(?:\S*/)?grep", word)), None)
            # A message is not a call, even without quotes.
            if call is None or {"echo", "printf"} & set(words[:call]):
                continue
            patterns, literal = grep_patterns(words[call + 1:])
            if not literal and any(has_shell_var(pattern) for pattern in patterns):
                yield f"{place}: use `grep -F` for a name held in a variable; it is not a pattern"


def unmutated_crates(root):
    """The mutation gate finds tests that pass on broken code, where it looks."""
    listed = selected(root / "checks/mutants.sh", r"cargo mutants\b")
    for top in PRODUCT:
        for manifest in sorted((root / top).glob("*/Cargo.toml")):
            if (name := package(manifest.parent)) not in listed:
                yield f"checks/mutants.sh: add -p {name}"


# What would make the mutation gate faster by making it believe more.
TRUSTING = {
    "--in-place": "a run that is stopped leaves its broken line in the source",
    "--baseline": "when the tests fail before any change, every mutant looks caught",
    "--iterate": "it skips what an earlier run caught, so only `checks/mutants.sh --missed` may add it",
}


# `${missed:+--iterate}` is --iterate after `--missed` and no word otherwise. It holds no other word, as a
# variable could.
GATE_FLAGS = {"--no-config", "--in-diff", "--timeout-multiplier", "--jobs", "--output", "-p", "$diff_file",
              "${missed:+--iterate}"}
FEWER = "the gate's words are fixed, since another one can make a run pass that tried fewer mutants"


def trusting_mutation_gate(root):
    """The gate tries every mutant of the diff, in a copy, after the tests pass."""
    script = root / "checks/mutants.sh"

    def refused(words):
        # A word as the shell passes it on: "--in-place" is --in-place.
        flags = [re.sub(r"""["'\\]""", "", word).split("=")[0] for word in words]
        for flag in sorted({flag for flag in flags if flag[:1] in "-$"} - GATE_FLAGS):
            yield f"checks/mutants.sh: remove {flag}; {TRUSTING.get(flag, FEWER)}"

    for own in calls(script, r"cargo mutants\b"):
        if own != ["cargo", "mutants", "--version"]:
            yield from refused(own[2:])


def git(root, *arguments, given=None, fine=(0,)):
    """What git prints. When it refuses the folder, its own message says why."""
    done = subprocess.run(["git", "-C", str(root), *arguments], input=given, capture_output=True, text=True,
                          env={**os.environ, "LC_ALL": "C"})
    if done.returncode not in fine:
        raise SystemExit(f"consistency: git cannot read {root}: {done.stderr.strip()}")
    return [name for name in done.stdout.split("\0") if name]


def markdown_files(root):
    """Every page that git does not ignore, whichever .gitignore says so."""
    if (root / ".git").exists():
        names = git(root, "ls-files", "-z", "--cached", "--others", "--exclude-standard", "*.md")
    else:
        names = [str(path.relative_to(root)) for path in root.rglob("*.md")]
        names = set(names) - ignored(root, names)
    return [path for name in sorted(set(names)) if (path := root / name).is_file()]


def ignored(root, names):
    """Those that git ignores. In a downloaded archive, which has no git, only
    the .gitignore at the root counts."""
    if (root / ".git").exists():
        return set(git(root, "check-ignore", "-z", "--stdin", given="\0".join(names), fine=(0, 1)))
    listed = root / ".gitignore"
    lines = listed.read_text().splitlines() if listed.is_file() else []
    hidden = {line.strip().strip("/").rpartition("/")[2] for line in lines if line.strip() and not line.startswith("#")}
    return {name for name in names if hidden & set(name.split("/"))}


# A fence starts its line, and one that is as long or longer closes it. With
# another backtick on that line it is code inside a sentence.
CODE_BLOCK = re.compile(r"^ {0,3}(`{3,}(?![^\n]*`)|~{3,})[ \t]*([\w-]*)[^\n]*\n.*?(?:^ {0,3}\1[`~]*[ \t]*$|\Z)", re.M | re.S)


def without_code(text, languages=None):
    """A page without its code blocks, or those in these languages, whose links
    nobody can click. The lines keep their numbers."""
    return CODE_BLOCK.sub(lambda block: "\n" * block[0].count("\n") if languages is None or block[2] in languages
                          else block[0], text)


def private_links(root):
    """The documents are published, and outsiders can open only the public copy."""
    local = []
    for path in markdown_files(root):
        page = path.read_text()
        # Readers paste an address from a shell example, so only Markdown is an example of a link.
        lines = zip(without_code(page, {"md", "markdown"}).split("\n"), without_code(page).split("\n"))
        for number, (pasted, line) in enumerate(lines, 1):
            where = f"{path.relative_to(root)}:{number}"
            for repo in OWN_REPO.findall(pasted):
                if repo.lower().removesuffix(".git").rstrip(".") != PUBLIC_REPO:
                    yield (f"{where}: outsiders cannot open {repo}; link the {PUBLIC_REPO} commit that says "
                           "'Synced from' with the PR's number, or keep the text without a link")
            for target in LINK_TARGET.findall(line):
                link = target.partition("#")[0]
                # The slash tells git that it is a folder, even when it is not there.
                folder = Path() if link.startswith("/") else path.relative_to(root).parent
                name = os.path.normpath(folder / link.lstrip("/")) + "/" * link.endswith("/")
                if "://" not in link and not link.startswith("//") and not name.startswith(".."):
                    local.append((where, target, name))
    hidden = ignored(root, [name for _, _, name in local])
    for where, target, name in local:
        if name in hidden:
            yield f"{where}: {target} is gitignored, so a fresh clone does not have it; name it in plain text"


def shared_temporary_files(root):
    """Two mutants' tests run at once, each in its own process and its own copy
    of the tree. The temporary folder is the one place they share."""
    how = ("name the file with std::process::id() where the folder is asked for, as in "
           "temp_dir().join(format!(\"name-{}\", std::process::id())), and do not hold the folder in a variable; "
           "checks/mutants.sh runs the tests of several mutants at once, and two would write the same file")
    names = {}
    for top in (*PRODUCT, "testing-suite"):
        for path in sorted((root / top).rglob("*.rs")):
            where = path.relative_to(root)
            if "target" in where.parts:
                continue
            text = re.sub(r"^[ \t]*//.*$", "", path.read_text(), flags=re.M)

            def place(at):
                return f"{where}:{text.count(chr(10), 0, at) + 1}"

            for call in re.finditer(r"\btemp_dir\(\)", text):
                # The first name joined to the folder, up to its closing bracket.
                joined, depth = re.match(r"\s*\.join\(", text[call.end():]), 1
                end = call.end() + joined.end() if joined else None
                while joined and depth and end < len(text):
                    depth += {"(": 1, ")": -1}.get(text[end], 0)
                    end += 1
                # A comment inside the brackets names nothing.
                argument = re.sub(r"/\*.*?\*/", "", text[call.end():end], flags=re.S) if joined else ""
                if "process::id()" not in argument:
                    yield f"{place(call.start())}: {how}"
                    continue
                name = re.search(r'"((?:[^"\\]|\\.)*)"', argument)
                first = names.setdefault((where.parts[:2], name and name[1]), place(call.start()))
                if name and first != place(call.start()):
                    yield (f"{place(call.start())}: give this temporary file another name than {first} has; tests "
                           "of one crate can run in one process")


RULES = (shared_temporary_files, undocumented_codes, undocumented_settings, undocumented_commands, missing_plan_files,
         built_before_approval, unfit_designs, unreviewed_designs, asking_renderers, entity_content_reads, removed_gates,
         loose_compile_failures, unchecked_compile_failures,
         silenced_bans, unsourced_approvals, shell_traps, unmutated_crates, trusting_mutation_gate,
         private_links)


def main():
    root = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent.parent
    # An empty tree breaks no rule, so a mistyped path would pass.
    if missing := [name for name in ("Cargo.toml", "checks/verify.sh", "docs/lld") if not (root / name).exists()]:
        print(f"consistency: {root} is not a Marrow checkout; it has no {missing[0]}", file=sys.stderr)
        return 2
    errors = [error for rule in RULES for error in rule(root)]
    for error in errors:
        print(f"consistency: {error}", file=sys.stderr)
    return int(bool(errors))


if __name__ == "__main__":
    sys.exit(main())
