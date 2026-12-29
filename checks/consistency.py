"""Check that the documents, the shell scripts and the gates match the code.

Every rule here comes from mistakes that reviews kept finding
(docs/rust-guardrails.md lists them). Run on another tree by passing its root:

    python3 checks/consistency.py path/to/checkout
"""

import re
import sys
import tomllib
from pathlib import Path


PRODUCT = ("kernel", "engine", "tools", "bricks")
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
    and the text of every $(...). Inside $(...) and ${...} counts as quoted."""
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
            elif opened and quote is None and ch == "(":
                opened.append((")", None, None))
        index += 1
    return chars, inner + [text[start:] for _, _, start in opened if start]


def commands(text):
    """The words of each command, those inside $(...) included."""
    chars, inner = scan(text)
    words, start = [], 0
    for index, ch, quote in [*chars, (len(text), ";", None)]:
        if quote is None and (ch.isspace() or ch in "|;&()" or text.startswith("<<<", index)):
            words += [text[start:index]] if index > start else []
            start = index + 1
            if words and not ch.isspace():
                yield words
                words = []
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


def selected(script, command):
    """The packages that the script really passes to this command."""
    names = set()
    for _, line in script_lines(script) if script.is_file() else ():
        for words in commands(line):
            # What follows -- goes to another program.
            own = words[:words.index("--")] if "--" in words else words
            if re.match(command, " ".join(own)):
                names |= {name for flag, name in zip(own, own[1:]) if flag == "-p"}
    return names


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
    return any(ch == "$" and quote != "'" and re.match(r"[\w{(@*]", word[index + 1:])
               for index, ch, quote in scan(word)[0])


def shell_traps(root):
    """A name with a space, a star or a dot must stay one literal name."""
    for place, line in shell_text(root):
        unquoted = re.sub(r""""[^"]*"|'[^']*'""", "", line)
        if re.search(r"\bfor\s+\w+\s+in\s[^;]*\$", unquoted):
            yield f"{place}: read the names with `while IFS= read -r`; an unquoted list splits on spaces"
        for words in commands(line):
            # A message is not a call, even without quotes.
            if "grep" not in words or {"echo", "printf"} & set(words[:words.index("grep")]):
                continue
            patterns, literal = grep_patterns(words[words.index("grep") + 1:])
            if not literal and any(has_shell_var(pattern) for pattern in patterns):
                yield f"{place}: use `grep -F` for a name held in a variable; it is not a pattern"
        if re.search(r"(?:^\s*|[;|&(!]\s*|\b(?:if|then|do|else|while)\s+)ls\s", line):
            yield f"{place}: use `compgen -G` or `[ -e ]`; `ls` fails when only one of its names is missing"


def unmutated_crates(root):
    """The mutation gate finds tests that pass on broken code, where it looks."""
    listed = selected(root / "checks/mutants.sh", r"cargo mutants\b")
    for top in PRODUCT:
        for manifest in sorted((root / top).glob("*/Cargo.toml")):
            if (name := package(manifest.parent)) not in listed:
                yield f"checks/mutants.sh: add -p {name}"


RULES = (undocumented_codes, undocumented_settings, undocumented_commands, missing_plan_files,
         built_before_approval, loose_compile_failures, unchecked_compile_failures,
         silenced_bans, unsourced_approvals, shell_traps, unmutated_crates)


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
