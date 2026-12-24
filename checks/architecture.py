"""Check resolved normal dependencies, including imports renamed in Cargo.toml."""

import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path


TEST_BRICKS = {f"testing-{name}" for name in
               ("spawner", "weapon", "collision", "screen", "faulty", "checker")}
ALLOWED_LOCAL = {
    "eng-core": set(), "eng-cli": {"eng-core"}, "eng-brick": {"eng-core"},
    "testing-environment": {"eng-core"},
    # Test bricks are real bricks: they link through eng-brick, and connect
    # through the kernel, never through each other.
    **{name: {"eng-core", "eng-brick", "testing-environment"} for name in TEST_BRICKS},
    "testing-suite": {"eng-core", "eng-brick", "testing-environment", *TEST_BRICKS},
}


def violations(metadata):
    packages = {p["id"]: p for p in metadata["packages"]}
    nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
    for root in metadata["workspace_members"]:
        name = packages[root]["name"]
        if name not in ALLOWED_LOCAL:
            yield f"{name}: declare its architecture role before adding a workspace member"
            continue
        for edge in nodes[root]["deps"]:
            if name != "eng-core" and packages[edge["pkg"]]["name"] == "bevy_ecs":
                yield (f"architecture.forbidden_edge: {name} -> bevy_ecs: "
                       "use Marrow's ECS API in eng-core")
        pending = [(root, [name])]
        seen = set()
        while pending:
            current, path = pending.pop()
            if current in seen:
                continue
            seen.add(current)
            for edge in nodes[current]["deps"]:
                if not any(kind["kind"] is None for kind in edge["dep_kinds"]):
                    continue
                dep = packages[edge["pkg"]]
                chain = [*path, dep["name"]]
                if dep["name"] == "bevy":
                    yield f"{' -> '.join(chain)}: use standalone bevy_ecs, not full Bevy"
                elif dep["source"] is None and dep["name"] not in ALLOWED_LOCAL[name]:
                    yield f"{' -> '.join(chain)}: remove the forbidden local dependency (LLD 00)"
                else:
                    pending.append((edge["pkg"], chain))


def adapter_leaks(source):
    """Only the adapter may name bevy_ecs, or an upgrade would reach past it."""
    for path in sorted(source.rglob("*.rs")):
        inside = path.relative_to(source).parts
        if inside[:2] in (("ecs", "adapter.rs"), ("ecs", "adapter")):
            continue
        if "bevy_ecs" in path.read_text():
            yield f"{path}: use bevy_ecs only in src/ecs/adapter; wrap what you need there"


def release_wraps(workspace):
    """A wrapped number would give a release different frames from development."""
    release = workspace.get("profile", {}).get("release", {})
    if release.get("overflow-checks") is not True:
        yield "set overflow-checks = true under [profile.release] in Cargo.toml"


def main():
    host = subprocess.check_output(["rustc", "-vV"], text=True).split("host: ")[1].splitlines()[0]
    target = sys.argv[1] if len(sys.argv) > 1 else host
    graph = json.loads(subprocess.check_output([
        "cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target,
    ]))
    errors = list(violations(graph))
    errors += adapter_leaks(Path("kernel/eng-core/src"))
    root = tomllib.loads(Path("Cargo.toml").read_text())
    errors += release_wraps(root)
    ecs = root["workspace"]["dependencies"]["bevy_ecs"]
    if not re.fullmatch(r"=\d+\.\d+\.\d+", ecs["version"]) or ecs.get("default-features") is not False:
        errors.append("pin workspace bevy_ecs to =X.Y.Z with default features off (LLD 01a)")
    for package in graph["packages"]:
        if package["id"] in graph["workspace_members"]:
            manifest = tomllib.loads(Path(package["manifest_path"]).read_text())
            if package["name"] == "eng-core" and manifest["dependencies"]["bevy_ecs"].get("workspace") is not True:
                errors.append("eng-core: inherit the workspace bevy_ecs pin")
            if manifest.get("lints", {}).get("workspace") is not True:
                errors.append(f"{package['name']}: inherit [lints] workspace = true")
    for error in errors:
        print(f"architecture ({target}): {error}", file=sys.stderr)
    return int(bool(errors))


if __name__ == "__main__":
    sys.exit(main())
