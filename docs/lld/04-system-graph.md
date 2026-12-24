# LLD 04: System graph

**Outline.** Needs 02, 03. `eng graph` describes a project without starting it. No editor actions.

## Contract and flow

- Define stable node IDs for modules, bricks, capabilities, kinds of entity, controls and events. Model provision, send, read and subscribe edges. There is no edge from a brick to an entity or to another brick.
- Identify the source of each edge. A declared control does not prove another brick calls it. Show unknown usage rather than inventing connections.
- Combine planned manifests with implementation status and test evidence. Define how missing or stale test results differ from failures.
- Sort one graph model for `graph.json` and live queries; derive escaped HTML and Mermaid from it.

## Proof

Graph the seven planned bricks without binaries. Add a failing fixture result and verify the same status in all outputs. Reordering manifest discovery must not change the graph.
