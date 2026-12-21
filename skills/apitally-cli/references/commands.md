# Command Reference

All commands except `sql` and `reset-db` accept `--api-key <key>` for authentication. API key resolution order: `--api-key` flag > `APITALLY_API_KEY` env var > `~/.apitally/auth.json`.

Commands that accept a `--db` flag use `~/.apitally/data.duckdb` as the default database path if no other path is specified. If the database file doesn't exist, it will be created (except for the `sql` command). See [DuckDB tables](duckdb_tables.md) for table schemas and how refetched data replaces stored rows.

Datetime flags (e.g. `--since`, `--until`, `--requests-since`) accept ISO 8601 timestamps, compact relative durations (e.g. `30m`, `24h`, `7d`, `2w`), or ISO 8601 durations with a single component (e.g. `P1M`, `P14D`, `PT30M`; a month is 30 days). The API counts durations back from the time it receives the request. Timestamps without an offset are UTC.

## List commands

`consumers`, `consumer-groups`, `endpoints`, `annotations` and `alerts` fetch every page of the list, 1,000 rows per request, unless `--limit` sets the maximum number of rows. The order is fixed: consumers, annotations and alerts are newest first, consumer groups are ordered by name, and endpoints by path, then method.

Their filter flags can be repeated to match any of the values, such as `--env prod --env staging`. Text filters on names, identifiers and paths are case-insensitive, and `*` is a wildcard for any characters, such as `--path '/v1/users*'`. Only `--method` also accepts a comma-separated list and trims whitespace around each method (`--method 'GET, POST'`).

## Filters

`metrics`, `request-logs`, `application-logs` and `spans` take `--filters` as a JSON array of filter objects with `field`, `op` and `value` keys, combined with AND. Operators by field type:

- **string**: `eq`, `neq`, `in`, `not_in`, `like`, `not_like`, `ilike`, `not_ilike`, `contains`, `not_contains`
- **int**: `eq`, `neq`, `gt`, `gte`, `lt`, `lte`, `in`, `not_in`
- **datetime**: `eq`, `neq`, `gt`, `gte`, `lt`, `lte` (ISO 8601 value; without an offset, UTC)
- **ID, enum, boolean**: `eq`, `neq`, `in`, `not_in`
- **nullable** fields also accept `is_null`, `is_not_null`
- **headers**: require `key`; string operators, plus `exists`, `not_exists`
- **attributes, events, JSON bodies**: require `key`; operators follow the type of the filter value (string, number or boolean), plus `exists`, `not_exists`, `is_null`, `is_not_null`

`in`/`not_in` take an array. Omit `value` for `exists`, `not_exists`, `is_null`, `is_not_null`. `like`/`ilike` use `%` and `_` wildcards; `contains` is case-insensitive.

**Negated operators:** `neq`, `not_in`, `not_like`, `not_ilike` and `not_contains` match every row the positive operator doesn't, including rows where the field or key is missing or null. Add `is_not_null` on the same field, or `exists` on the same key, to exclude those rows:

```json
[{"field":"consumer_identifier","op":"neq","value":"bob@example.com"},{"field":"consumer_identifier","op":"is_not_null"}]
```

**Keys with several values:** a key can select several values (a repeated header, a JSONPath with `[*]`, several events of a span). A filter matches if any value matches, and a negated filter matches if none does. Separate `events` filters may match different events.

**Value types under a key:** for attributes, events and JSON bodies, `eq`, `neq`, `in` and `not_in` also compare values as text, so `"42"` matches `42` and `"true"` matches `true`. Range and pattern operators only match values of the same JSON type as the filter value. `is_null` matches a key holding JSON `null`; use `not_exists` for a missing key.

**Limits:** 20 filters per request, 1,000 values per `in`/`not_in` list, and 1,000 characters per string value or key.

## `auth`

```
npx @apitally/cli auth [--api-key <key>]
```

Opens a browser-based auth flow where the user logs in to the Apitally dashboard, confirms the code shown in the terminal, and picks a team and a scope (read-only or read & write). The CLI then fetches the newly created API key. The key is saved to `~/.apitally/auth.json` and used by all subsequent commands unless overridden by the `--api-key` flag.

If `--api-key` is provided, the key is saved directly without opening the browser.

## `whoami`

```
npx @apitally/cli whoami
```

Check authentication and show the team name. Outputs JSON to stdout. Exits with code 3 if not authenticated.

Example output:

<!-- prettier-ignore -->
```json
{"team":{"id":1,"name":"My Team"}}
```

## `apps`

```
npx @apitally/cli apps [--db [<path>]]
```

List all apps in the team, ordered by name, with their environments. Use this to get app IDs for other commands. Outputs NDJSON to stdout by default.

- `--db`: Write to the `apps` and `app_envs` tables in DuckDB instead of outputting NDJSON to stdout

`target_response_time_ms` is the app's target response time, used for Apdex scores of endpoints without their own target. An environment's `last_seen_at` is the time the app last sent data from it, or null.

Example NDJSON output (without `--db`):

```json
{"id":1,"name":"Example API","framework":"FastAPI","created_at":"2026-01-01T00:00:00Z","target_response_time_ms":500,"envs":[{"name":"prod","created_at":"2026-01-01T00:00:00Z","last_seen_at":"2026-01-02T08:59:44Z"},{"name":"dev","created_at":"2026-01-01T00:00:00Z","last_seen_at":null}]}
```

## `consumers`

```
npx @apitally/cli consumers <app-id> [--id <id>]... [--identifier <identifier>]... \
  [--name <name>]... [--group <group>]... [--requests-since <datetime>] \
  [--limit <n>] [--db [<path>]]
```

List consumers of an app, newest first, including their attributes. Outputs NDJSON to stdout by default.

- `--id`: Only consumers with this ID
- `--identifier`: Only consumers with this identifier (case-insensitive, `*` wildcard)
- `--name`: Only consumers with this name (case-insensitive, `*` wildcard)
- `--group`: Only consumers in the consumer group with this name (case-insensitive, `*` wildcard)
- `--requests-since`: Only consumers who made a request since this datetime (ISO 8601 or relative duration, e.g. 24h, 7d)
- `--limit`: Maximum number of consumers (default: all)
- `--db`: Write to the `consumers` table in DuckDB instead of outputting NDJSON to stdout

`group` is the name of the consumer's group, or null. `last_request_at` is null for consumers without requests in the last 13 months.

Example NDJSON output (without `--db`):

```json
{"id":2,"identifier":"alice@example.com","name":"Alice","group":null,"attributes":{},"created_at":"2026-01-02T00:00:00Z","last_request_at":"2026-01-02T02:00:00Z"}
{"id":1,"identifier":"bob@example.com","name":"Bob","group":"Admins","attributes":{"plan":"pro"},"created_at":"2026-01-01T00:00:00Z","last_request_at":"2026-01-01T01:00:00Z"}
```

## `consumer-groups`

```
npx @apitally/cli consumer-groups <app-id> [--name <name>]... [--limit <n>] [--db [<path>]]
```

List consumer groups of an app, ordered by name. Groups without consumers are left out. Outputs NDJSON to stdout by default.

- `--name`: Only consumer groups with this name (case-insensitive, `*` wildcard)
- `--limit`: Maximum number of consumer groups (default: all)
- `--db`: Write to the `consumer_groups` table in DuckDB instead of outputting NDJSON to stdout

`consumers` is the number of consumers in the group.

Example NDJSON output (without `--db`):

```json
{"id":31,"name":"Enterprise","consumers":12}
{"id":30,"name":"Pro","consumers":96}
```

## `endpoints`

```
npx @apitally/cli endpoints <app-id> [--env <env>]... [--method <methods>]... \
  [--path <pattern>]... [--limit <n>] [--db [<path>]]
```

List the endpoints of an app, ordered by path, then method. Use this to see which endpoints exist for an app. Outputs NDJSON to stdout by default.

- `--env`: Only endpoints that exist in this environment
- `--method`: Only endpoints with this HTTP method; repeat or comma-separate (e.g. `GET,POST`)
- `--path`: Only endpoints with this path (case-insensitive, `*` wildcard, e.g. `/v1/*`)
- `--limit`: Maximum number of endpoints (default: all)
- `--db`: Write to the `endpoints` table in DuckDB instead of outputting NDJSON to stdout

`summary` and `description` come from the endpoint's definition in the app's code, or are null. Requests to `excluded` endpoints are left out of metrics and request logs. `target_response_time_ms` is null if the endpoint uses the app's target. `expected_error_status_codes` lists client error status codes marked as expected, which don't count towards error rates.

Example NDJSON output (without `--db`):

```json
{"method":"GET","path":"/books/{book_id}","summary":"Get a book","description":"Returns the book with its authors.","excluded":false,"target_response_time_ms":null,"expected_error_status_codes":[404]}
{"method":"POST","path":"/orders","summary":"Create an order","description":null,"excluded":false,"target_response_time_ms":800,"expected_error_status_codes":[]}
```

## `annotations`

```
npx @apitally/cli annotations <app-id> [--env <env>]... [--since <datetime>] \
  [--until <datetime>] [--limit <n>] [--db [<path>]]
```

List annotations of an app, newest first. Annotations mark events such as releases or incidents at a point in time. Outputs NDJSON to stdout by default.

- `--env`: Only annotations of this environment, and annotations that apply to all environments
- `--since`: Only annotations with a `timestamp` at or after this datetime
- `--until`: Only annotations with a `timestamp` before this datetime
- `--limit`: Maximum number of annotations (default: all)
- `--db`: Write to the `annotations` table in DuckDB instead of outputting NDJSON to stdout

`timestamp` is the time the annotation marks. `env` is null for annotations that apply to all environments. `url` links to a page with more details, or is null.

Example NDJSON output (without `--db`):

```json
{"id":58,"label":"Release 2.4.0","timestamp":"2026-01-15T14:00:00Z","env":"prod","url":"https://example.com/releases/2.4.0","created_at":"2026-01-15T14:02:31Z"}
{"id":57,"label":"Database migration","timestamp":"2026-01-14T09:00:00Z","env":null,"url":null,"created_at":"2026-01-14T08:55:00Z"}
```

## `alerts`

```
npx @apitally/cli alerts <app-id> [--env <env>]... [--alert-rule-id <id>]... \
  [--since <datetime>] [--until <datetime>] [--limit <n>] [--db [<path>]]
```

List alerts of an app, newest first. Alerts are the times alert rules, liveness checks and health checks triggered, not the configuration of alert rules. Outputs NDJSON to stdout by default.

- `--env`: Only alerts of this environment
- `--alert-rule-id`: Only alerts of the alert rule with this ID
- `--since`: Only alerts triggered at or after this datetime
- `--until`: Only alerts triggered before this datetime
- `--limit`: Maximum number of alerts (default: all)
- `--db`: Write to the `alerts` table in DuckDB instead of outputting NDJSON to stdout

`type` is `custom` for alert rules (with their `alert_rule_id`), `liveness_check_failed` when the app stopped sending data, or `health_check_failed` when a health check request failed. `alert_rule_id` is null for the check types. `name` is the name of the alert rule or check. `resolved_at` is null while an alert is ongoing. `muted` tells whether its notifications are muted.

Example NDJSON output (without `--db`):

```json
{"id":912,"type":"health_check_failed","alert_rule_id":null,"name":"Health check failed","env":"prod","triggered_at":"2026-01-14T03:11:00Z","resolved_at":null,"muted":false}
{"id":897,"type":"custom","alert_rule_id":64,"name":"High error rate","env":"prod","triggered_at":"2026-01-09T21:40:00Z","resolved_at":"2026-01-09T22:05:00Z","muted":false}
```

## `metrics`

```
npx @apitally/cli metrics <app-id> --since <datetime> --metrics <json> \
  [--until <datetime>] [--interval <interval>] [--group-by <json>] \
  [--filters <json>] [--timezone <tz>] [--sort-by <metric>] \
  [--sort-direction <asc|desc>] [--limit <n>] [--db [<path>]] [--append]
```

Fetch aggregated metrics for an app. Outputs NDJSON to stdout by default.

- `--since`: Start of time range, inclusive (ISO 8601 or relative duration, required). With an interval shorter than `PT30M`, or with CPU or memory metrics, at most 31 days ago
- `--until`: End of time range, exclusive (ISO 8601 or relative duration, defaults to now)
- `--metrics`: Comma-separated list or JSON array of metric names to include (required)
- `--interval`: Interval length as an ISO 8601 duration (`PT1M`, `PT2M`, `PT3M`, `PT5M`, `PT10M`, `PT15M`, `PT20M`, `PT30M`, `PT1H`, `PT2H`, `PT3H`, `PT6H`, `PT12H`, `P1D`, `P1W`, `P1M`). Intervals are aligned to the clock, so the first and last interval are shorter if `--since` and `--until` don't fall on a boundary. When omitted, returns a single row per group for the entire time range
- `--group-by`: Comma-separated list or JSON array of field names to group by, in addition to time period
- `--filters`: JSON array of filter objects (see [Filters](#filters))
- `--timezone`: IANA time zone in which intervals begin and end, e.g. `America/New_York` (default: UTC). It doesn't change how `--since` and `--until` are read
- `--sort-by`: Metric to sort rows by; must be one of `--metrics`
- `--sort-direction`: `asc` or `desc`. Without `--sort-by`, sorts by the first metric
- `--limit`: Maximum number of rows, applied after sorting (default and maximum: 1,000,000)
- `--db`: Write to the `metrics` table in DuckDB instead of outputting NDJSON to stdout
- `--append`: With `--db`, keep the app's stored rows instead of replacing them

**Order:** with `--interval`, rows are ordered by time, oldest first, and sort options are not allowed. Without `--interval`, rows are sorted by the first metric, ascending for `apdex_score` and descending for every other metric, unless the sort options say otherwise. Combine sort options with `--limit` for top lists, such as the 10 slowest endpoints.

**Replacement in DuckDB:** each fetch replaces all stored rows of the app, also with an empty result. With `--append`, rows of several queries share the table: filter by the columns a query fills (e.g. `path IS NOT NULL`) so that sums don't count the same requests twice, and don't append the same query twice.

### Available metrics

| Metric                | Type              | Description                                                                         |
| --------------------- | ----------------- | ----------------------------------------------------------------------------------- |
| `requests`            | integer           | Total request count                                                                 |
| `requests_per_minute` | float, nullable   | Requests per minute                                                                 |
| `consumers`           | integer           | Number of distinct consumers                                                        |
| `bytes_received`      | integer           | Total size of the request bodies, in bytes                                          |
| `bytes_sent`          | integer           | Total size of the response bodies, in bytes                                         |
| `request_size_avg`    | float, nullable   | Average request body size, in bytes                                                 |
| `response_size_avg`   | float, nullable   | Average response body size, in bytes                                                |
| `client_errors`       | integer           | 4xx errors, excluding those marked as expected                                      |
| `server_errors`       | integer           | 5xx errors                                                                          |
| `error_rate`          | float, nullable   | Ratio of client and server errors to all requests, excluding expected client errors |
| `response_time_p50`   | integer, nullable | 50th percentile response time (ms)                                                  |
| `response_time_p75`   | integer, nullable | 75th percentile response time (ms)                                                  |
| `response_time_p90`   | integer, nullable | 90th percentile response time (ms)                                                  |
| `response_time_p95`   | integer, nullable | 95th percentile response time (ms)                                                  |
| `response_time_p99`   | integer, nullable | 99th percentile response time (ms)                                                  |
| `apdex_satisfied`     | integer           | Requests that the Apdex score counts as satisfied                                   |
| `apdex_tolerated`     | integer           | Requests that the Apdex score counts as tolerated                                   |
| `apdex_frustrated`    | integer           | Requests that the Apdex score counts as frustrated                                  |
| `apdex_score`         | float, nullable   | Apdex score from 0 to 1, based on each endpoint's target response time              |
| `cpu_percent_avg`     | float, nullable   | Average CPU usage, in percent                                                       |
| `cpu_percent_min`     | float, nullable   | Minimum CPU usage, in percent                                                       |
| `cpu_percent_max`     | float, nullable   | Maximum CPU usage, in percent                                                       |
| `memory_rss_mb_avg`   | float, nullable   | Average resident memory (RSS), in megabytes                                         |
| `memory_rss_mb_min`   | float, nullable   | Minimum resident memory (RSS), in megabytes                                         |
| `memory_rss_mb_max`   | float, nullable   | Maximum resident memory (RSS), in megabytes                                         |

**Null values:** a nullable metric is null instead of 0 when there is no data to calculate it from: `error_rate`, `apdex_score` and the response time percentiles without requests, the average sizes without recorded body sizes, `requests_per_minute` for intervals that end before the environment first sent data, and CPU and memory metrics without samples. Counts are 0 in these cases. Combinations and intervals without any data are left out.

**CPU and memory metrics** come from one-minute averages of CPU usage and peaks of resident memory per instance. Averages are taken across instances, then across minutes; minimum and maximum across all instances and minutes. They can be queried alone or with request metrics, but then `env` is the only field to group by or filter on, and `--since` can be at most 31 days ago.

### Group-by fields

`env`, `consumer_id`, `consumer_identifier`, `consumer_name`, `consumer_group`, `method`, `path`, `status_code`, `expected_error`

The consumer fields are null for requests without a consumer, and `consumer_group` is also null for consumers without a group. `expected_error` is true for client errors marked as expected on their endpoint.

### Filters

Filter fields: `env`, `method`, `path` (string), `consumer_identifier`, `consumer_name`, `consumer_group` (string, nullable), `status_code` (int), `consumer_id` (ID, nullable), `expected_error` (boolean). See [Filters](#filters) for operators.

```json
[{"field":"method","op":"eq","value":"GET"}]
[{"field":"path","op":"like","value":"/v1/users/%"}]
[{"field":"status_code","op":"gte","value":400}]
[{"field":"consumer_identifier","op":"eq","value":"bob@example.com"}]
[{"field":"consumer_group","op":"in","value":["Admins","Partners"]}]
[{"field":"expected_error","op":"eq","value":false}]
```

Example NDJSON output (without `--db`):

```json
{"period_start":"2026-01-01T00:00:00Z","period_end":"2026-01-01T01:00:00Z","env":"prod","requests":1234,"error_rate":0.02}
{"period_start":"2026-01-01T01:00:00Z","period_end":"2026-01-01T02:00:00Z","env":"prod","requests":987,"error_rate":0.01}
```

## `request-logs`

```
npx @apitally/cli request-logs <app-id> [--since <datetime>] \
  [--until <datetime>] [--fields <json>] [--filters <json>] \
  [--sort-by <field>] [--sort-direction <asc|desc>] \
  [--sample <n|rate>] [--limit <n>] [--db [<path>]]
```

Fetch request log data for an app, newest first. Outputs NDJSON to stdout by default. A single request returns up to 1,000,000 rows as a stream; there are no pages.

- `--since`: Start of time range, inclusive (ISO 8601 or relative duration); required unless a `request_uuid` filter uses `eq` or `in`
- `--until`: End of time range, exclusive (ISO 8601 or relative duration, defaults to now)
- `--fields`: Comma-separated list or JSON array of field names to include
- `--filters`: JSON array of filter objects
- `--sort-by`: Field to sort by: `timestamp` (default), `response_time_ms`, `request_size_bytes` or `response_size_bytes`
- `--sort-direction`: `desc` (default) or `asc`
- `--sample`: Approximate sample size (integer, e.g. `1000`) or sample rate (float > 0 and <= 0.5, e.g. `0.1` for ~10%)
- `--limit`: Maximum number of rows (hard cap: 1,000,000), applied after sorting; without sort flags, these are the newest rows in the time range
- `--db`: Write to `request_logs` table in DuckDB instead of outputting NDJSON to stdout

Timestamps without timezone are treated as UTC. Results are ordered by timestamp descending (newest first) by default, also with `--limit`. Use `--sort-direction asc` for the oldest rows first.

### Fields

| Field                     | Type                             | Default |
| ------------------------- | -------------------------------- | ------- |
| `timestamp`               | string (datetime)                | yes     |
| `request_uuid`            | string (ID)                      | yes     |
| `trace_id`                | string (ID), nullable            | yes     |
| `env`                     | string                           | yes     |
| `method`                  | string                           | yes     |
| `path`                    | string, nullable                 | yes     |
| `url`                     | string                           | yes     |
| `consumer_id`             | int (ID), nullable               | no      |
| `consumer_identifier`     | string, nullable                 | yes     |
| `consumer_name`           | string, nullable                 | no      |
| `consumer_group`          | string, nullable                 | no      |
| `request_headers`         | array of string tuples (headers) | no      |
| `request_size_bytes`      | int                              | yes     |
| `request_body_json`       | string (JSON), nullable          | no      |
| `request_body_text`       | string, nullable                 | no      |
| `status_code`             | int                              | yes     |
| `response_time_ms`        | int                              | yes     |
| `response_headers`        | array of string tuples (headers) | no      |
| `response_size_bytes`     | int                              | yes     |
| `response_body_json`      | string (JSON), nullable          | no      |
| `response_body_text`      | string, nullable                 | no      |
| `client_ip`               | string, nullable                 | yes     |
| `client_country_iso_code` | string, nullable                 | yes     |
| `custom_attributes`       | object                           | no      |
| `exception_type`          | string, nullable                 | no      |
| `exception_message`       | string, nullable                 | no      |
| `exception_stacktrace`    | string, nullable                 | no      |
| `sentry_event_id`         | string (ID), nullable            | no      |

Default fields are included when `--fields` is omitted. Providing `--fields` replaces the defaults, but `timestamp`, `request_uuid`, `trace_id`, `method`, `url` and the `--sort-by` field are always included. With `--db`, refetching replaces complete matching rows and sets omitted columns to `NULL`.

`request_body_text` and `response_body_text` return the body as stored: JSON, NDJSON, plain text or Markdown, or `[BODY_TOO_LARGE]` (over 50 KB) or `[REDACTED]` in place of the body. `request_body_json` and `response_body_json` return the same body only if it is valid JSON, and null otherwise. Select one of the two, not both. Select the text field unless you will run SQL JSON functions on the body, which fail on values that are not valid JSON.

### Filters

See [Filters](#filters). `key` is:

- the header name (any letter case) for `request_headers` and `response_headers`
- the case-sensitive attribute name for `custom_attributes`
- a JSONPath to values in the body for `request_body_json` and `response_body_json`, such as `$.customer.country` or `$.items[*].sku`. Supported are property names (`.name` or `['name']`), list positions (`[0]`) and `[*]` for all items of a list

Filter `request_body_json` or `response_body_json` to compare a value at a JSONPath in a JSON body. Filter `request_body_text` or `response_body_text`, which take no `key`, to search the whole body as a string, including non-JSON bodies.

```json
[{"field":"consumer_identifier","op":"is_null"}]
[{"field":"consumer_identifier","op":"eq","value":"bob@example.com"}]
[{"field":"url","op":"ilike","value":"%/users/123%"}]
[{"field":"status_code","op":"gte","value":400}]
[{"field":"request_uuid","op":"eq","value":"2fbc1df6-3124-4ed1-a376-7d2c64e4d5cf"}]
[{"field":"request_headers","key":"x-api-version","op":"exists"}]
[{"field":"request_headers","key":"content-type","op":"eq","value":"application/json"}]
[{"field":"response_body_json","key":"$.error.code","op":"eq","value":"invalid_token"}]
[{"field":"request_body_json","key":"$.items[*].sku","op":"in","value":["A-1","B-2"]}]
[{"field":"response_body_text","op":"contains","value":"error"}]
[{"field":"custom_attributes","key":"tenant.id","op":"eq","value":"acme"}]
```

Example NDJSON output (without `--db`):

```json
{"timestamp":"2026-01-01T00:16:00.000Z","request_uuid":"c6d32f8a-0bc1-43c1-b6c5-7d04363dc97c","trace_id":"4bf92f3577b34da6a3ce929d0e0e4736","method":"GET","url":"https://api.example.com/test/2","env":"prod","path":"/test/2","consumer_identifier":"bob@example.com","request_size_bytes":0,"status_code":500,"response_time_ms":68,"response_size_bytes":66,"client_ip":"198.51.100.22","client_country_iso_code":"US"}
{"timestamp":"2026-01-01T00:15:00.000Z","request_uuid":"2fbc1df6-3124-4ed1-a376-7d2c64e4d5cf","trace_id":"0af7651916cd43dd8448eb211c80319c","method":"GET","url":"https://api.example.com/test/1","env":"prod","path":"/test/1","consumer_identifier":"bob@example.com","request_size_bytes":0,"status_code":404,"response_time_ms":122,"response_size_bytes":66,"client_ip":"203.0.113.10","client_country_iso_code":"DE"}
```

## `request-details`

```
npx @apitally/cli request-details <app-id> <request-uuid>
```

Get full details for a specific request identified by its UUID, in one call. Outputs a single JSON object to stdout, as the API returns it:

- all fields of the request, with `request_headers` and `response_headers` as lists of name-value pairs, and `request_body` and `response_body` as text (or null)
- `consumer`: object with `id`, `identifier`, `name`, `group` and `attributes`, or null for a request without a consumer
- `custom_attributes`, and `exception` with `type`, `message`, `stacktrace` and `sentry_event_id` (or null)
- `logs`: application logs written while handling the request, oldest first, with `timestamp`, `level`, `logger`, `file`, `line` and `message`
- `trace_id` and `spans`: the spans of the request's trace, oldest first, at most 1,000, with the same fields as [`spans`](#spans) returns with all fields selected

This command has no `--db` option. To store a request in DuckDB, use `request-logs` with a `request_uuid` filter; to store its spans, use `spans` with a `trace_id` filter; for consumer attributes, use `consumers --db`; to store its application logs, use `application-logs` with a `request_uuid` filter.

Example JSON output (shortened):

<!-- prettier-ignore -->
```json
{"request_uuid":"6aa45b84-35a3-4fb9-b5ae-30f514babdcd","timestamp":"2026-01-16T08:57:04.079Z","env":"prod","method":"POST","path":"/orders","url":"https://api.example.com/orders","status_code":500,"response_time_ms":185,"request_size_bytes":15,"response_size_bytes":34,"request_headers":[["Content-Type","application/json"]],"request_body":"{\"book_id\":201}","response_headers":[["Content-Type","application/json"]],"response_body":"{\"detail\":\"Internal Server Error\"}","client_ip":"203.0.113.67","client_country_iso_code":"US","custom_attributes":{"tenant":"acme"},"consumer":{"id":4518,"identifier":"bob@example.com","name":"Bob Miller","group":"Pro","attributes":{"region":"eu"}},"exception":{"type":"KeyError","message":"'price'","stacktrace":"Traceback (most recent call last): ...","sentry_event_id":null},"trace_id":"e251e75f07d36cc0d93186861bfc2109","logs":[{"timestamp":"2026-01-16T08:57:04.101Z","level":"ERROR","logger":"app.orders","file":"orders.py","line":42,"message":"Order failed"}],"spans":[{"trace_id":"e251e75f07d36cc0d93186861bfc2109","span_id":"9c4a1f0b6d2e7a35","parent_span_id":null,"env":"prod","name":"POST /orders","kind":"SERVER","status":"ERROR","start_time":"2026-01-16T08:57:04.079000000Z","end_time":"2026-01-16T08:57:04.264000000Z","duration_ns":185000000,"attributes":{"http.route":"/orders"},"events":[],"scope_name":"apitally","scope_version":"1.0.2"}]}
```

## `application-logs`

```
npx @apitally/cli application-logs <app-id> [--since <datetime>] \
  [--until <datetime>] [--fields <json>] [--filters <json>] \
  [--sort-by <field>] [--sort-direction <asc|desc>] \
  [--sample <n|rate>] [--limit <n>] [--db [<path>]]
```

Fetch the application logs an app wrote while handling requests, across requests, newest first. Outputs NDJSON to stdout by default, with one log per row. A single request returns up to 1,000,000 logs as a stream; there are no pages.

- `--since`: Log time, inclusive (ISO 8601 or relative duration); required unless a nonempty `request_uuid` filter uses `eq` or `in`
- `--until`: Log time, exclusive; defaults to now, except for a `request_uuid` lookup without `--since`, which stays unbounded
- `--fields`: Comma-separated list or JSON array of field names to include
- `--filters`: JSON array of filter objects
- `--sort-by`: Field to sort by: `timestamp` (default and only option)
- `--sort-direction`: `desc` (default) or `asc`
- `--sample`: Approximate sample size (positive integer, e.g. `1000`) or sample rate (float > 0 and <= 0.5, e.g. `0.1`)
- `--limit`: Maximum number of logs, from 1 to 1,000,000 (default: 1,000,000), applied after sorting; without `--sort-direction`, these are the newest logs in the time range
- `--db`: Write to `application_logs` table in DuckDB instead of outputting NDJSON to stdout

Timestamps without timezone are treated as UTC.

### Fields

| Field          | Type                  | Default | Notes                                                             |
| -------------- | --------------------- | ------- | ----------------------------------------------------------------- |
| `timestamp`    | string (datetime)     | yes     | ISO 8601 UTC timestamp with millisecond precision                 |
| `log_id`       | string (ID)           | yes     | 16-character lowercase hex                                        |
| `request_uuid` | string (ID)           | yes     | Request during which the app wrote the log                        |
| `trace_id`     | string (ID), nullable | yes     | 32-character lowercase hex; trace of the request                  |
| `span_id`      | string (ID), nullable | yes     | 16-character lowercase hex; span in which the app wrote the log   |
| `env`          | string                | yes     | Environment name                                                  |
| `level`        | string, nullable      | yes     | Lowercase level as named by the language or framework (see below) |
| `message`      | string                | yes     | Log message                                                       |
| `logger`       | string, nullable      | no      | Logger name                                                       |
| `file`         | string, nullable      | no      | File that wrote the log                                           |
| `line`         | int, nullable         | no      | Line number in the file                                           |

Default fields are included when `--fields` is omitted. Providing `--fields` replaces the defaults, but `timestamp`, `log_id` and `request_uuid` are always included. With `--db`, refetching replaces complete matching rows and sets omitted columns to `NULL`.

Levels are not standardized: languages and frameworks name the same level differently, such as `warn` and `warning`, or `info` and `information`. Filter with `in` to match all variants, and group by `level` in SQL to see which ones an app uses.

### Filters

See [Filters](#filters). `timestamp` is a datetime field, `line` an int field, and `log_id`, `request_uuid`, `trace_id` and `span_id` are ID fields. `env`, `level`, `logger`, `file` and `message` are string fields. All fields except `timestamp`, `log_id`, `request_uuid`, `env` and `message` are nullable.

```json
[{"field":"message","op":"contains","value":"payment declined"}]
[{"field":"level","op":"in","value":["warn","warning","error"]}]
[{"field":"logger","op":"like","value":"app.orders%"}]
[{"field":"request_uuid","op":"eq","value":"6aa45b84-35a3-4fb9-b5ae-30f514babdcd"}]
```

Example NDJSON output (without `--db`):

```json
{"timestamp":"2026-01-16T08:57:04.101Z","log_id":"5f0c2a9e71d4b386","request_uuid":"6aa45b84-35a3-4fb9-b5ae-30f514babdcd","trace_id":"e251e75f07d36cc0d93186861bfc2109","span_id":"9c4a1f0b6d2e7a35","env":"prod","level":"warning","message":"Book 201 is out of stock"}
```

## `spans`

```
npx @apitally/cli spans <app-id> [--since <datetime>] \
  [--until <datetime>] [--fields <json>] [--filters <json>] \
  [--sort-by <field>] [--sort-direction <asc|desc>] \
  [--sample <n|rate>] [--limit <n>] [--db [<path>]]
```

Fetch spans of traces for an app, newest first. A query returns individual spans, not whole traces. Outputs NDJSON to stdout by default, with one span per row. A single request returns up to 1,000,000 spans as a stream; there are no pages.

- `--since`: Span start time, inclusive (ISO 8601 or relative duration); required unless a nonempty `trace_id` filter uses `eq` or `in`
- `--until`: Span start time, exclusive; defaults to now, except for a `trace_id` lookup without `--since`, which stays unbounded
- `--fields`: Comma-separated list or JSON array of field names to include
- `--filters`: JSON array of filter objects
- `--sort-by`: Field to sort by: `start_time` (default), `end_time` or `duration_ns`
- `--sort-direction`: `desc` (default) or `asc`
- `--sample`: Approximate sample size (positive integer, e.g. `1000`) or sample rate (float > 0 and <= 0.5, e.g. `0.1`)
- `--limit`: Maximum number of spans, from 1 to 1,000,000 (default: 1,000,000), applied after sorting; without sort flags, these are the newest spans in the time range
- `--db`: Write to `spans` table in DuckDB instead of outputting NDJSON to stdout

Timestamps without timezone are treated as UTC. Results are ordered by start time descending (newest first) by default, also with `--limit` and for a trace ID lookup. Add `--sort-direction asc` to read a trace in order.

Filters and sampling select individual spans, not whole traces. To fetch related spans, query their trace IDs without other filters, sampling, or time bounds; the limit still applies.

### Fields

| Field            | Type                  | Default | Notes                                                                 |
| ---------------- | --------------------- | ------- | --------------------------------------------------------------------- |
| `trace_id`       | string (ID)           | yes     | 32-character lowercase hex                                            |
| `span_id`        | string (ID)           | yes     | 16-character lowercase hex                                            |
| `parent_span_id` | string (ID), nullable | yes     | 16-character lowercase hex; null for no parent                        |
| `env`            | string                | yes     | Environment name                                                      |
| `name`           | string                | yes     | Span operation name                                                   |
| `kind`           | enum string           | yes     | `UNSPECIFIED`, `INTERNAL`, `SERVER`, `CLIENT`, `PRODUCER`, `CONSUMER` |
| `status`         | enum string           | yes     | `UNSET`, `OK`, `ERROR`                                                |
| `start_time`     | string (datetime)     | yes     | ISO 8601 UTC timestamp with nanosecond precision                      |
| `end_time`       | string (datetime)     | yes     | ISO 8601 UTC timestamp with nanosecond precision                      |
| `duration_ns`    | int64                 | yes     | Nanoseconds (1,000,000 ns = 1 ms)                                     |
| `attributes`     | object                | no      | Attribute names mapped to JSON values                                 |
| `events`         | array of objects      | no      | Each event object has `timestamp`, `name`, and `attributes` keys      |
| `scope_name`     | string, nullable      | no      | Instrumentation scope                                                 |
| `scope_version`  | string, nullable      | no      | Instrumentation scope version                                         |

Default fields are included when `--fields` is omitted. Providing `--fields` replaces the defaults, but `trace_id`, `span_id`, `start_time` and the `--sort-by` field are always included. With `--db`, refetching replaces complete matching rows and sets omitted columns to `NULL`.

In DuckDB, `start_time` and `end_time` are `TIMESTAMP_NS` values in UTC, without an offset. Event timestamps are ISO 8601 UTC strings with nanosecond precision. See [JSON extraction examples](duckdb_json_functions.md#examples) for querying attributes and events.

### Filters

See [Filters](#filters). `start_time` and `end_time` are datetime fields and take ISO 8601 timestamps, with nanoseconds if needed. `duration_ns` is an int field. `key` is the case-sensitive attribute name for `attributes` and `events`.

```json
[{"field":"trace_id","op":"eq","value":"0123456789abcdef0123456789abcdef"}]
[{"field":"kind","op":"in","value":["CLIENT","INTERNAL"]}]
[{"field":"name","op":"ilike","value":"%query%"}]
[{"field":"env","op":"eq","value":"prod"},{"field":"duration_ns","op":"gte","value":100000000}]
[{"field":"start_time","op":"gte","value":"2026-01-01T00:00:00.123456789Z"}]
[{"field":"attributes","key":"db.system","op":"eq","value":"postgresql"}]
[{"field":"events","key":"exception.type","op":"exists"}]
```

Example NDJSON output (without `--db`):

```json
{"trace_id":"0123456789abcdef0123456789abcdef","span_id":"0123456789abcdef","start_time":"2026-01-01T00:00:00.000000000Z","parent_span_id":null,"env":"prod","name":"GET /users","kind":"SERVER","status":"OK","end_time":"2026-01-01T00:00:00.250000000Z","duration_ns":250000000}
```

## `sql`

```
npx @apitally/cli sql "<query>" [--db <path>]
npx @apitally/cli sql [--db <path>] < query.sql
echo "<query>" | npx @apitally/cli sql [--db <path>]
```

Run a SQL query against a local DuckDB database. The query can be passed as an argument or read from stdin. Outputs NDJSON to stdout. Errors in the query exit with code 4.

- `--db`: Path to DuckDB database

Available tables: `apps`, `app_envs`, `consumers`, `consumer_groups`, `endpoints`, `annotations`, `alerts`, `metrics`, `request_logs`, `application_logs`, `spans`. See [duckdb_tables.md](duckdb_tables.md) for schemas.

**Important:** The database may contain data from previous sessions. Always filter queries by `app_id`. The `metrics` table only holds the app's latest metrics fetch (or fetches with `--append`), so don't filter it by time. Filter the other tables by the current investigation scope too: `timestamp` for request logs, application logs and annotations, `triggered_at` for alerts, and exact `trace_id` values or `start_time` bounds for spans.

DuckDB uses a [PostgreSQL-compatible SQL dialect](https://duckdb.org/docs/stable/sql/dialect/overview). `TIMESTAMPTZ` values are output, truncated, and cast to `DATE` in the system time zone. Use `timestamp AT TIME ZONE 'UTC'` for UTC. The span columns `start_time` and `end_time` are `TIMESTAMP_NS` values in UTC without an offset; compare them with UTC values, or convert them with `timezone('UTC', start_time)` before comparing with `TIMESTAMPTZ` values such as `now()`.

Example output:

```json
{"timestamp":"2026-01-01T00:16:00Z","method":"POST","path":"/users","status_code":500}
{"timestamp":"2026-01-01T00:15:00Z","method":"GET","path":"/users/{userId}","status_code":404}
```

## `reset-db`

```
npx @apitally/cli reset-db [--db <path>]
```

Drop the tables the CLI manages in the local DuckDB database and create them in their current layout: `apps`, `app_envs`, `consumers`, `consumer_groups`, `endpoints`, `annotations`, `alerts`, `metrics`, `request_logs`, `application_logs` and `spans`. Other tables and views are kept. Use this to clear all fetched data and start fresh.

- `--db`: Path to DuckDB database

### Tables from older versions

Before writing to a table, the CLI compares it with the current layout. Missing columns are added, keeping stored rows. A table with other differences, such as a renamed or retyped column, is handled as follows:

- `apps`, `app_envs`, `consumers`, `consumer_groups` and `endpoints` hold only data the next fetch restores, so they are dropped and recreated automatically.
- `metrics`, `request_logs`, `application_logs`, `spans`, `annotations` and `alerts` hold history, so the command stops with exit code 4 and names the table. `sql` can still read the old data.

To continue, choose one of these options:

1. Keep the old data and write to a new database file with `--db <new-path>`.
2. Ask the user for permission, then reset the file and fetch the data again:

   ```bash
   npx @apitally/cli reset-db --db <path>
   ```

   A reset clears **all** of the CLI's tables, and data older than the retention period can no longer be fetched.
