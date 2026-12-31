# LLD 14: Brick packaging and library

**Outline.** Needs 02, 12. Ben's choice of library storage remains open.

## Contract and flow

- Define package contents: manifest, native source (Narrow too, if it is ever built), declared dependencies, default assets, sample scene, schemas and tests.
- Stage `eng brick export` outside the source game. Validate paths and run the fixture with only declared inputs. Isolation checks do not sandbox native Rust.
- Define compatibility checks for control signatures and event fields, major version changes and deterministic version selection.
- Specify `search`, `schema` and `add name@version` behavior. Validate conflicts before changing the destination game.

## Proof

Export a fixture and add it to a clean second project. Run it without the original game. Reject an undeclared asset, a breaking schema change without a major bump and an incompatible dependency.
