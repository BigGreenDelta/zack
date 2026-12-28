# Build on Zack

You need Docker and [Rust](https://rustup.rs). On Linux the app also needs `libxkbcommon-dev` and `libwayland-dev`.

```sh
cargo run --release -p zack-app -- --mock           # the app with sample data, no server
docker build -t zack . && ZACK_IMAGE=zack deploy/up.sh   # your own server
scripts/verify-all.sh                               # format, lints and tests, as CI runs them
```

## Where things are

| Crate | |
| --- | --- |
| `zack-proto` | Operations, types and schemas. Start here |
| `zack-core` | Runs every operation in one transaction |
| `zack-memory` | Wiki pages, facts and search |
| `zack-vault` | Encrypted keys and timed access |
| `zack-server` | HTTP, sign-in, MCP and live updates |
| `zack-cli` | The `zack` command |
| `zack-app` | The desktop app, drawn with [Rune](https://github.com/anomalyco/rune) |

## Talk to a server

An operation has the same name everywhere: `zack issue list` in a shell, `issue.list` over HTTP, and `zack_read` with `op: "issue.list"` over MCP. `zack ops` lists all of them, `zack ops --name issue.update` prints the exact fields of one.

MCP runs over stdin with `zack mcp`, or at `https://<your server>/mcp`. It has two tools: `zack_read` changes nothing, so a client can allow it once for good, and `zack_write` does the rest. Tools, instruction and skill are together under 2,000 bytes, and a test keeps them there.

## Pictures

`python3 scripts/media/make.py` draws every picture in the README from the app and its sample data. Run it when a screen changes that the README shows. The browser page in the key picture is the exception, see [Pictures](design/PICTURES.md).

## Deeper

[Architecture](ARCHITECTURE.md) · [API contract](API_CONTRACT.md) · [Connecting clients](CONNECTOR_SPEC.md) · [Design system](../design/DESIGN_SYSTEM.md)
