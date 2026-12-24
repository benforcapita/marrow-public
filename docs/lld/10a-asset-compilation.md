# LLD 10a: Asset compilation

**Draft within [LLD 10](10-assets.md).** Prepare data for export without
requiring a new compiler crate or custom binary format for every asset.

## Input and output

The build supplies declared asset roots, scene and prefab references, target
and import settings. The output is a sorted set of logical IDs, payloads,
format versions and dependencies for the LLD 10 packer. Keep IDs identical
to development handles; do not serialize host paths or GPU handles.

## Processing

1. Resolve declared roots and transitive references. Include explicitly declared
   runtime lookups even when no scene refers to them. Reject unresolved IDs,
   duplicate normalized paths and references outside declared roots.
2. Validate each payload using the same format rules as development. Start
   with validated source bytes. Add a target conversion only when a measurement
   justifies it and a matching runtime reader exists.
3. Emit entries in stable ID order. Keep timestamps and machine-specific paths
   out of the index. Report the source asset and referring chain on failure.
4. Hand the complete set to the packer only after validation succeeds. A
   failed build must leave the last good output untouched.

## Acceptance

Pack the same fixture from two directories and compare indexes and payloads.
Load a scene through loose and packed sources and compare resolved assets and
captures. Remove a referenced texture and verify the diagnostic identifies
both the mesh and texture. Reject unsupported format versions before decoding.
