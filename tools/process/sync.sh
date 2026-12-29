#!/usr/bin/env bash
# Vendor the development-process plugins into .process/plugins/ at their
# pinned versions, and copy the first-party process files (PROCESS.md, this
# script) into .process/ so the folder is self-contained and portable.
#
# This script is tracked; everything it writes under .process/ is gitignored.
# Only one sync may run in a checkout at a time.
# Run it in each fresh checkout or worktree:
#
#   bash tools/process/sync.sh
#
# Pins: in tracked mode, .devin/config.json is authoritative (upgrade a plugin
# by bumping its sha there in its own PR, then re-run this script) and is
# recorded in .process/pins.json. In bundled mode — a copied .process/ in
# another project — pins.json is the bundle's own record and is never
# overwritten: entries the receiving project's .devin/config.json names
# override it, entries it does not name are kept, and removing an override
# restores the carried pin. Either way the set actually installed is written
# to .process/vendored.json.
#
# --check: exit 0 only when every pinned plugin's skills are present with no
# extras or leftover staging directories, the vendored set matches the
# effective pins, and — in tracked mode — pins.json matches .devin/config.json
# and the copied process files match tools/process/. Otherwise exit 1 with an
# explanation. Agents must prefer .process/ over a harness plugin cache only
# when this check passes; otherwise re-sync first.
#
# Requires git and python3; network only when the local Devin plugin cache
# does not already hold a pin.

set -euo pipefail

case "${1:-}" in
  "" | --check) ;;
  *) echo "usage: $0 [--check]" >&2; exit 2 ;;
esac

SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
if [ "$(basename "$SCRIPT_DIR")" = ".process" ]; then
  # Bundled mode: the script is running from inside a copied .process/ folder,
  # one level below the receiving project's root.
  BUNDLED=1
  PROCESS_DIR="$SCRIPT_DIR"
  ROOT=$(dirname "$SCRIPT_DIR")
  SYNC_CMD="bash .process/sync.sh"
else
  # Tracked mode: tools/process/sync.sh, two levels below the project root.
  BUNDLED=0
  ROOT=$(cd "$SCRIPT_DIR/../.." && pwd)
  PROCESS_DIR="$ROOT/.process"
  SYNC_CMD="bash tools/process/sync.sh"
fi
PINS_FILE="$PROCESS_DIR/pins.json"
VENDORED_FILE="$PROCESS_DIR/vendored.json"
PLUGINS_DIR="$PROCESS_DIR/plugins"
STAGING_DIR="$PROCESS_DIR/.staging"
LOCK_DIR="$PROCESS_DIR/.lock"
CACHE_ROOT="$HOME/.local/share/devin/cli/plugins_cache/cache"
CONFIG_FILE="$ROOT/.devin/config.json"

if [ "$BUNDLED" = "1" ] && [ -f "$CONFIG_FILE" ] && [ -f "$PINS_FILE" ]; then
  PIN_MODE=merge
elif [ -f "$CONFIG_FILE" ]; then
  PIN_MODE=config
elif [ -f "$PINS_FILE" ]; then
  PIN_MODE=pins
else
  echo "no pin source: neither .devin/config.json nor .process/pins.json exists" >&2
  exit 1
fi

# compute_pins MODE [OUT_JSON]: print the effective pin set as one
# pipe-separated line per plugin (name, url, subdir path or "", sha), sorted
# by name. With OUT_JSON, also write the set as pins-format json there.
# MODE file:<path> canonicalizes an existing pins-format file.
# (Pipe-separated, not tab: read collapses adjacent IFS whitespace, losing
# empty fields.)
compute_pins() {
  python3 - "$1" "$CONFIG_FILE" "$PINS_FILE" "${2:--}" <<'PY'
import json, re, sys

mode, config_path, pins_path, out_path = sys.argv[1:5]
SHA_RE = re.compile(r"^[0-9a-fA-F]{40}$")

def entries(path, kind):
    cfg = json.load(open(path))
    raw = cfg["requiredPlugins"] if kind == "devin" else cfg["plugins"]
    out = {}
    for p in raw:
        # The URL is the fetch address: strip trailing slashes but keep any
        # .git suffix, since some remotes require it. Subdirectory names are
        # literal paths and never normalized — "review" and "review.git" are
        # distinct plugins. Only a whole-repository pin strips .git, before
        # taking the basename, so a remote addressed through its .git
        # directory still gets a name.
        url = (p.get("url") or "https://github.com/" + p["repo"]).rstrip("/")
        subdir = (p.get("path") or "").rstrip("/")
        if subdir:
            name = subdir.split("/")[-1]
        else:
            base = url[:-4] if url.endswith(".git") else url
            name = base.rstrip("/").split("/")[-1]
        if not name:
            sys.exit(f"empty plugin name derived from {url!r} (path {subdir!r}) in {path}")
        if name in (".", "..") or "/" in name or "|" in name:
            sys.exit(f"invalid plugin name {name!r} derived from {url!r} (path {subdir!r}) in {path}")
        if name in out:
            sys.exit(f"duplicate plugin name {name!r} in {path}")
        sha = p.get("sha")
        if not isinstance(sha, str) or not SHA_RE.fullmatch(sha):
            sys.exit(f"invalid sha {sha!r} for plugin {name!r} in {path}: expected 40 hex digits")
        out[name] = {"name": name, "url": url, "path": subdir, "sha": sha}
    return out

if mode.startswith("file:"):
    eff = entries(mode[5:], "pins")
else:
    eff = {}
    if mode in ("config", "merge"):
        eff.update(entries(config_path, "devin"))
    if mode == "pins":
        eff.update(entries(pins_path, "pins"))
    elif mode == "merge":
        # Keep carried pins the receiving project does not override.
        for name, entry in entries(pins_path, "pins").items():
            eff.setdefault(name, entry)

for name in sorted(eff):
    e = eff[name]
    print("|".join([e["name"], e["url"], e["path"], e["sha"]]))

if out_path != "-":
    with open(out_path, "w") as f:
        json.dump({"plugins": [eff[n] for n in sorted(eff)]}, f, indent=2)
        f.write("\n")
PY
}

if [ "${1:-}" = "--check" ]; then
  fail() { echo "$1; run $SYNC_CMD" >&2; exit 1; }
  for f in "$PINS_FILE" "$VENDORED_FILE" "$PROCESS_DIR/PROCESS.md" "$PROCESS_DIR/sync.sh"; do
    [ -f "$f" ] || fail ".process/ is missing or incomplete"
  done
  [ -d "$PLUGINS_DIR" ] || fail ".process/ is missing or incomplete"
  [ ! -e "$LOCK_DIR" ] || fail ".process/.lock present (a sync is running or was interrupted)"
  [ ! -e "$STAGING_DIR" ] || fail ".process/.staging leftover from an interrupted sync"
  current=$(compute_pins "$PIN_MODE")
  vendored=$(compute_pins "file:$VENDORED_FILE")
  [ "$current" = "$vendored" ] || fail ".process/ is stale: the effective pins changed"
  names=$(printf '%s\n' "$current" | cut -d'|' -f1)
  if [ -n "$current" ]; then
    while IFS='|' read -r name _rest; do
      [ -d "$PLUGINS_DIR/$name/skills" ] || fail ".process/plugins/$name has no skills"
    done <<< "$current"
  fi
  while IFS= read -r -d '' d; do
    base=$(basename "$d")
    printf '%s\n' "$names" | grep -qxF -- "$base" || fail ".process/plugins/$base is not in the effective pins"
  done < <(find "$PLUGINS_DIR" -mindepth 1 -maxdepth 1 \( -type d -o -type l \) -print0)
  if [ "$BUNDLED" = "0" ]; then
    recorded_pins=$(compute_pins "file:$PINS_FILE")
    [ "$current" = "$recorded_pins" ] || fail ".process/pins.json is stale: the effective pins changed"
    cmp -s "$SCRIPT_DIR/PROCESS.md" "$PROCESS_DIR/PROCESS.md" || fail ".process/PROCESS.md differs from tools/process/PROCESS.md"
    cmp -s "$SCRIPT_DIR/sync.sh" "$PROCESS_DIR/sync.sh" || fail ".process/sync.sh differs from tools/process/sync.sh"
  fi
  echo ".process/ is present and current"
  exit 0
fi

# Copies are staged outside plugins/ (so no plugin name can collide with the
# staging directory), validated, stripped of top-level foreign instruction
# files, then swapped into place. Only one sync may run in a checkout at a time.
copy_into_place() {
  local src=$1 name=$2
  local dest="$PLUGINS_DIR/$name"
  local staging="$STAGING_DIR/$name"
  rm -rf "$staging"
  mkdir -p "$staging"
  cp -R "$src"/. "$staging"
  if [ ! -d "$staging/skills" ]; then
    rm -rf "$staging"
    echo "plugin $name has no skills/ directory" >&2
    exit 1
  fi
  # Plugin copies must not smuggle in top-level instruction files a harness
  # would auto-load next to this repository's own rules.
  rm -f "$staging/AGENTS.md" "$staging/GEMINI.md" "$staging/CLAUDE.md"
  rm -rf "$dest"
  mv "$staging" "$dest"
  echo "synced $name <- $src"
}

fetch_at_sha() {
  local url=$1 sha=$2 tmp=$3
  git -C "$tmp" init -q
  git -C "$tmp" remote add origin "$url"
  git -C "$tmp" fetch -q --depth 1 origin "$sha"
  git -C "$tmp" checkout -q FETCH_HEAD
}

# A pin is repository + subdirectory + commit, so a cache entry must match all
# three. Devin's cache directory names are the repo and subdir slug (slashes
# as underscores) plus a lowercase hex hash. Matching is literal-string based:
# plugin names are data, never glob or regex patterns. Anything else — an
# unknown naming scheme, or more than one match — prints nothing, and the
# caller fetches rather than copying the wrong plugin at a shared commit.
cache_match() {
  python3 - "$CACHE_ROOT" "$1" "$2" <<'PY'
import os, re, sys
root, slug, sha = sys.argv[1:4]
hits = []
if os.path.isdir(root):
    for base in sorted(os.listdir(root)):
        if not base.startswith(slug + "-"):
            continue
        if not re.fullmatch(r"[0-9a-f]+", base[len(slug) + 1:]):
            continue
        cand = os.path.join(root, base, sha)
        if os.path.isdir(os.path.join(cand, "skills")):
            hits.append(cand)
print(hits[0] if len(hits) == 1 else "")
PY
}

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

mkdir -p "$PROCESS_DIR"

acquire_lock() {
  if mkdir "$LOCK_DIR" 2>/dev/null; then
    printf '%s\n' "$$" > "$LOCK_DIR/pid"
    return 0
  fi
  # Brief pause in case another sync just created .lock and is writing pid.
  if [ ! -f "$LOCK_DIR/pid" ]; then
    sleep 0.1
  fi
  local holder=""
  if [ -f "$LOCK_DIR/pid" ]; then
    holder=$(cat "$LOCK_DIR/pid" 2>/dev/null || true)
  fi
  echo "another sync.sh is running or left $LOCK_DIR behind (pid ${holder:-unknown}); wait for it to finish, or remove $LOCK_DIR if no sync is running" >&2
  exit 1
}

acquire_lock
trap 'rm -rf "$TMP" "$STAGING_DIR" "$LOCK_DIR"' EXIT

mkdir -p "$PLUGINS_DIR"
effective=$(compute_pins "$PIN_MODE")

# Invalidate vendored.json and clear any leftover staging directory before the
# first copy, so a failed or interrupted sync can never pass --check.
rm -f "$VENDORED_FILE"
rm -rf "$STAGING_DIR"

if [ -n "$effective" ]; then
  while IFS='|' read -r name url path sha; do
    slug=$(printf '%s' "$url" | sed -e 's|^https://||' -e 's|\.git/*$||' -e 's|/$||' | tr '/' '_')
    if [ -n "$path" ]; then
      slug="${slug}_$(printf '%s' "$path" | tr '/' '_')"
    fi
    cache_dir=$(cache_match "$slug" "$sha")

    if [ -n "$cache_dir" ]; then
      # The Devin cache already holds exactly this pin (subdir contents included).
      copy_into_place "$cache_dir" "$name"
      continue
    fi

    echo "fetching $name at $sha from $url"
    checkout="$TMP/$name"
    mkdir -p "$checkout"
    fetch_at_sha "$url" "$sha" "$checkout"
    rm -rf "$checkout/.git"
    if [ -n "$path" ]; then
      copy_into_place "$checkout/$path" "$name"
    else
      copy_into_place "$checkout" "$name"
    fi
  done <<< "$effective"
fi

# Plugins that left the effective set leave the folder (including dot-prefixed
# names and symlinks).
names=$(printf '%s\n' "$effective" | cut -d'|' -f1)
while IFS= read -r -d '' d; do
  base=$(basename "$d")
  printf '%s\n' "$names" | grep -qxF -- "$base" || rm -rf "$d"
done < <(find "$PLUGINS_DIR" -mindepth 1 -maxdepth 1 \( -type d -o -type l \) -print0)

# Record the pin sets. pins.json is the bundle's own record: refreshed from
# the config in tracked mode, never overwritten by a receiving project's
# overrides in bundled mode. vendored.json records what this sync installed.
if [ "$BUNDLED" = "0" ] || [ ! -f "$PINS_FILE" ]; then
  compute_pins "$PIN_MODE" "$PINS_FILE" > /dev/null
fi
compute_pins "$PIN_MODE" "$VENDORED_FILE" > /dev/null

# Make the gitignored folder self-contained: copying it into another project
# carries the process document and the means to re-sync. In bundled mode the
# script already is the copy, so there is nothing to copy.
if [ "$PROCESS_DIR" != "$SCRIPT_DIR" ]; then
  cp "$SCRIPT_DIR/PROCESS.md" "$PROCESS_DIR/PROCESS.md"
  cp "$SCRIPT_DIR/sync.sh" "$PROCESS_DIR/sync.sh"
fi

echo "done: plugins in $PLUGINS_DIR"
