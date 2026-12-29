"""Check resolved normal dependencies, including imports renamed in Cargo.toml."""

import json
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path


TEST_BRICKS = {f"testing-{name}" for name in
               ("spawner", "weapon", "collision", "screen", "faulty", "checker", "keys")}
# Only the GPU layer and renderer bricks may name wgpu (LLD 06); other crates
# reaching it would be drawing outside a renderer.
GPU_CRATES = {"eng-gpu", "testing-renderer"}
# Only the platform layer may name winit (LLD 06); other crates reaching it
# would be owning windows outside the one lifecycle owner.
PLATFORM_CRATES = {"eng-platform"}
ALLOWED_LOCAL = {
    "eng-core": set(), "eng-brick": {"eng-core"}, "eng-scene": {"eng-core"},
    "eng-gpu": set(),
    "eng-platform": {"eng-gpu"},
    "eng-control": {"eng-core", "eng-brick", "eng-scene"},
    "eng-cli": {"eng-control", "eng-core", "eng-brick", "eng-scene"},
    "testing-environment": {"eng-core"},
    # Test bricks are real bricks: they link through eng-brick, and connect
    # through the kernel, never through each other.
    **{name: {"eng-core", "eng-brick", "testing-environment"} for name in TEST_BRICKS},
    # The renderer fixture is the one test brick that receives GPU access.
    "testing-renderer": {"eng-core", "eng-brick", "eng-gpu"},
    "testing-suite": {"eng-core", "eng-brick", "eng-scene", "eng-gpu", "eng-platform",
                      "testing-environment", *TEST_BRICKS, "testing-renderer"},
}
FORBIDDEN_DIRECT = {
    "eng-cli": {"eng-core", "eng-brick", "eng-scene"},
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
            dep_name = packages[edge["pkg"]]["name"]
            if name != "eng-core" and dep_name == "bevy_ecs":
                yield (f"architecture.forbidden_edge: {name} -> bevy_ecs: "
                       "use Marrow's ECS API in eng-core")
            if dep_name in FORBIDDEN_DIRECT.get(name, ()):
                yield (f"architecture.forbidden_edge: {name} -> {dep_name}: "
                       "route eng-cli through eng-control instead of kernel and engine crates directly")
            if (dep_name == "wgpu" or dep_name.startswith("wgpu-")) and name not in GPU_CRATES:
                yield (f"architecture.forbidden_edge: {name} -> {dep_name}: "
                       "only eng-gpu and renderer bricks may name wgpu (LLD 06)")
            if dep_name == "winit" and name not in PLATFORM_CRATES:
                yield (f"architecture.forbidden_edge: {name} -> winit: "
                       "only eng-platform may name winit (LLD 06)")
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


def release_wraps(workspace, cargo_configs=()):
    """A wrapped number would give a release different frames from development."""
    release = workspace.get("profile", {}).get("release", {})
    if release.get("overflow-checks") is not True:
        yield "set overflow-checks = true under [profile.release] in Cargo.toml"

    sources = (("Cargo.toml", workspace), *cargo_configs)
    parents = [(name, profile.get("inherits")) for _, data in sources
               for name, profile in data.get("profile", {}).items()]
    release_profiles = {"release", "bench"}
    while inheriting := {name for name, parent in parents
                         if parent in release_profiles and name not in release_profiles}:
        release_profiles.update(inheriting)

    for source, data in sources:
        for name, profile in data.get("profile", {}).items():
            if name not in release_profiles:
                continue
            section = f"profile.{name}"
            overrides = [
                (section, profile),
                (f"{section}.build-override", profile.get("build-override", {})),
                *((f"{section}.package.{package}", config)
                  for package, config in profile.get("package", {}).items()),
            ]
            for key, config in overrides:
                if config.get("overflow-checks") is False and (source, key) != ("Cargo.toml", "profile.release"):
                    yield f"{source}: [{key}] must not disable release overflow checks"
                if disables_overflow(config.get("rustflags", "")):
                    yield f"{source}: {key}.rustflags must not disable release overflow checks"

        if source != "Cargo.toml":
            flags = [("build.rustflags", data.get("build", {}).get("rustflags", ""))]
            flags.extend((f"target.{target}.rustflags", config.get("rustflags", ""))
                         for target, config in data.get("target", {}).items())
            for key, value in flags:
                if disables_overflow(value):
                    yield f"{source}: {key} must not disable release overflow checks"


def disables_overflow(flags):
    if isinstance(flags, list):
        flags = " ".join(flags)
    return re.search(
        r"(?<!\S)(?:-C\s*|--codegen(?:=|\s+))?overflow[-_]checks=(?:no|off|false|0|n)(?!\S)", flags,
    ) is not None


def cargo_configs(paths, errors):
    def load(path, ancestors, optional=False):
        try:
            resolved = path.resolve()
            if resolved in ancestors:
                errors.append(f"{path}: Cargo config include cycle")
                return
            with path.open("rb") as stream:
                data = tomllib.load(stream)
        except FileNotFoundError:
            if not optional:
                errors.append(f"{path}: included Cargo config not found")
            return
        except (OSError, RuntimeError, ValueError) as error:
            errors.append(f"{path}: cannot read Cargo config: {error}")
            return

        yield path.as_posix(), data
        includes = data.get("include", [])
        if isinstance(includes, str):
            includes = [includes]
        if not isinstance(includes, list):
            errors.append(f"{path}: expected Cargo config include paths")
            return
        for entry in includes:
            if isinstance(entry, str):
                include, optional = entry, False
            elif isinstance(entry, dict):
                include, optional = entry.get("path"), entry.get("optional", False)
            else:
                include, optional = None, False
            if not isinstance(include, str) or not include or not isinstance(optional, bool):
                errors.append(f"{path}: invalid Cargo config include entry: {entry!r}")
                continue
            yield from load(path.parent / include, ancestors | {resolved}, optional)

    for path in paths:
        yield from load(path, set(), optional=True)


def nested_clippy_configs(root):
    """Keep Clippy's disallowed types workspace-wide."""
    for directory, subdirectories, files in os.walk(root):
        subdirectories[:] = sorted(set(subdirectories) - {".git", "target"})
        if (path := Path(directory)) == root:
            continue
        for name in sorted({".clippy.toml", "clippy.toml"}.intersection(files)):
            yield f"{(path / name).as_posix()}: use the workspace root clippy.toml; do not override it"


def main():
    host = subprocess.check_output(["rustc", "-vV"], text=True).split("host: ")[1].splitlines()[0]
    target = sys.argv[1] if len(sys.argv) > 1 else host
    graph = json.loads(subprocess.check_output([
        "cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target,
    ]))
    errors = list(violations(graph))
    errors += adapter_leaks(Path("kernel/eng-core/src"))
    root = tomllib.loads(Path("Cargo.toml").read_text())
    configs = list(cargo_configs((Path(".cargo/config"), Path(".cargo/config.toml")), errors))
    errors += release_wraps(root, configs)
    errors += nested_clippy_configs(Path("."))
    ecs = root["workspace"]["dependencies"]["bevy_ecs"]
    if not re.fullmatch(r"=\d+\.\d+\.\d+", ecs["version"]) or ecs.get("default-features") is not False:
        errors.append("pin workspace bevy_ecs to =X.Y.Z with default features off (LLD 01a)")
    wgpu = root["workspace"]["dependencies"].get("wgpu")
    if (not isinstance(wgpu, dict)
            or not re.fullmatch(r"=\d+\.\d+\.\d+", wgpu.get("version", ""))
            or wgpu.get("default-features") is not False):
        errors.append("pin workspace wgpu to =X.Y.Z with default features off (LLD 06)")
    winit = root["workspace"]["dependencies"].get("winit")
    if (not isinstance(winit, dict)
            or not re.fullmatch(r"=\d+\.\d+\.\d+", winit.get("version", ""))
            or winit.get("default-features") is not False):
        errors.append("pin workspace winit to =X.Y.Z with default features off (LLD 06)")
    for package in graph["packages"]:
        if package["id"] in graph["workspace_members"]:
            manifest = tomllib.loads(Path(package["manifest_path"]).read_text())
            if package["name"] == "eng-core" and manifest["dependencies"]["bevy_ecs"].get("workspace") is not True:
                errors.append("eng-core: inherit the workspace bevy_ecs pin")
            if package["name"] in GPU_CRATES:
                wgpu_dep = manifest.get("dependencies", {}).get("wgpu")
                if not isinstance(wgpu_dep, dict) or wgpu_dep.get("workspace") is not True:
                    errors.append(f"{package['name']}: inherit the workspace wgpu pin")
            if package["name"] in PLATFORM_CRATES:
                winit_dep = manifest.get("dependencies", {}).get("winit")
                if not isinstance(winit_dep, dict) or winit_dep.get("workspace") is not True:
                    errors.append(f"{package['name']}: inherit the workspace winit pin")
            if manifest.get("lints", {}).get("workspace") is not True:
                errors.append(f"{package['name']}: inherit [lints] workspace = true")
    for error in errors:
        print(f"architecture ({target}): {error}", file=sys.stderr)
    return int(bool(errors))


if __name__ == "__main__":
    sys.exit(main())
