"""Check resolved normal dependencies, including imports renamed in Cargo.toml."""

import json
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path


TEST_BRICKS = {f"testing-{name}" for name in
               ("spawner", "weapon", "collision", "screen", "faulty", "checker")}
# Small parsing crates that keep a version range; Cargo.lock pins them. Every
# other dependency is pinned once, in the root Cargo.toml.
RANGED = {"serde", "serde_json", "toml"}
# Only the GPU layer and renderer bricks may name wgpu (LLD 06); other crates
# reaching it would be drawing outside a renderer.
GPU_CRATES = {"eng-gpu", "render-retro", "testing-renderer"}
# Only the platform layer may name winit (LLD 06); other crates reaching it
# would be owning windows outside the one lifecycle owner.
PLATFORM_CRATES = {"eng-platform"}
# The dependencies that must be pinned, the crates that must inherit the pin,
# and where the reason is written. Any other workspace dependency is held to
# the same rule without being listed here.
PINNED = {
    "bevy_ecs": ({"eng-core"}, " (LLD 01a)"),
    "wgpu": (GPU_CRATES, " (LLD 06)"),
    "winit": (PLATFORM_CRATES, " (LLD 06)"),
}
ALLOWED_LOCAL = {
    "eng-core": set(), "eng-brick": {"eng-core"}, "eng-scene": {"eng-core"},
    "eng-assets": set(),
    "eng-gpu": set(),
    "eng-platform": {"eng-gpu"},
    "eng-control": {"eng-core", "eng-brick", "eng-scene", "eng-assets"},
    "eng-cli": {"eng-control", "eng-core", "eng-brick", "eng-scene", "eng-assets"},
    "input": {"eng-core", "eng-brick"},
    "render-retro": {"eng-core", "eng-brick", "eng-gpu", "eng-assets"},
    "testing-environment": {"eng-core"},
    # Test bricks are real bricks: they link through eng-brick, and connect
    # through the kernel, never through each other.
    **{name: {"eng-core", "eng-brick", "testing-environment"} for name in TEST_BRICKS},
    # The renderer fixture is the one test brick that receives GPU access.
    "testing-renderer": {"eng-core", "eng-brick", "eng-gpu"},
    "testing-suite": {"eng-core", "eng-brick", "eng-scene", "eng-assets", "eng-gpu", "eng-platform",
                      "eng-control", "input", "render-retro",
                      "testing-environment", *TEST_BRICKS, "testing-renderer"},
}
FORBIDDEN_DIRECT = {
    "eng-cli": {"eng-core", "eng-brick", "eng-scene", "eng-assets"},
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


def slow_ticks(workspace, cargo_configs=()):
    """An unoptimised tick loop made one test take half of the mutation gate."""
    why = "tests play up to a million ticks, and checks/mutants.sh plays them again for each mutant"
    packages = workspace.get("profile", {}).get("dev", {}).get("package", {})
    for name in ("bevy_ecs", "eng-core"):
        if packages.get(name, {}).get("opt-level") not in (2, 3):
            yield f"set opt-level = 2 under [profile.dev.package.{name}] in Cargo.toml; {why}"
        # The test profile and a Cargo config can undo it.
        for source, data in (("Cargo.toml", {"profile": {"test": workspace.get("profile", {}).get("test", {})}}),
                             *cargo_configs):
            for profile in ("dev", "test"):
                level = data.get("profile", {}).get(profile, {}).get("package", {}).get(name, {}).get("opt-level")
                if level not in (None, 2, 3):
                    yield f"remove opt-level = {level} from [profile.{profile}.package.{name}] in {source}; {why}"
    # Optimised or not, the tests rely on the checks that a development build keeps.
    for source, data in (("Cargo.toml", workspace), *cargo_configs):
        for profile in ("dev", "test"):
            table = data.get("profile", {}).get(profile, {})
            tables = [(f"[profile.{profile}]", table),
                      *((f"[profile.{profile}.package.{name}]", package)
                        for name, package in sorted(table.get("package", {}).items()))]
            for where, settings in tables:
                for key in ("debug-assertions", "overflow-checks"):
                    if settings.get(key) is False:
                        yield (f"remove {key} = false from {where} in {source}; the tests rely on the overflow and "
                               "debug checks of a development build")
    # A compiler flag reaches every crate, whatever the profile says.
    for source, data in cargo_configs:
        flags = [("build.rustflags", data.get("build", {}).get("rustflags", "")),
                 *((f"target.{target}.rustflags", config.get("rustflags", ""))
                   for target, config in data.get("target", {}).items()),
                 *((f"profile.{profile}.rustflags", data.get("profile", {}).get(profile, {}).get("rustflags", ""))
                   for profile in ("dev", "test"))]
        for where, value in flags:
            if re.search(r"opt[-_]level", " ".join(value) if isinstance(value, list) else value):
                yield f"remove opt-level from {where} in {source}; {why}"


def unrun_tests(crate, manifest):
    """A crate may gather its test files into one program, which starts once
    where each file would start alone. Cargo then runs only what it names."""
    if manifest.get("package", {}).get("autotests", True):
        return
    if len(manifest.get("test", [])) > 1:
        yield (f"{crate}/Cargo.toml: keep one [[test]] where autotests is false; a second program can name a file "
               "and never run")
        return
    for key in sorted({key for test in manifest.get("test", []) for key in test} - {"name", "path"}):
        yield (f"{crate}/Cargo.toml: remove `{key}` from [[test]]; keep `name` and `path` only, so that the "
               "gathered program always runs")
    programs = [crate / test.get("path", f"tests/{test.get('name')}.rs") for test in manifest.get("test", [])]
    if any(program.parent != crate / "tests" for program in programs):
        yield (f"{crate}/Cargo.toml: keep the gathered program at tests/{programs[0].name}, where each `mod` line "
               "names a file of tests/")
        return
    named = set()
    for program in programs:
        for number, line in enumerate(program.read_text().splitlines() if program.is_file() else (), 1):
            if module := re.fullmatch(r"\s*mod\s+(\w+)\s*;\s*", line):
                named.add(module[1])
            elif line.strip() and not line.lstrip().startswith("//"):
                yield (f"{program}:{number}: keep only `mod name;` lines and comments here, so that every file "
                       "it names runs")
    where = f"add `mod {{}};` to {programs[0]}" if programs else f"name it in a [[test]] of {crate}/Cargo.toml"
    why = "Cargo runs no test file of this crate that the program does not name"
    for path in sorted((crate / "tests").glob("*.rs")):
        if path not in programs and path.stem not in named:
            yield f"{path}: {where.format(path.stem)}; {why}"
    # Cargo finds a folder with a main.rs by itself, but not here.
    for path in sorted((crate / "tests").glob("*/main.rs")):
        yield (f"{path}: move it to {path.parent}.rs and {where.format(path.parent.name)}; {why}")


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
        if ".git" in files:
            # A worktree inside this checkout is another tree; its own run of this check reads it.
            subdirectories.clear()
            continue
        for name in sorted({".clippy.toml", "clippy.toml"}.intersection(files)):
            yield f"{(path / name).as_posix()}: use the workspace root clippy.toml; do not override it"


def loose_pins(pins):
    """A range, or a default feature, lets an upgrade in without a decision."""
    for name in sorted({*PINNED, *pins}):
        pin = pins.get(name)
        if (not isinstance(pin, dict)
                or not re.fullmatch(r"=\d+\.\d+\.\d+", pin.get("version", ""))
                or pin.get("default-features") is not False
                or "default" in pin.get("features", [])):
            reason = PINNED.get(name, (set(), ""))[1]
            yield f"pin workspace {name} to =X.Y.Z with default features off{reason}"


def unshared_pins(name, manifest, pins):
    """A member's own version, or its features, would bypass the workspace pin."""
    tables = [manifest, *manifest.get("target", {}).values()]
    wanted = {pin for pin, (crates, _) in PINNED.items() if name in crates}
    inherited = {dep for dep, spec in manifest.get("dependencies", {}).items()
                 if isinstance(spec, dict) and spec.get("workspace") is True}
    missing = wanted - inherited
    # The workspace may pin a package under another name.
    known = {*PINNED, *pins} | {pin["package"] for pin in pins.values()
                                if isinstance(pin, dict) and "package" in pin}
    inherits, defaulted = set(), set()
    for table in tables:
        for section in ("dependencies", "dev-dependencies", "build-dependencies"):
            for dep, spec in table.get(section, {}).items():
                real = spec.get("package", dep) if isinstance(spec, dict) else dep
                own = isinstance(spec, str) or not (spec.get("workspace") is True or "path" in spec)
                if isinstance(spec, dict) and spec.get("workspace") and spec.get("default-features"):
                    yield f"{name}: remove default-features = true from {dep}; the workspace pin turns them off"
                if isinstance(spec, dict) and spec.get("workspace"):
                    inherits.add(dep)
                    if "default" in spec.get("features", []):
                        defaulted.add(dep)
                if own and real in known:
                    missing.add(real)
                elif own and real not in RANGED:
                    yield f"{name}: pin {real} in [workspace.dependencies] and inherit it"
    # Cargo turns the default features back on wherever a list names them.
    listed = {part for parts in manifest.get("features", {}).values() for part in parts}
    defaulted |= {dep for dep in inherits if {f"{dep}/default", f"{dep}?/default"} & listed}
    for dep in sorted(defaulted):
        yield f'{name}: remove the feature "default" of {dep}; the workspace pin turns it off'
    for dep in sorted(missing):
        yield f"{name}: inherit the workspace {dep} pin"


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
    errors += slow_ticks(root, configs)
    errors += nested_clippy_configs(Path("."))
    pins = root["workspace"]["dependencies"]
    errors += loose_pins(pins)
    for package in graph["packages"]:
        if package["id"] in graph["workspace_members"]:
            manifest = tomllib.loads(Path(package["manifest_path"]).read_text())
            errors += unshared_pins(package["name"], manifest, pins)
            errors += unrun_tests(Path(os.path.relpath(Path(package["manifest_path"]).parent)), manifest)
            if manifest.get("lints", {}).get("workspace") is not True:
                errors.append(f"{package['name']}: inherit [lints] workspace = true")
    for error in errors:
        print(f"architecture ({target}): {error}", file=sys.stderr)
    return int(bool(errors))


if __name__ == "__main__":
    sys.exit(main())
