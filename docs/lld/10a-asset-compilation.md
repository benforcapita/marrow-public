# LLD 10a: Asset compilation

**Draft within [LLD 10](10-assets.md).** How a project becomes one packed file.
No compiler crate, and no binary format for each kind of asset.

## Input and output

The input is a project folder: `game.toml`, `assets.json`, `scenes/`,
`prefabs/` and the start scene. The output is one file that holds the bytes of a
[revision](10-assets.md#loading), and its digest. The loader that development
uses builds it, so a file that loads loose also packs.

A payload is the source file, unchanged. Converting for a target comes only when
a measurement justifies it and a runtime reader exists. Choosing assets for a
target belongs to [step 15](15-build-export.md).

## What goes in

1. `game.toml`, `assets.json`, every `*.scene.json` under `scenes/`, every `*.prefab.json` under `prefabs/`, and the start scene.
2. Every file that `assets.json` names, referred to or not. An entity may compute an ID at run time, so nothing is dropped for being unused.
3. Every buffer and image file that a `.gltf` or `.glb` names, relative to its folder.
4. Every prefab that a scene or a prefab refers to, wherever it is in the project. [LLD 05](05-scenes.md) keeps a prefab inside the project, not inside `prefabs/`.

A file used twice is stored once. Nothing else goes in: no Rust code, recording,
pack or other file of the folder. A missing reference, two paths that differ only
in letter case, a path or a link that leaves the project, and files that are
together larger than 1 GiB stop the build, with the codes of
[LLD 10](10-assets.md#failures). Paths are stored in the one form of
[LLD 10](10-assets.md#project-files).

## Pack layout

| Part | Bytes |
| --- | --- |
| Magic | `MARROWPK` |
| Version | `u32`, little endian, 1 |
| Index length | `u64`, little endian |
| Index | JSON without spaces: `{"files":[{"path":"art/hero.png","offset":0,"length":812,"sha256":"…"}]}` |
| Payloads | The files, one after another, in the order of the index |

Entries are sorted by the bytes of their path. `offset` counts from the first
payload byte. There is no padding, time, host path, user name or compression. The
digest of a revision is the SHA-256 of the whole file, and a loose project gets
the same digest without writing it.

The reader is strict. It refuses another magic or version before it reads the
index. An index longer than 16 MiB, or longer than the rest of the file, is
refused before anything is allocated. Offsets and lengths are added with an
overflow check. Paths that are not ascending and unique, offsets that are not
contiguous, lengths that do not end at the end of the file and a payload that
does not match its `sha256` are refused (`asset.invalid_pack`). Nothing is
unpacked to disk.

A file that nothing uses is refused too, with the same code. The pack reader
cannot know what a scene uses, so this is checked when the
[revision is sealed](10-assets.md#loading): every entry must have been read.

## Writing

The whole revision is loaded and checked first. The pack is then written to a
temporary file beside `--out` and renamed over it. A build that fails leaves the
last good pack as it was.

## Diagnostics

The first mistake is reported, in the order of the
[loading steps](10-assets.md#loading) and then of the paths, with the chain from
the file that started it:

```json
{"code":"asset.missing_file","file":"models/crate.gltf",
 "message":"The mesh \"crate\" needs models/crate.png, which is not there. Chain: assets.json -> models/crate.gltf -> models/crate.png.",
 "hint":"Add the file, or remove the reference."}
```

## Acceptance

1. One fixture packed from two folders with different file times gives the same bytes.
2. The loose and the packed fixture give the same items, digest and pictures.
3. Without a referenced texture, the error names the mesh and the texture.
4. A pack with another version is refused before anything is decoded.
5. A failed build leaves the old pack byte for byte.
6. An index longer than the file, and offsets that overflow, are refused without a crash.
7. A prefab outside `prefabs/` that a scene uses is in the pack.
