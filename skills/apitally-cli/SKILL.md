---
name: apitally-cli
description: >
  Retrieve and investigate API metrics, request logs, application logs, traces, consumers, alerts
  and annotations from Apitally via the CLI, store them in a local DuckDB database, and run SQL queries to
  investigate issues or answer questions. Use when the user mentions Apitally, the Apitally CLI,
  API metrics, request logs, application logs, traces, API consumers, alerts or annotations.
---

# Apitally CLI

The Apitally CLI retrieves data from [Apitally](https://apitally.io) and optionally stores it in a local DuckDB database for investigation with SQL. Four main data sources:

- **Metrics** — pre-aggregated data (request counts, error rates, response time percentiles, Apdex, throughput, CPU and memory usage). Retention: **31 days** for intervals shorter than 30 minutes and for CPU and memory metrics, **13 months** at 30-minute intervals and longer.
- **Request logs** - individual API requests with method, URL, status code, response time, consumer, headers, payloads, custom attributes, exceptions, and trace IDs. Retention: the plan's log retention period (**15 days** by default).
- **Application logs** - log messages the app wrote while handling requests, with level, logger, file and line. Retention: the same as request logs. Availability depends on the SDK configuration.
- **Spans** - individual operations of traces, such as database queries and external calls, with duration, status, attributes, and events. Retention: the same as request logs. Availability depends on ingestion and configuration.

Supporting data: apps and environments, endpoints, consumers and consumer groups, and two kinds of events in time: **annotations** (e.g. releases) and **alerts** (triggered alert rules and failed liveness or health checks).

Run commands with `npx` (no install needed):

```
npx @apitally/cli <command> [--api-key <key>]
```

A team-scoped API key is required to use the CLI. The `auth` command saves an API key to `~/.apitally/auth.json`, which is then used by all subsequent commands unless overridden by the `--api-key` flag. If a command exits with code 3 and the error is about the API key, ask the user to run `npx @apitally/cli auth`, then continue.

List results and SQL queries output NDJSON to stdout by default; `request-details` and `whoami` output one JSON object. With `--db`, fetching commands write to DuckDB instead (`~/.apitally/data.duckdb` by default), enabling queries via `sql`. Commands that use the same database file can't run in parallel; run them one after another.

## Key Concepts

- **App and environment** — An app is a monitored API application, identified by a numeric `app_id`. Each app has one or more environments (e.g. "prod", "dev"). The `env` field on request logs, metrics, spans, annotations and alerts is a string matching the environment name.
- **Consumer** — An API client or user tracked by Apitally, identified within an app by its `identifier`, a string set by the application (e.g. email, username). `name` is a display name (generated from the identifier unless set) and `group` an optional consumer group name. Request logs and metrics carry these as `consumer_identifier`, `consumer_name` and `consumer_group`, for selecting, filtering and grouping.
- **Path vs URL** — `path` is the parameterized route template (e.g. `/users/{user_id}`), good for grouping by endpoint. `url` is the full request URL with actual values and query parameters (e.g. `https://api.example.com/users/123?limit=10`).
- **Expected errors** — Client error status codes can be marked as expected per endpoint (`endpoints.expected_error_status_codes`). They don't count towards `client_errors` and `error_rate`; group or filter metrics by `expected_error` to see them.
- **Application logs** - Log messages the app wrote while handling a request, retrieved across requests through `application-logs` or embedded in `request-details` as the `logs` field. Each log belongs to a request (`request_uuid`) and, if traced, to a span (`trace_id`, `span_id`).
- **Traces and spans** - Spans are OpenTelemetry units of work retrieved through `spans` or embedded in `request-details`. Identity is `(app_id, trace_id, span_id)`; parent links use `parent_span_id` within the same app and trace. Spans can exist without request logs. Multiple requests can share a trace.
- **Annotations and alerts** — Annotations mark a point in time (`timestamp`), for one environment or all (`env` is null). Alerts have `triggered_at` and `resolved_at` (null while ongoing). Use both to explain changes in metrics.

## Command Quick Reference

All commands are run via `npx @apitally/cli <command>`. For full details, see [references/commands.md](references/commands.md). List filters marked `...` can be repeated to match any value.

- `auth [--api-key <key>]` -- configure API key
- `whoami` -- check auth, show team
- `apps [--db [<path>]]` -- list apps with their environments (get app IDs)
- `consumers <app-id> [--id <id>]... [--identifier <id>]... [--name <name>]... [--group <group>]... [--requests-since <dt>] [--limit <n>] [--db [<path>]]` -- list consumers, newest first, with their attributes
- `consumer-groups <app-id> [--name <name>]... [--limit <n>] [--db [<path>]]` -- list consumer groups with their number of consumers
- `endpoints <app-id> [--env <env>]... [--method <methods>]... [--path <pattern>]... [--limit <n>] [--db [<path>]]` -- list endpoints with targets and expected errors
- `annotations <app-id> [--env <env>]... [--since <dt>] [--until <dt>] [--limit <n>] [--db [<path>]]` -- list annotations, newest first
- `alerts <app-id> [--env <env>]... [--alert-rule-id <id>]... [--since <dt>] [--until <dt>] [--limit <n>] [--db [<path>]]` -- list alerts, newest first
- `metrics <app-id> --since <dt> [--until <dt>] --metrics <json> [--interval <interval>] [--group-by <json>] [--filters <json>] [--timezone <tz>] [--sort-by <metric>] [--sort-direction <asc|desc>] [--limit <n>] [--db [<path>]] [--append]` -- fetch aggregated metrics
- `request-logs <app-id> [--since <dt>] [--until <dt>] [--fields <json>] [--filters <json>] [--sort-by <field>] [--sort-direction <asc|desc>] [--sample <n|rate>] [--limit <n>] [--db [<path>]]` -- fetch request logs, newest first (max 1,000,000 rows at once)
- `request-details <app-id> <request-uuid>` -- fetch full details for a single request (headers, payloads, exception, consumer, application logs, and spans) as one JSON object
- `application-logs <app-id> [--since <dt>] [--until <dt>] [--fields <json>] [--filters <json>] [--sort-by timestamp] [--sort-direction <asc|desc>] [--sample <n|rate>] [--limit <n>] [--db [<path>]]` -- fetch application logs across requests, newest first
- `spans <app-id> [--since <dt>] [--until <dt>] [--fields <json>] [--filters <json>] [--sort-by <field>] [--sort-direction <asc|desc>] [--sample <n|rate>] [--limit <n>] [--db [<path>]]` -- fetch individual spans, newest first
- `sql "<query>" [--db <path>]` -- run SQL against local DuckDB
- `reset-db [--db <path>]` -- drop and recreate the CLI's tables in local DuckDB

`--since` is required for `metrics`, `request-logs`, `application-logs` and `spans`. It can be omitted only for `request-logs` and `application-logs` filtered by `request_uuid` and `spans` filtered by `trace_id` (with `eq` or `in`). Metrics with an interval shorter than 30 minutes are limited to the last 31 days. Datetimes without an offset are UTC.

## Investigation Workflow

1. **Identify the app** — run `npx @apitally/cli apps` to list apps and get their IDs. If there is more than one app, and the correct app can't be inferred from the user's messages, ask the user which app they mean. Use the app ID consistently for all commands and SQL `WHERE` conditions throughout the investigation.

2. **Determine the time range** — check if the user specified a time range (e.g. "last 24 hours", "since Monday", a specific date). If not, default to the last 7 days. Use this time range consistently for `--requests-since` / `--since` / `--until` flags and SQL `WHERE` conditions throughout the investigation, except for metrics (see step 5).

3. **Fetch supporting data if needed** — skip unless you need endpoint discovery, consumer attributes or events in time.
   - **Endpoints**: use `endpoints` to discover available method/path combinations for filtering, their target response times and expected error status codes. Use `--method` and/or `--path` to filter (e.g. `--path '*users*'`).

     ```
     npx @apitally/cli endpoints <app-id> [--method <methods>] [--path <pattern>]
     ```

   - **Consumers**: use `consumers` for what request logs and metrics don't carry: custom attributes, and the times of a consumer's first and last request. To limit request logs or metrics to consumers with certain attributes, select their identifiers and filter `consumer_identifier` with the `in` operator.

     ```
     npx @apitally/cli consumers <app-id> [--requests-since "<since>"] --db
     ```

     ```
     npx @apitally/cli sql "SELECT identifier FROM consumers WHERE app_id = <app-id> AND (attributes->>'$.plan') = 'pro'"
     ```

   - **Annotations and alerts**: use them to find releases and incidents in the time range that may explain changes in metrics.

     ```
     npx @apitally/cli annotations <app-id> --since "<since>" --db
     npx @apitally/cli alerts <app-id> --since "<since>" --db
     ```

4. **Fetch data** — choose based on the question. Always read the [command reference](references/commands.md) for available options.
   - **Metrics** — for questions that can be answered with aggregated metrics: traffic volume, error rates, response time trends, throughput, distinct consumers, endpoint comparisons, CPU and memory usage. Use `--group-by` and `--interval` to break down by environment, endpoint, consumer, status code, or time period.

     ```
     npx @apitally/cli metrics <app-id> --since "<since>" \
       --metrics '["requests","error_rate","response_time_p50","response_time_p95"]' \
       --group-by '["method","path"]' --interval P1D --db
     ```

     Group by consumer: `--group-by '["consumer_identifier"]'`
     Filter by consumer group: `--filters '[{"field":"consumer_group","op":"eq","value":"Partners"}]'`
     Top 10 slowest endpoints (no `--interval`): `--metrics response_time_p95,requests --group-by method,path --limit 10`
     Worst Apdex first: `--metrics apdex_score --group-by method,path --sort-direction asc --limit 10`
     CPU and memory: `--metrics cpu_percent_avg,memory_rss_mb_max --group-by env --interval PT1H` (group and filter only by `env`; at most 31 days back)

     Without `--interval`, rows are sorted by the first metric (descending, but ascending for `apdex_score`). Sort options can't be combined with `--interval`.

     With `--db`, each metrics fetch replaces the app's stored metrics. Add `--append` to keep them, e.g. to store CPU by `env` next to requests by endpoint.

   - **Request logs** - for individual requests: errors, exceptions, headers, payloads, or requests to correlate with traces. Narrow fields and filters to avoid unnecessary volume. Refetching replaces whole records in DuckDB, clearing omitted fields; select every field still needed.

     ```
     npx @apitally/cli request-logs <app-id> --since "<since>" \
       --fields '<json-array-of-field-names>' \
       --filters '<json-array-of-filter-objects>' \
       --db
     ```

     Filter by endpoint: `--filters '[{"field":"method","op":"eq","value":"GET"},{"field":"path","op":"eq","value":"/v1/users/{user_id}"}]'`
     Filter by consumer: `--filters '[{"field":"consumer_identifier","op":"eq","value":"user@example.com"}]'`
     Latest 20: `--limit 20`
     Slowest first: `--sort-by response_time_ms --limit 20`

     Results are newest first by default, also with `--limit`. Use `--sort-direction asc` for the oldest first. `--fields` replaces the defaults.

   - **Application logs** - for what the app logged: messages, warnings and errors across requests, or the requests that logged a given message. See the pattern below and the [full field/filter contract](references/commands.md#application-logs).

   - **Spans** - for slow database or external calls, instrumentation scopes, span errors, or events. Use `spans` to discover matching spans, then fetch discovered trace IDs without the discovery filters or sampling to inspect sibling spans. See the trace patterns below and the [full field/filter contract](references/commands.md#spans).

   - **Combine sources** - start broad investigations with metrics, then drill into request logs, application logs or spans. Use `request-details` for the full single-request view, including application logs and the request's spans.

5. **Query DuckDB** using `sql` - the database persists across fetches and sessions. Filter every query by `app_id`. The `metrics` table only holds the app's latest metrics fetch (or fetches with `--append`), so don't filter it by time. Filter the other tables by the investigation scope too: `timestamp` for request logs, application logs and annotations, `triggered_at` for alerts, and exact `trace_id` values or `start_time` bounds for spans. Include relevant environment/endpoint filters. Otherwise, unrelated stored rows can change the answer.

   ```
   npx @apitally/cli sql "SELECT method, path, status_code, COUNT(*) as n FROM request_logs WHERE app_id = <app-id> AND timestamp >= '<since>' AND status_code >= 400 GROUP BY ALL ORDER BY n DESC"
   ```

   Read the [DuckDB schema reference](references/duckdb_tables.md) for available tables, columns and relationships.

6. **Iterate if needed** — refine filters, fetch additional fields (headers, bodies, exceptions), or widen the time range as needed.

## Investigation Patterns

### Error investigation

Fetch request counts grouped by endpoint and status code to find the most frequent errors:

```
npx @apitally/cli metrics <app-id> --since "<since>" \
  --metrics '["requests"]' \
  --group-by '["method","path","status_code"]' \
  --filters '[{"field":"status_code","op":"gte","value":400}]' --db
```

```sql
SELECT method, path, status_code, sum(requests) as requests_sum
FROM metrics
WHERE app_id = <app-id>
GROUP BY method, path, status_code
ORDER BY requests_sum DESC
```

### Identify a failed request and inspect its details

Fetch the most recent failed requests of an endpoint (newest first by default):

```
npx @apitally/cli request-logs <app-id> --since "<since>" \
  --fields '["timestamp","request_uuid","url","status_code","response_body_text","exception_type","exception_message"]' \
  --filters '[{"field":"method","op":"eq","value":"<method>"},{"field":"path","op":"eq","value":"<path>"},{"field":"status_code","op":"gte","value":500}]' \
  --limit 5
```

Then fetch everything about one of them with `request-details`: headers, bodies, exception and stack trace, consumer with attributes, application logs, and the spans of its trace (oldest first):

```
npx @apitally/cli request-details <app-id> <request-uuid>
```

`request-details` has no `--db` option. To analyze the request in SQL, store it with `request-logs` and a `request_uuid` filter (no `--since` needed), its application logs with `application-logs` and the same filter, and its spans with `spans` and a `trace_id` filter.

### Find requests that logged a message

Fetch the application logs containing the message, then only the requests that logged them. A `request_uuid` filter takes at most 1,000 values; split larger sets across several fetches.

```bash
npx @apitally/cli application-logs 1 --since 24h \
  --filters '[{"field":"message","op":"contains","value":"payment declined"}]' --db
npx @apitally/cli sql "SELECT DISTINCT request_uuid FROM application_logs WHERE app_id = 1 AND timestamp >= now() - INTERVAL 1 DAY AND message ILIKE '%payment declined%'"
npx @apitally/cli request-logs 1 \
  --fields 'method,path,status_code,consumer_identifier' \
  --filters '[{"field":"request_uuid","op":"in","value":["6aa45b84-35a3-4fb9-b5ae-30f514babdcd"]}]' --db
```

Join on **both app ID and request UUID**:

```sql
SELECT r.timestamp, r.method, r.path, r.status_code, r.consumer_identifier, a.message
FROM application_logs a
JOIN request_logs r ON r.app_id = a.app_id AND r.request_uuid = a.request_uuid
WHERE a.app_id = 1
  AND a.timestamp >= now() - INTERVAL 1 DAY
  AND a.message ILIKE '%payment declined%'
ORDER BY r.timestamp DESC;
```

### Discover slow spans and retrieve an ordered trace

The examples below use app `1` and a sample trace ID; substitute IDs from your results. Fetch the 20 slowest spans of the last 24 hours (1,000,000 ns = 1 ms):

```bash
npx @apitally/cli spans 1 --since 24h \
  --fields 'name,kind,status,duration_ns' \
  --sort-by duration_ns --limit 20
```

Fetch all available spans for a discovered trace ID in order. Keep only the trace-ID filter, remove sampling and time bounds, add `--sort-direction asc` (the default is newest first), and select the fields needed for the investigation. `--fields` replaces defaults, so this example lists all fields:

```bash
npx @apitally/cli spans 1 --sort-direction asc \
  --filters '[{"field":"trace_id","op":"eq","value":"0123456789abcdef0123456789abcdef"}]' \
  --fields 'trace_id,span_id,parent_span_id,env,name,kind,status,start_time,end_time,duration_ns,attributes,events,scope_name,scope_version' --db
npx @apitally/cli sql "SELECT span_id, parent_span_id, name, kind, status, start_time, duration_ns / 1000000.0 AS duration_ms FROM spans WHERE app_id = 1 AND trace_id = '0123456789abcdef0123456789abcdef' ORDER BY start_time, span_id"
```

Filters select spans, not whole traces. Samples, limits, and time bounds can omit siblings; do not use partial sets as complete-trace statistics. See [JSON examples](references/duckdb_json_functions.md) for querying attributes and events.

### Correlate request logs with spans

Fetch the 20 slowest requests that have a trace ID, then expand their traces using the trace-ID fetch above:

```bash
npx @apitally/cli request-logs 1 --since 24h \
  --fields 'status_code,response_time_ms' \
  --filters '[{"field":"trace_id","op":"is_not_null"}]' \
  --sort-by response_time_ms --limit 20 --db
npx @apitally/cli sql "SELECT request_uuid, trace_id, status_code, response_time_ms FROM request_logs WHERE app_id = 1 AND timestamp >= now() - INTERVAL 1 DAY AND trace_id IS NOT NULL ORDER BY response_time_ms DESC LIMIT 20"
```

Join on **both app and trace IDs**, not request UUID:

```sql
SELECT r.request_uuid, s.span_id, s.name, s.duration_ns / 1000000.0 AS duration_ms
FROM request_logs r
JOIN spans s ON s.app_id = r.app_id AND s.trace_id = r.trace_id
WHERE r.app_id = 1
  AND r.trace_id = '0123456789abcdef0123456789abcdef'
ORDER BY r.request_uuid, s.start_time, s.span_id;
```

This can return many rows per request, and multiple requests can share a trace. Use `EXISTS` or deduplication for request counts.

### Query headers

Headers are stored as `STRUCT(name VARCHAR, value VARCHAR)[]`. Use DuckDB list comprehensions:

```sql
-- Extract a specific header value
SELECT timestamp, method, path,
       [s.value FOR s IN request_headers IF lower(s.name) = 'content-type'][1] as content_type
FROM request_logs
WHERE app_id = <app-id>
  AND timestamp >= '<since>'
  AND request_headers IS NOT NULL
LIMIT 20

-- Filter by header existence
SELECT timestamp, method, path
FROM request_logs
WHERE app_id = <app-id>
  AND timestamp >= '<since>'
  AND len([s FOR s IN request_headers IF lower(s.name) = 'authorization']) > 0
```

### Query JSON fields

Body fields (`request_body_json`, `response_body_json`) are of type `JSON`. Use DuckDB JSON operators and functions. `request_body_text` and `response_body_text` are `VARCHAR` and hold the body as stored, including non-JSON bodies, on which JSON functions fail.

**Note:** Request/response bodies larger than 50 KB are not captured by the SDKs. For these, the JSON columns are `NULL` and the text columns hold `[BODY_TOO_LARGE]`.

```sql
SELECT timestamp, method, path,
       response_body_json->>'$.error' as error_message
FROM request_logs
WHERE app_id = <app-id>
  AND timestamp >= '<since>'
  AND response_body_json IS NOT NULL
  AND (response_body_json->>'$.error') IS NOT NULL
```

`custom_attributes` is a `JSON` object of attributes set on the request through the Apitally SDKs. Quote keys containing dots as a single JSONPath key:

```sql
SELECT custom_attributes->>'$."tenant.id"' AS tenant_id, count(*) AS requests
FROM request_logs
WHERE app_id = <app-id>
  AND timestamp >= '<since>'
GROUP BY tenant_id
ORDER BY requests DESC
```

See [references/duckdb_json_functions.md](references/duckdb_json_functions.md) for more JSON functions and examples.

### Time columns, date truncation and grouping

Most time columns are `TIMESTAMPTZ`. SQL output, date functions, casts like `timestamp::DATE`, and timestamp literals without an offset use the system time zone, while CLI flags read datetimes without an offset as UTC. In SQL, write `'<since>'` with an offset, such as `'2026-01-01T00:00:00Z'`. For UTC boundaries, use `timestamp AT TIME ZONE 'UTC'`:

```sql
SELECT date_trunc('day', timestamp AT TIME ZONE 'UTC') AS day, count(*) AS n
FROM request_logs WHERE app_id = <app-id> AND timestamp >= '<since>'
GROUP BY day ORDER BY day
```

The span columns `start_time` and `end_time` are `TIMESTAMP_NS`: UTC with nanosecond precision, output without an offset. Compare them with UTC timestamps (`start_time >= '2026-01-01 00:00:00'`), or convert them with `timezone('UTC', start_time)` before comparing with `TIMESTAMPTZ` values such as `now()` or `request_logs.timestamp`. `epoch_ns(start_time)` returns the exact nanoseconds.

Metrics intervals begin and end in UTC unless `--timezone` is given.

## Tables From Older Versions

If a command exits with code 4 and reports that a table has a layout from an older version of the CLI, the stored data is still readable with `sql`. Preserve it by writing to a new file with `--db <new-path>`, or obtain user permission to run `reset-db --db <path>` against the same file and refetch. A reset clears all of the CLI's tables, and data older than the retention period can't be fetched again. See [reset-db](references/commands.md#tables-from-older-versions).

## Exit Codes

| Code | Meaning                            |
| ---- | ---------------------------------- |
| 0    | Success                            |
| 1    | Unknown error                      |
| 2    | Usage error (invalid arguments)    |
| 3    | Authentication or permission error |
| 4    | Input error (invalid values)       |
| 5    | API / network error                |

API errors are printed to stderr with the API's message and, for invalid input, the location of each invalid value (e.g. `body.filters.0.op`).

## References

- [Command reference](references/commands.md) -- full flags, fields, filters, and operators
- [DuckDB table schemas](references/duckdb_tables.md) -- column types, relationships, and special types
- [DuckDB JSON functions](references/duckdb_json_functions.md) -- extraction operators, JSONPath, unnesting arrays
