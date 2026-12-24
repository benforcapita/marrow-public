# LLD 03: Control API and CLI

**Outline.** Needs 01, 02. `eng-control` owns commands; `eng-cli`, JSON-RPC and MCP translate requests, not behavior.

## Contract and flow

- Define each command's input schema, result, effect, valid session states and error mapping. Distinguish project operations from calls requiring a running world.
- Cover `new`, brick scaffolding and listing, `check`, `schema`, `run`, `inspect`, `ctl` and `serve`. Later features register their own commands here.
- Trace a live edit from validation through the control bus to a tick boundary. Specify ordering against step, pause and inspection, including what happens when a client disconnects.
- Keep machine-readable results separate from diagnostics. Map one engine error to CLI exit status, JSON-RPC error and MCP result.

## Proof

Discover a fixture control, invoke it and inspect its result through each adapter. Invalid parameters must produce the same code and hint without changing the world.
