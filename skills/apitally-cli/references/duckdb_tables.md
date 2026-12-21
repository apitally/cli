# DuckDB Table Schemas

Tables are created automatically when using the `--db` flag with `apps`, `consumers`, `consumer-groups`, `endpoints`, `annotations`, `alerts`, `metrics`, `request-logs`, `application-logs` or `spans`. DuckDB uses a [PostgreSQL-compatible SQL dialect](https://duckdb.org/docs/stable/sql/dialect/overview).

Each table has a key (the `UNIQUE` constraint). Refetched rows replace stored rows with the same key; other rows are kept. The exception is `metrics`, which replaces all stored rows of the app unless `--append` is given.

JSON outputs call IDs `id`; the tables name them after the object, such as `consumer_id` or `alert_id`.

Time columns are `TIMESTAMPTZ`, except `spans.start_time` and `spans.end_time`, which are `TIMESTAMP_NS` values in UTC without an offset.

## apps

```sql
CREATE TABLE apps (
    app_id                  INTEGER NOT NULL,
    name                    VARCHAR NOT NULL,
    framework               VARCHAR NOT NULL,  -- e.g. FastAPI, Express
    created_at              TIMESTAMPTZ NOT NULL,
    target_response_time_ms INTEGER NOT NULL,  -- used for Apdex scores of endpoints without their own target
    UNIQUE (app_id)
);
```

## app_envs

```sql
CREATE TABLE app_envs (
    app_id       INTEGER NOT NULL,
    name         VARCHAR NOT NULL,             -- environment name, e.g. "prod"
    created_at   TIMESTAMPTZ NOT NULL,
    last_seen_at TIMESTAMPTZ,                  -- last time the app sent data from this environment
    UNIQUE (app_id, name)
);
```

Populated by `apps --db`.

## consumers

```sql
CREATE TABLE consumers (
    app_id          INTEGER NOT NULL,
    consumer_id     INTEGER NOT NULL,
    identifier      VARCHAR NOT NULL,          -- e.g. email, username, API key name
    name            VARCHAR NOT NULL,          -- auto-generated from identifier if not set
    "group"         VARCHAR,                   -- consumer group name, null if in no group
    attributes      JSON,                      -- custom attributes, JSON object with string values
    created_at      TIMESTAMPTZ NOT NULL,      -- time of the first request
    last_request_at TIMESTAMPTZ,               -- null without requests in the last 13 months
    UNIQUE (app_id, consumer_id)
);
```

The `identifier` is the consumer string set in the application (e.g. email, username, API key name). The `"group"` column name is quoted because it is a reserved word in SQL. Query attributes with `attributes->>'$.plan'` (quote keys containing dots: `attributes->>'$."billing.tier"'`).

## consumer_groups

```sql
CREATE TABLE consumer_groups (
    app_id            INTEGER NOT NULL,
    consumer_group_id INTEGER NOT NULL,
    name              VARCHAR NOT NULL,
    consumers         BIGINT NOT NULL,         -- number of consumers in the group
    UNIQUE (app_id, consumer_group_id)
);
```

## endpoints

```sql
CREATE TABLE endpoints (
    app_id                      INTEGER NOT NULL,
    method                      VARCHAR NOT NULL,
    path                        VARCHAR NOT NULL,  -- parameterized route template, e.g. /users/{user_id}
    summary                     VARCHAR,
    description                 VARCHAR,           -- can contain Markdown
    excluded                    BOOLEAN NOT NULL,  -- left out of metrics and request logs
    target_response_time_ms     INTEGER,           -- null if the endpoint uses apps.target_response_time_ms
    expected_error_status_codes INTEGER[] NOT NULL, -- client error status codes marked as expected
    UNIQUE (app_id, method, path)
);
```

The effective target response time of an endpoint is `coalesce(e.target_response_time_ms, a.target_response_time_ms)`, joining `apps a` on `app_id`. Check an expected status code with `list_contains(expected_error_status_codes, 404)`.

## annotations

```sql
CREATE TABLE annotations (
    app_id        INTEGER NOT NULL,
    annotation_id INTEGER NOT NULL,
    label         VARCHAR NOT NULL,
    timestamp     TIMESTAMPTZ NOT NULL,        -- the time the annotation marks
    env           VARCHAR,                     -- null if the annotation applies to all environments
    url           VARCHAR,
    created_at    TIMESTAMPTZ NOT NULL,
    UNIQUE (app_id, annotation_id)
);
```

## alerts

```sql
CREATE TABLE alerts (
    app_id        INTEGER NOT NULL,
    alert_id      INTEGER NOT NULL,
    type          VARCHAR NOT NULL,            -- custom, liveness_check_failed or health_check_failed
    alert_rule_id INTEGER,                     -- null for the check types
    name          VARCHAR NOT NULL,            -- name of the alert rule or check
    env           VARCHAR NOT NULL,
    triggered_at  TIMESTAMPTZ NOT NULL,
    resolved_at   TIMESTAMPTZ,                 -- null while the alert is ongoing
    muted         BOOLEAN NOT NULL,
    UNIQUE (app_id, alert_id)
);
```

## metrics

```sql
CREATE TABLE metrics (
    app_id              INTEGER NOT NULL,
    period_start        TIMESTAMPTZ NOT NULL,
    period_end          TIMESTAMPTZ NOT NULL,
    env                 VARCHAR,
    consumer_id         BIGINT,
    consumer_identifier VARCHAR,
    consumer_name       VARCHAR,
    consumer_group      VARCHAR,
    method              VARCHAR,
    path                VARCHAR,
    status_code         INTEGER,
    expected_error      BOOLEAN,
    requests            BIGINT,
    requests_per_minute DOUBLE,
    consumers           BIGINT,
    bytes_received      BIGINT,
    bytes_sent          BIGINT,
    request_size_avg    DOUBLE,              -- bytes
    response_size_avg   DOUBLE,              -- bytes
    client_errors       BIGINT,
    server_errors       BIGINT,
    error_rate          DOUBLE,
    response_time_p50   INTEGER,             -- milliseconds
    response_time_p75   INTEGER,             -- milliseconds
    response_time_p90   INTEGER,             -- milliseconds
    response_time_p95   INTEGER,             -- milliseconds
    response_time_p99   INTEGER,             -- milliseconds
    apdex_satisfied     BIGINT,
    apdex_tolerated     BIGINT,
    apdex_frustrated    BIGINT,
    apdex_score         DOUBLE,
    cpu_percent_avg     DOUBLE,
    cpu_percent_min     DOUBLE,
    cpu_percent_max     DOUBLE,
    memory_rss_mb_avg   DOUBLE,              -- megabytes
    memory_rss_mb_min   DOUBLE,              -- megabytes
    memory_rss_mb_max   DOUBLE               -- megabytes
);
```

Columns are only populated if included in `--metrics` or `--group-by` during fetch. No unique constraint: each fetch replaces all stored rows of the app unless `--append` is given. Columns added in newer CLI versions are added to existing tables automatically, with null values in older rows.

## request_logs

```sql
CREATE TABLE request_logs (
    app_id                  INTEGER NOT NULL,
    timestamp               TIMESTAMPTZ NOT NULL,
    request_uuid            VARCHAR NOT NULL,
    trace_id                VARCHAR,            -- OpenTelemetry trace ID (hex)
    env                     VARCHAR,            -- environment name, e.g. "prod"
    method                  VARCHAR NOT NULL,
    path                    VARCHAR,            -- parameterized route template, e.g. /users/{user_id}
    url                     VARCHAR NOT NULL,   -- full URL with actual path values, e.g. https://api.example.com/users/123
    consumer_id             INTEGER,            -- references consumers.consumer_id
    consumer_identifier     VARCHAR,
    consumer_name           VARCHAR,
    consumer_group          VARCHAR,
    request_headers         STRUCT(name VARCHAR, value VARCHAR)[],
    request_size_bytes      BIGINT,
    request_body_json       JSON,               -- max 50 KB, null if too large or not valid JSON
    request_body_text       VARCHAR,            -- body as stored, including non-JSON bodies; '[BODY_TOO_LARGE]' if over 50 KB
    status_code             INTEGER,
    response_time_ms        INTEGER,
    response_headers        STRUCT(name VARCHAR, value VARCHAR)[],
    response_size_bytes     BIGINT,
    response_body_json      JSON,               -- max 50 KB, null if too large or not valid JSON
    response_body_text      VARCHAR,            -- body as stored, including non-JSON bodies; '[BODY_TOO_LARGE]' if over 50 KB
    client_ip               VARCHAR,
    client_country_iso_code VARCHAR,
    custom_attributes       JSON,               -- attributes set through the SDKs, JSON object with native values
    exception_type          VARCHAR,
    exception_message       VARCHAR,
    exception_stacktrace    VARCHAR,
    sentry_event_id         VARCHAR,
    UNIQUE (app_id, request_uuid)
);
```

Columns are only populated if the corresponding field was included in the `--fields` flag during fetch.

## application_logs

```sql
CREATE TABLE application_logs (
    app_id       INTEGER NOT NULL,
    timestamp    TIMESTAMPTZ NOT NULL,
    log_id       VARCHAR NOT NULL,
    request_uuid VARCHAR NOT NULL,   -- request during which the app wrote the log
    trace_id     VARCHAR,            -- trace of the request
    span_id      VARCHAR,            -- span in which the app wrote the log
    env          VARCHAR,
    level        VARCHAR,            -- lowercase, as named by the language or framework, e.g. "warn" or "warning"
    logger       VARCHAR,
    file         VARCHAR,
    line         INTEGER,
    message      VARCHAR,
    UNIQUE (app_id, log_id)
);
```

Populated by `application-logs --db`. Refetching a log replaces the whole row, so fields omitted from the fetch become null.

## spans

```sql
CREATE TABLE spans (
    app_id         INTEGER NOT NULL,
    trace_id       VARCHAR NOT NULL,
    span_id        VARCHAR NOT NULL,
    parent_span_id VARCHAR,
    env            VARCHAR,
    name           VARCHAR,
    kind           VARCHAR,
    status         VARCHAR,
    start_time     TIMESTAMP_NS NOT NULL,      -- UTC, without an offset
    end_time       TIMESTAMP_NS,               -- UTC, without an offset
    duration_ns    BIGINT,
    attributes     JSON,
    events         JSON,
    scope_name     VARCHAR,
    scope_version  VARCHAR,
    UNIQUE (app_id, trace_id, span_id)
);
```

Populated by `spans --db`. Refetching a span replaces the whole row, so fields omitted from the fetch become null.

`start_time` and `end_time` keep the nanoseconds of the API's timestamps; `epoch_ns(start_time)` returns them as an integer. They have no time zone and represent UTC. Compare them with UTC timestamps, such as `start_time >= '2026-01-01 00:00:00'`, or convert them with `timezone('UTC', start_time)` before comparing with `TIMESTAMPTZ` values such as `now()` or `request_logs.timestamp`.

`attributes` is a JSON object with native JSON values. `events` is a JSON array of objects with `timestamp`, `name`, and `attributes`. Event timestamps are ISO 8601 UTC strings.

## Tables from older versions

Missing columns are added to existing tables automatically. `apps`, `app_envs`, `consumers`, `consumer_groups` and `endpoints` are recreated automatically if their layout changed. Other tables with a changed layout, such as a `spans` table with `start_time_ns`, stop the command with exit code 4; see [reset-db](commands.md#tables-from-older-versions).

## Relationships

- `request_logs.consumer_identifier` and `metrics.consumer_identifier` match `consumers.identifier` (join on both `app_id` and the identifier; in `metrics` only when grouped by `consumer_identifier`)
- `endpoints.app_id` references `apps.app_id`
- `metrics.app_id` references `apps.app_id`
- `request_logs.app_id` references `apps.app_id`
- `app_envs.app_id` references `apps.app_id`
- `request_logs.env` matches `app_envs.name` (join on both `app_id` and the name)
- `metrics.env` matches `app_envs.name` (only when metrics are grouped by env)
- `request_logs.consumer_group` and `consumers."group"` match `consumer_groups.name`
- `request_logs.consumer_id` and `metrics.consumer_id` match `consumers.consumer_id`
- `request_logs.method` and `request_logs.path` match `endpoints.method` and `endpoints.path`
- `annotations.env` matches `app_envs.name`; null applies to all environments
- `alerts.env` matches `app_envs.name`, and `alerts.alert_rule_id` identifies the alert rule
- `application_logs.request_uuid` matches `request_logs.request_uuid` (join on both `app_id` and `request_uuid`)
- `application_logs.trace_id` and `application_logs.span_id` match `spans.trace_id` and `spans.span_id` (join on `app_id`, `trace_id` and `span_id`)
- `application_logs.env` matches `app_envs.name`, scoped by `app_id`
- `spans.trace_id` matches `request_logs.trace_id` (join on both `app_id` and `trace_id`)
- `spans.app_id` references `apps.app_id`
- `spans.env` matches `app_envs.name`, scoped by `app_id`; populated only if the latest span fetch returned it
- `spans.parent_span_id` matches another span's `span_id`, scoped by both `app_id` and `trace_id`
