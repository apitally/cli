# Apitally CLI

[![Tests](https://github.com/apitally/cli/actions/workflows/tests.yaml/badge.svg?event=push)](https://github.com/apitally/cli/actions)
[![Codecov](https://codecov.io/gh/apitally/cli/graph/badge.svg?token=O3VWKH6DH9)](https://codecov.io/gh/apitally/cli)
[![Release](https://img.shields.io/github/v/release/apitally/cli?color=informational)](https://github.com/apitally/cli/releases/latest)
[![npm](https://img.shields.io/npm/v/@apitally/cli?logo=npm&color=%23cb0000)](https://www.npmjs.com/package/@apitally/cli)

A command-line interface for Apitally, built for agents and humans.

Apitally is a simple API monitoring and analytics tool that makes it easy to understand API usage, monitor performance, and troubleshoot issues.

Learn more about Apitally on our 🌎 [website](https://apitally.io) or check out
the 📚 [documentation](https://docs.apitally.io).

## Highlights

- Retrieve API metrics and request logs, including headers and payloads
- Discover trace spans by duration, status, attributes, and events
- Drill into individual requests with application logs and associated spans
- List consumers, endpoints, annotations, and alerts to put metrics in context
- Load data into a local [DuckDB](https://github.com/duckdb/duckdb) database and analyze it with arbitrary SQL queries
- Single Rust binary with bundled DuckDB, no runtime dependencies
- Includes an [agent skill](skills/apitally-cli/), so agents know how to use the CLI effectively out of the box

## Installation

### For agents

Install the `apitally-cli` skill using the [skills CLI](https://github.com/vercel-labs/skills):

```bash
npx skills add apitally/cli
```

### For humans

The CLI can be used with `npx`, no installation required:

```shell
npx @apitally/cli <command>
```

If you wish to use the `apitally` binary directly, install it with the standalone installer script:

```shell
# On macOS and Linux
curl -fsSL https://apitally.io/cli/install.sh | sh
```

```shell
# On Windows
powershell -ExecutionPolicy Bypass -c "irm https://apitally.io/cli/install.ps1 | iex"
```

You can also download the binary for your platform from the [latest release](https://github.com/apitally/cli/releases/latest) on GitHub.

## Authentication

Run the `auth` command to authenticate the CLI:

```bash
npx @apitally/cli auth
```

This opens the Apitally dashboard in your browser, where you confirm the code shown in the terminal, select a team and choose the API key's scope. Once you approve the login, the CLI fetches a newly created API key and saves it to `~/.apitally/auth.json`.

If you already have an API key, you can provide it directly:

```bash
npx @apitally/cli auth --api-key "your-api-key"
```

You can also set the API key via the `APITALLY_API_KEY` environment variable or pass the `--api-key` flag to any command.

## Commands

| Command           | Description                                     |
| ----------------- | ----------------------------------------------- |
| `auth`            | Configure API key                               |
| `whoami`          | Check authentication and show team info         |
| `apps`            | List all apps in your team, with environments   |
| `consumers`       | List consumers for an app                       |
| `consumer-groups` | List consumer groups for an app                 |
| `endpoints`       | List endpoints for an app                       |
| `annotations`     | List annotations (e.g. releases) for an app     |
| `alerts`          | List alerts for an app                          |
| `metrics`         | Fetch aggregated metrics for an app             |
| `request-logs`    | Fetch request log data for an app               |
| `request-details` | Fetch full details for a specific request       |
| `spans`           | Fetch trace spans for an app                    |
| `sql`             | Run SQL queries against a local DuckDB database |
| `reset-db`        | Drop and recreate all tables in local DuckDB    |

List results and SQL queries output NDJSON to stdout. Use the `--db` flag on data-fetching commands to write to a local DuckDB database instead, then query it with `sql`. The database defaults to `~/.apitally/data.duckdb` if no other path is specified.

For detailed usage, run `npx @apitally/cli <command> --help`.

For a full command reference, see [skills/apitally-cli/references/commands.md](skills/apitally-cli/references/commands.md).

For DuckDB table schemas, see [skills/apitally-cli/references/duckdb_tables.md](skills/apitally-cli/references/duckdb_tables.md).

## Upgrading from earlier versions

The CLI now uses version 2 of the Apitally API. Changes to be aware of:

- **Order and limits:** `request-logs` and `spans` return the newest rows first. `--limit` without sort options now returns the newest rows instead of the oldest. Use `--sort-direction asc` for the previous order, such as to read a trace from start to end.
- **Time zones:** `metrics` intervals begin and end in UTC unless `--timezone` is given, instead of the system time zone. Timestamps without an offset are always read as UTC.
- **Spans:** `traces` is now `spans`; `traces` still works as an alias. The span fields `start_time_ns` and `end_time_ns` are now `start_time` and `end_time`: ISO 8601 timestamps with nanoseconds in output and filters, and `TIMESTAMP_NS` columns (UTC) in DuckDB.
- **Apps, environments and endpoints:** apps no longer have `client_id` and gain `target_response_time_ms`. Environments are identified by name, without numeric IDs, and `last_sync_at` is now `last_seen_at`. Endpoints are identified by method and path, without IDs, and gain their summary, description, exclusion, target response time and expected error status codes.
- **Request details:** `request-details` outputs the API's response as is, including the consumer as an object, `request_body` and `response_body` as text, and the spans of the trace. It no longer has a `--db` option, and the `application_logs` table is no longer written. Use `request-logs` with a `request_uuid` filter and `spans` with a `trace_id` filter to store a request and its spans.
- **New commands:** `consumer-groups`, `annotations` and `alerts`, and new list filters and `--limit` on `consumers` and `endpoints`. `metrics` gains sorting, `--limit`, `expected_error`, Apdex counts, request and response size averages, and CPU and memory metrics.

Existing databases are updated automatically where possible: missing columns are added, and the `apps`, `app_envs`, `consumers`, `consumer_groups` and `endpoints` tables are recreated, as the next fetch restores their data. Commands that write to a table holding history with an older layout, such as `spans`, stop with an error. The old data stays readable with `sql`. To continue, either write to a new database file with `--db <new-path>`, which keeps the old file as it is, or reset the database and fetch the data again:

```bash
npx @apitally/cli reset-db --db <path>
```

A reset clears **all tables**, and data older than the retention period can no longer be fetched.

## Exit codes

| Code | Meaning                                                 |
| ---- | ------------------------------------------------------- |
| 0    | Success                                                 |
| 1    | General / unknown error                                 |
| 2    | Usage error (invalid arguments, missing required flags) |
| 3    | Authentication error (missing or invalid API key)       |
| 4    | Input error (invalid argument values)                   |
| 5    | API / network error                                     |

## Getting help

If you need help please
[create a new discussion](https://github.com/orgs/apitally/discussions/categories/q-a)
on GitHub or email us at [support@apitally.io](mailto:support@apitally.io). We'll get back to you as soon as possible.
