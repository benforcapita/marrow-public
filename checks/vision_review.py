"""checks/vision: an independent review of a design, made by TypeSafe's Jev.

    checks/vision key            save your API key, outside the repository
    checks/vision review [07]    review every open design, or one
    checks/vision compare A B    try drafts in any folder and keep nothing
    checks/vision status         say which designs still need a review
    checks/vision calibrate      test the questions on designs with a known answer

Jev answers with the chance that the design breaks a rule. It gets the questions
in vision_questions.toml, and one for each architecture rule in AGENTS.md and
each decision in force. It does not explain, so a flagged one says where to look. checks/consistency.py rejects a design without a current review.
"""

import getpass
import json
import os
import statistics
import sys
import time
import tomllib
import urllib.error
import urllib.request
from pathlib import Path

import consistency


API = "https://api.typesafe.ai/v1"
ATTEMPTS = 5
# Characters of questions in one request; Jev reads 64k tokens, the design included.
ROOM = 100_000


class NoAnswer(Exception):
    pass


def key_file():
    return Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config") / "marrow/typesafe_key"


def saved_key():
    """The environment wins, so that CI can pass a secret."""
    key = os.environ.get("TYPESAFE_API_KEY", "").strip()
    if not key and key_file().is_file():
        key = key_file().read_text().strip()
    if not key:
        raise NoAnswer("no API key; run `checks/vision key` and paste one from https://console.typesafe.ai/keys")
    return key


def call(path, key, body=None):
    request = urllib.request.Request(f"{API}/{path}", body and json.dumps(body).encode(), {
        "Authorization": f"Bearer {key}", "Content-Type": "application/json"})
    for attempt in range(ATTEMPTS):
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                return json.load(response)
        except urllib.error.HTTPError as error:
            if error.code not in (429, 529) or attempt == ATTEMPTS - 1:
                raise NoAnswer(f"TypeSafe answered {error.code} {error.reason}") from error
            time.sleep(2 ** attempt)
        except (OSError, ValueError) as error:
            raise NoAnswer(f"TypeSafe could not be reached or read: {error}") from error


def save_key():
    key = getpass.getpass("TypeSafe API key (nothing shows while you paste): ").strip()
    if not key:
        raise NoAnswer("no key was entered")
    call("models", key)
    path = key_file()
    path.parent.mkdir(parents=True, exist_ok=True)
    path.unlink(missing_ok=True)
    with open(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as file:
        file.write(key)
    print(f"The key works and is saved in {path}")


def questions(root):
    """Every question by name, in the form that Jev takes."""
    asked = tomllib.loads((root / "checks/vision_questions.toml").read_text())
    form = {question["name"]: (question["rule"], question["ask"], {
        "type": "noul", "instructions": question["ask"],
        "criteria": {"true": question["yes"], "false": question["no"]}}) for question in asked["question"]}
    for name, text in consistency.statements(root):
        form[name] = (name, text, {
            "type": "choice",
            "instructions": {"question": "How does the design relate to this rule of the project?", "rule": text},
            "criteria": {"unrelated": "The design does not touch what the rule is about, or does not say enough to tell.",
                         "follows": "The design touches what the rule is about and respects it.",
                         "breaks": "The design explicitly describes something that the rule forbids."}})
    return asked["model"], form


def parts(form):
    part, size = {}, 0
    for name, (_, _, question) in form.items():
        length = len(json.dumps(question))
        if part and size + length > ROOM:
            yield part
            part, size = {}, 0
        part[name], size = question, size + length
    yield part


def chance_of(name, answer):
    chance = answer.get("noul", answer.get("probabilities", {}).get("breaks"))
    if type(chance) not in (int, float) or not 0 <= chance <= 1:
        raise NoAnswer(f"TypeSafe gave no probability for {name}")
    return chance


def ask(root, text):
    """The model that answered, and for each question its rule, words, chance and
    verdict. One answer moves by up to 0.1, so the middle of three counts."""
    model, form = questions(root)
    text, chances = consistency.reviewed_text(text), {name: [] for name in form}
    for part in [part for _ in range(3) for part in parts(form)]:
        answer = call("systemone", saved_key(), {"model": model, "state": text, "questions": part})
        for name in part:
            chances[name].append(chance_of(name, answer.get("answers", {}).get(name, {})))
    compared = {name for name, _ in consistency.statements(root)}
    return answer.get("model", model), {
        name: (rule, words, middle := statistics.median(chances[name]), consistency.verdict(middle, name in compared))
        for name, (rule, words, _) in form.items()}


def show(title, found):
    """Everything that does not clearly fit, the most likely conflict first."""
    count = {result: sum(verdict == result for *_, verdict in found.values())
             for result in ("conflicts", "unsure", "fits")}
    print(f"{title}: " + ", ".join(f"{number} {result}" for result, number in count.items()))
    for rule, words, chance, result in sorted(found.values(), key=lambda item: -item[2]):
        if result != "fits":
            print(f"  {result:<10}{chance:.2f}  {rule}: {words}")
    return count["conflicts"] == 0


def review(root, page):
    before = consistency.fingerprint(root, page)
    model, found = ask(root, page.read_text())
    if consistency.fingerprint(root, page) != before:
        raise NoAnswer(f"{page.relative_to(root)}, a rule or a decision changed while Jev read it; run the review again")
    record = root / "docs/reviews" / f"{page.stem}.json"
    record.parent.mkdir(parents=True, exist_ok=True)
    record.write_text(json.dumps({"fingerprint": before, "model": model, "answers": {
        name: {"rule": rule, "chance": chance, "result": result}
        for name, (rule, _, chance, result) in found.items()}}, indent=2) + "\n")
    return show(f"{page.relative_to(root)} ({model})", found)


def calibrate(root):
    """Each case must be flagged for exactly the vision rules it breaks. A clean
    case must not contradict any statement either."""
    right = True
    own = {question["name"] for question in tomllib.loads((root / "checks/vision_questions.toml").read_text())["question"]}
    for case in tomllib.loads((root / "checks/vision_cases.toml").read_text())["case"]:
        _, found = ask(root, case.get("text") or (root / "checks" / case["file"]).read_text())
        flagged = {rule for name, (rule, _, _, result) in found.items()
                   if result == "conflicts" and (name in own or not case["breaks"])}
        good = flagged == set(case["breaks"])
        right &= good
        show(f"{'ok   ' if good else 'WRONG'} {case['name']}: expected {case['breaks']}, got {sorted(flagged)}", found)
    return right


def status(root):
    stale = {error.split(":")[0] for error in consistency.unreviewed_designs(root)}
    for page in consistency.open_designs(root):
        name = page.relative_to(root).as_posix()
        print(f"{name}: {'needs a review' if name in stale else 'reviewed'}")
    return not stale


def main(arguments, root):
    try:
        match arguments:
            case ["key"]:
                save_key()
                return 0
            case ["status"]:
                return int(not status(root))
            case ["calibrate"]:
                return int(not calibrate(root))
            case ["review"]:
                return int(not all([review(root, page) for page in consistency.open_designs(root)]))
            case ["review", number] if pages := sorted((root / "docs/lld").glob(f"{number}-*.md")):
                return int(not review(root, pages[0]))
            case ["compare", first, *others] if others and all(Path(name).is_file() for name in (first, *others)):
                for name in (first, *others):
                    show(name, ask(root, Path(name).read_text())[1])
                return 0
        print(__doc__, file=sys.stderr)
        return 2
    except NoAnswer as error:
        print(f"vision review: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:], Path(__file__).resolve().parent.parent))
