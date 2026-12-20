# AGENTS.md

## Product Overview

[Apitally](https://apitally.io) is an API monitoring and analytics tool. This is a CLI tool for AI agents and humans. It retrieves data from the Apitally API and optionally stores it in a local DuckDB database for arbitrary SQL queries. List results and SQL use NDJSON; request-details and whoami return one JSON object. Setup/reset status messages go to stderr.

## Repository Structure

```
src/
  main.rs               Entry point, CLI argument parsing (clap), command dispatch
  auth.rs               Authentication config (load/save/resolve) + auth command (device flow via /v1/cli-auth/*)
  whoami.rs             Whoami command (auth check, team info)
  apps.rs               Apps command (fetch, DB write to apps and app_envs)
  consumers.rs          Consumers command (paginated fetch, DB write)
  consumer_groups.rs    Consumer groups command (paginated fetch, DB write)
  endpoints.rs          Endpoints command (paginated fetch, DB write)
  annotations.rs        Annotations command (paginated fetch, DB write)
  alerts.rs             Alerts command (paginated fetch, DB write)
  metrics.rs            Metrics command (Arrow IPC or NDJSON streaming)
  request_logs.rs       Request logs command (Arrow IPC or NDJSON streaming)
  spans.rs              Spans command, alias traces (Arrow IPC or NDJSON streaming)
  request_details.rs    Request details command (single request fetch, JSON passthrough)
  sql.rs                SQL command (query DuckDB, output NDJSON)
  reset_db.rs           Reset DB command (drop and recreate all tables)
  utils.rs              Shared helpers (HTTP requests and errors, pagination, DuckDB table check and staging)
npm/
  cli.js                Thin wrapper that spawns the native binary
  install.js            postinstall script that downloads the correct binary
skills/
  apitally-cli/         Agent skill: guides AI agents through using the CLI to investigate API issues
    SKILL.md            Workflow, command reference, investigation patterns, SQL examples
    references/         Detailed command and table schema references
```

## Tech Stack

- **Language**: Rust (single static binary, no runtime dependencies)
- **CLI parsing**: clap (derive API)
- **HTTP client**: ureq (blocking; response body implements `Read` for streaming)
- **Serialization**: serde + serde_json
- **Error handling**: anyhow
- **Embedded database**: duckdb (statically linked with the ICU and JSON extensions, bundled Arrow via `duckdb::arrow::*`)
- **Distribution**: npm package (`@apitally/cli`); postinstall downloads the native binary

## CLI Subcommands

| Subcommand        | Data source                                             |
| ----------------- | ------------------------------------------------------- |
| `auth`            | `POST /v1/cli-auth/sessions`, `POST /v1/cli-auth/token` |
| `whoami`          | `GET /v2/team`                                          |
| `apps`            | `GET /v2/apps`                                          |
| `consumers`       | `GET /v2/apps/{app_id}/consumers`                       |
| `consumer-groups` | `GET /v2/apps/{app_id}/consumer-groups`                 |
| `endpoints`       | `GET /v2/apps/{app_id}/endpoints`                       |
| `annotations`     | `GET /v2/apps/{app_id}/annotations`                     |
| `alerts`          | `GET /v2/apps/{app_id}/alerts`                          |
| `metrics`         | `POST /v2/apps/{app_id}/metrics`                        |
| `request-logs`    | `POST /v2/apps/{app_id}/request-logs`                   |
| `spans`           | `POST /v2/apps/{app_id}/spans` (hidden alias `traces`)  |
| `request-details` | `GET /v2/apps/{app_id}/request-logs/{request_uuid}`     |
| `sql`             | Local DuckDB                                            |
| `reset-db`        | Local DuckDB                                            |

## Authentication with API

API key is resolved with the following precedence:

1. `--api-key` CLI flag
2. `APITALLY_API_KEY` environment variable
3. `~/.apitally/auth.json` (written by `apitally auth` command)

If no API key is found, the CLI exits with an error prompting the user to run `apitally auth` or provide `--api-key`.

The API base URL follows the same pattern: `--api-base-url` flag > `APITALLY_API_BASE_URL` env var > `auth.json` > default (`https://api.apitally.io`).

## Common Commands

```bash
cargo build              # Build (debug)
cargo build --release    # Build (release, optimized)
cargo run -- <args>      # Run with arguments
cargo test               # Run tests
cargo clippy             # Lint
cargo fmt                # Format code
```

## Building

- CMake is required to compile DuckDB from source with the ICU extension.
- Linux ARM64 builds also require LLD. `.cargo/config.toml` selects it to resolve references between DuckDB's static extension archives.

## Distribution

The CLI is published to npm as `@apitally/cli`. The npm package contains no Rust code — its `postinstall` script (`npm/install.js`) downloads the pre-built binary for the user's platform from the GitHub release. `npm/cli.js` is a thin Node wrapper that spawns the native binary.

### Release workflow (`.github/workflows/release.yaml`)

Triggered by publishing a GitHub release. Two jobs:

1. **build** — builds for 6 targets (linux x64/arm64, macOS x64/arm64, Windows x64/arm64) on native runners, except macOS x64, which is cross-compiled on macOS arm64. Packages as `.tar.gz`/`.zip`, uploads as artifacts.
2. **publish** — attaches artifacts to the GitHub release, then publishes to npm (version derived from the git tag; pre-releases use the `next` dist-tag).

## Architecture Patterns

### Module `run()` functions

Each command module exposes a `pub fn run(...)` that does all the work: resolve auth, call the API, write output. The last parameter is `impl Write` (stdout in production, `Vec<u8>` in tests), except `auth::run`, which writes only to stderr and takes the `auth.json` path instead. Data goes to the writer (stdout), human messages and progress go to stderr.

### Error handling and exit codes

`CliError` in `utils.rs` has three variants with dedicated constructors and exit codes:

| Constructor   | Exit code | When to use                       |
| ------------- | --------- | --------------------------------- |
| `auth_err()`  | 3         | Missing/invalid API key, 401/403  |
| `input_err()` | 4         | Bad user input, 400/404/422       |
| `api_err()`   | 5         | Server errors, transport failures |

Exit code 2 comes from clap (usage errors). `check_response` in `utils.rs` centralizes HTTP status-to-error mapping, and prints the message and validation details of v2 error responses, falling back to the raw body for other responses.

### HTTP conventions

API requests use `api_get`/`api_post` helpers in `utils.rs`. The API key is sent as `Authorization: Bearer <key>`. The device login flow in `auth.rs` uses the unauthenticated `api_post_without_key` and the v1 `cli-auth` routes.

- **Lists** (`consumers`, `consumer-groups`, `endpoints`, `annotations`, `alerts`) use `fetch_pages`, which follows `next_token` with up to 1,000 rows per page and stops at `--limit`. Repeated filter flags become repeated query parameters.
- **Queries** (`metrics`, `request-logs`, `spans`) send one POST with a JSON body and an `Accept` header that selects the stream format: `application/x-ndjson` for stdout, `application/vnd.apache.arrow.stream` for `--db`. They always send explicit `fields`, `metrics` and `group_by`.

### DuckDB tables

Each table has one `TableDefinition` (name, `CREATE TABLE` statement, refetchable flag) in its command module. `ensure_table` runs before every write: it creates a missing table, adds missing columns, recreates a refetchable table (`apps`, `app_envs`, `consumers`, `consumer_groups`, `endpoints`) with any other difference, and fails with an input error for other tables. Don't write `ALTER TABLE` migrations; add the column to the definition. `reset_db.rs` lists all definitions.

Streaming imports stage Arrow batches in a temporary table and replace stored rows only after the whole stream was read. `staging_insert_sql` builds the staging insert from the Arrow schema and fails if the table lacks a column. Span time columns are `TIMESTAMP_NS`: `spans.rs` removes the Arrow timezone from timestamps before registration, as duckdb-rs would otherwise import them as microsecond `TIMESTAMPTZ`.

## Tests

Inline `#[cfg(test)] mod tests` in each source file. Run with `cargo test`.

- **Few, coarse-grained tests**: each command module typically has just two tests — `test_run_ndjson` and `test_run_with_db` — that call the module's `run()` function end-to-end with a mock HTTP server. Not many small unit tests.
- **HTTP mocking**: `mockito` — tests register endpoints with canned responses and assert they were called.
- **Output capture**: `run()` functions accept `impl Write`; tests pass a `Vec<u8>` buffer and assert on the NDJSON output. DB tests query the written rows instead.
- **Shared helpers** in `utils::test_utils`: `temp_db()` (temp dir + DB path), `parse_ndjson()` (deserialize NDJSON from buffer), `query_is()` (request matcher for exact query parameters, including repeated ones, which `mockito::Matcher::UrlEncoded` can't match).
- **CI** (`.github/workflows/tests.yaml`): `cargo fmt --check`, `cargo clippy`, `cargo llvm-cov`.

## Conventions

- Prefer simple, concise code; avoid unnecessary abstractions
- Use `anyhow::Result` for error handling in application code
- Use `duckdb::arrow::*` re-exports for all Arrow type imports (ensures type compatibility with duckdb). The standalone `arrow` and `arrow-ipc` crates in `Cargo.toml` exist solely to enable features (`ipc`, `json`, `chrono-tz` on `arrow`; `lz4` on `arrow-ipc`) that duckdb doesn't activate on its bundled Arrow. Cargo unifies both into a single Arrow instance. When updating `duckdb`, check that its Arrow version still matches and bump the `arrow`/`arrow-ipc` versions in `Cargo.toml` if needed (`cargo tree -p duckdb --depth 1`).
- `duckdb` is a git dependency on a duckdb-rs release tag, because the ICU extension requires the `bundled-cmake` feature, which needs the full DuckDB sources that the crates.io package omits. To update, change the `tag` in `Cargo.toml`.
- Follow existing code patterns and conventions
- Verify work compiles and passes `cargo clippy` before considering a task complete
- Keep user-facing output concise
- Use inline comments sparingly — only to explain non-obvious intent
- When changing CLI commands, flags, output format, or DuckDB schemas, update the agent skill in `skills/apitally-cli/` (including its `references/` docs) to reflect those changes
- Keep `README.md` and `AGENTS.md` up to date with the latest changes
