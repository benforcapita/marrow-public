"""Check that the documents, the shell scripts and the gates match the code.

Every rule here comes from mistakes that reviews kept finding
(docs/rust-guardrails.md lists them). Run on another tree by passing its root:

    python3 checks/consistency.py path/to/checkout
"""

import re
import shlex
import sys
from pathlib import Path


PRODUCT = ("kernel", "engine", "tools")
CODE = re.compile(r'"([a-z][a-z0-9_]*\.[a-z][a-z0-9_]*)"')
# Literals shaped like a code that are file names.
FILE_SUFFIXES = {"toml", "rs", "json", "html", "mmd", "md", "txt", "lock", "sh"}
FLAG = re.compile(r'"(--[a-z][a-z-]*)"')
# Recorded before the rule: the words were not kept, and nobody may invent them.
UNQUOTED_APPROVALS = {"D030", "D031", "D032", "D050", "D054", "D059"}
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
}
ATTRIBUTE = re.compile(r'#!?\[(?:[^\]"]|"(?:[^"\\]|\\.)*")*\]')
FUNCTION = r"(?:pub(?:\([^)]*\))?\s+)?(?:(?:const|async|unsafe)\s+)*fn\s+(\w+)"


def product_sources(root):
    for top in PRODUCT:
        yield from sorted((root / top).glob("*/src/**/*.rs"))


def product_text(path):
    """The shipped part of a source file: no comments and no unit tests."""
    text = re.split(r"^#\[cfg\(test\)\]\s*\nmod ", path.read_text(), maxsplit=1, flags=re.M)[0]
    return re.sub(r"^\s*//.*$", "", text, flags=re.M)


def documents(root):
    """What a user reads. Plans are history, so they document nothing."""
    pages = [root / "README.md", root / "AGENTS.md", root / "docs/rust-guardrails.md",
             *(root / "docs/lld").glob("*.md"), *(root / "docs/wiki").rglob("*.md")]
    return "\n".join(page.read_text() for page in pages if page.is_file())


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
    tops = "kernel|engine|tools|testing-suite|checks|lints|docs"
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


def loose_compile_failures(root):
    """Without its error code an example passes on any mistake, a typo included."""
    for top in (*PRODUCT, "testing-suite"):
        for path in sorted((root / top).glob("**/src/**/*.rs")):
            for number, line in enumerate(path.read_text().splitlines(), 1):
                if re.search(r"```.*\bcompile_fail\b", line) and not re.search(r"\bE\d{4}\b", line):
                    yield f"{path.relative_to(root)}:{number}: name the expected error, as in ```compile_fail,E0277"


def unchecked_compile_failures(root):
    """Only the nightly run in verify.sh compares the error code."""
    script = root / "checks/verify.sh"
    lines = script.read_text().splitlines() if script.is_file() else []
    listed = {name for line in lines if "nightly" in line and "--doc" in line
              for name in re.findall(r"-p ([\w-]+)", line)}
    for path in product_sources(root):
        crate = path.relative_to(root).parts[1]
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


def shell_text(root):
    for path in [*sorted((root / "checks").glob("*.sh")), *sorted((root / "tools").glob("**/*.sh")),
                 *sorted((root / ".github/workflows").glob("*.y*ml"))]:
        for number, line in enumerate(path.read_text().splitlines(), 1):
            if not line.lstrip().startswith("#"):
                yield f"{path.relative_to(root)}:{number}", line


def grep_patterns(call):
    """The patterns of a grep call, and whether they are taken literally."""
    try:
        words = shlex.split(call, posix=False)
    except ValueError:
        words = call.split()
    literal, explicit, others, value_of = False, [], [], None
    for word in words:
        if value_of:
            if value_of == "e":
                explicit.append(word)
            value_of = None
        elif option := re.fullmatch(r"-([a-zA-Z]*?)([efmABC])?(\d*)", word):
            literal |= "F" in option[1]
            value_of = option[2] if not option[3] else None
            if option[2] == "f":
                explicit.append("")
        elif word == "--fixed-strings":
            literal = True
        elif word.startswith("--regexp="):
            explicit.append(word)
        elif word in ("--regexp", "--max-count", "--context", "--after-context", "--before-context"):
            value_of = "e" if word == "--regexp" else "m"
        elif not word.startswith("-"):
            others.append(word)
    return explicit or others[:1], literal


def has_shell_var(word):
    """Whether a shell word contains an unescaped, non-single-quoted $ expansion."""
    quote, index = None, 0
    while index < len(word):
        ch = word[index]
        if quote == "'":
            if ch == "'":
                quote = None
        elif ch == "\\" and index + 1 < len(word):
            index += 2
            continue
        elif quote is None and ch in ("'", '"'):
            quote = ch
        elif quote == '"' and ch == '"':
            quote = None
        elif ch == "$" and index + 1 < len(word) and re.match(r"[\w{(@*]", word[index + 1]):
            return True
        index += 1
    return False


def shell_traps(root):
    """A name with a space, a star or a dot must stay one literal name."""
    for place, line in shell_text(root):
        bare = re.sub(r""""[^"]*"|'[^']*'""", "", line)
        if re.search(r"\bfor\s+\w+\s+in\s[^;]*\$", bare):
            yield f"{place}: read the names with `while IFS= read -r`; an unquoted list splits on spaces"
        for call in re.findall(r"\bgrep\b([^|;&)]*)", line):
            patterns, literal = grep_patterns(call.split("<<<")[0])
            if not literal and any(has_shell_var(pattern) for pattern in patterns):
                yield f"{place}: use `grep -F` for a name held in a variable; it is not a pattern"
        if re.search(r"(?:^\s*|[;|&(!]\s*|\b(?:if|then|do|else|while)\s+)ls\s", line):
            yield f"{place}: use `compgen -G` or `[ -e ]`; `ls` fails when only one of its names is missing"


def unmutated_crates(root):
    """The mutation gate finds tests that pass on broken code, where it looks."""
    script = root / "checks/mutants.sh"
    listed = set(re.findall(r"-p ([\w-]+)", script.read_text())) if script.is_file() else set()
    for top in PRODUCT:
        for manifest in sorted((root / top).glob("*/Cargo.toml")):
            if manifest.parent.name not in listed:
                yield f"checks/mutants.sh: add -p {manifest.parent.name}"


RULES = (undocumented_codes, undocumented_settings, undocumented_commands, missing_plan_files,
         built_before_approval, loose_compile_failures, unchecked_compile_failures,
         silenced_bans, unsourced_approvals, shell_traps, unmutated_crates)


def main():
    root = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent.parent
    errors = [error for rule in RULES for error in rule(root)]
    for error in errors:
        print(f"consistency: {error}", file=sys.stderr)
    return int(bool(errors))


if __name__ == "__main__":
    sys.exit(main())
