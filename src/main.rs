mod alerts;
mod annotations;
mod application_logs;
mod apps;
mod auth;
mod consumer_groups;
mod consumers;
mod endpoints;
mod metrics;
mod request_details;
mod request_logs;
mod reset_db;
mod spans;
mod sql;
mod utils;
mod whoami;

use std::io::Read;
use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

use utils::CliError;

#[derive(Parser)]
#[command(name = "apitally", version, about = "Apitally CLI")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Args)]
struct ApiArgs {
    /// API key for authentication
    #[arg(
        long,
        env = "APITALLY_API_KEY",
        hide_env_values = true,
        help_heading = "Authentication"
    )]
    api_key: Option<String>,

    /// Base URL for the Apitally API
    #[arg(
        long,
        env = "APITALLY_API_BASE_URL",
        help_heading = "Authentication",
        hide = true
    )]
    api_base_url: Option<String>,
}

#[derive(clap::Args)]
struct DbArgs {
    /// Store results in DuckDB instead of outputting NDJSON
    ///
    /// Defaults to ~/.apitally/data.duckdb if no path is given.
    #[arg(long, num_args = 0..=1)]
    db: Option<Option<PathBuf>>,
}

#[derive(Subcommand)]
enum Command {
    /// Authenticate with the Apitally API
    Auth {
        #[command(flatten)]
        api: ApiArgs,
    },

    /// Show the authenticated team
    Whoami {
        #[command(flatten)]
        api: ApiArgs,
    },

    /// List apps in your team
    ///
    /// Outputs newline-delimited JSON (one app per line, with its environments).
    /// With --db, replaces matching rows in the `apps` and `app_envs` tables instead.
    Apps {
        #[command(flatten)]
        api: ApiArgs,

        #[command(flatten)]
        db: DbArgs,
    },

    /// List consumers of an app, newest first
    ///
    /// Outputs newline-delimited JSON (one object per line).
    /// With --db, replaces matching rows in the `consumers` table instead.
    ///
    /// Text filters are case-insensitive, and * is a wildcard for any characters.
    /// Repeat a filter to match any of its values.
    Consumers {
        #[command(flatten)]
        api: ApiArgs,

        /// App ID
        app_id: i64,

        /// Only consumers with this ID
        #[arg(long)]
        id: Vec<i64>,

        /// Only consumers with this identifier
        #[arg(long)]
        identifier: Vec<String>,

        /// Only consumers with this name
        #[arg(long)]
        name: Vec<String>,

        /// Only consumers in the consumer group with this name
        #[arg(long)]
        group: Vec<String>,

        /// Only consumers who made a request since this datetime (ISO 8601 or relative duration, e.g. 24h, 7d)
        #[arg(long)]
        requests_since: Option<String>,

        /// Maximum number of consumers to return (default: all)
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        limit: Option<u64>,

        #[command(flatten)]
        db: DbArgs,
    },

    /// List consumer groups of an app, ordered by name
    ///
    /// Outputs newline-delimited JSON (one object per line). `consumers` is the
    /// number of consumers in the group. Groups without consumers are left out.
    /// With --db, replaces matching rows in the `consumer_groups` table instead.
    ConsumerGroups {
        #[command(flatten)]
        api: ApiArgs,

        /// App ID
        app_id: i64,

        /// Only consumer groups with this name (case-insensitive, * is a wildcard; repeat to match any)
        #[arg(long)]
        name: Vec<String>,

        /// Maximum number of consumer groups to return (default: all)
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        limit: Option<u64>,

        #[command(flatten)]
        db: DbArgs,
    },

    /// List endpoints of an app, ordered by path, then method
    ///
    /// Outputs newline-delimited JSON (one object per line).
    /// target_response_time_ms is null if the endpoint uses the app's target.
    /// With --db, replaces matching rows in the `endpoints` table instead.
    Endpoints {
        #[command(flatten)]
        api: ApiArgs,

        /// App ID
        app_id: i64,

        /// Only endpoints that exist in this environment (repeat to match any)
        #[arg(long)]
        env: Vec<String>,

        /// Only endpoints with this HTTP method (repeat or comma-separate to match any)
        #[arg(long, value_delimiter = ',')]
        method: Vec<String>,

        /// Only endpoints with this path (case-insensitive, * is a wildcard; repeat to match any)
        #[arg(long)]
        path: Vec<String>,

        /// Maximum number of endpoints to return (default: all)
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        limit: Option<u64>,

        #[command(flatten)]
        db: DbArgs,
    },

    /// List annotations of an app, newest first
    ///
    /// Annotations mark events such as releases at a point in time. env is null
    /// for annotations that apply to all environments.
    ///
    /// Outputs newline-delimited JSON (one object per line).
    /// With --db, replaces matching rows in the `annotations` table instead.
    Annotations {
        #[command(flatten)]
        api: ApiArgs,

        /// App ID
        app_id: i64,

        /// Only annotations of this environment, and annotations for all environments (repeat to match any)
        #[arg(long)]
        env: Vec<String>,

        /// Only annotations at or after this datetime (ISO 8601 or relative duration, e.g. 24h, 7d)
        #[arg(long)]
        since: Option<String>,

        /// Only annotations before this datetime (ISO 8601 or relative duration, e.g. 24h, 7d)
        #[arg(long)]
        until: Option<String>,

        /// Maximum number of annotations to return (default: all)
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        limit: Option<u64>,

        #[command(flatten)]
        db: DbArgs,
    },

    /// List alerts of an app, newest first
    ///
    /// Alerts are triggered by alert rules (type custom, with alert_rule_id), liveness
    /// checks (liveness_check_failed) and health checks (health_check_failed).
    /// resolved_at is null while an alert is ongoing.
    ///
    /// Outputs newline-delimited JSON (one object per line).
    /// With --db, replaces matching rows in the `alerts` table instead.
    Alerts {
        #[command(flatten)]
        api: ApiArgs,

        /// App ID
        app_id: i64,

        /// Only alerts of this environment (repeat to match any)
        #[arg(long)]
        env: Vec<String>,

        /// Only alerts of the alert rule with this ID (repeat to match any)
        #[arg(long)]
        alert_rule_id: Vec<i64>,

        /// Only alerts triggered at or after this datetime (ISO 8601 or relative duration, e.g. 24h, 7d)
        #[arg(long)]
        since: Option<String>,

        /// Only alerts triggered before this datetime (ISO 8601 or relative duration, e.g. 24h, 7d)
        #[arg(long)]
        until: Option<String>,

        /// Maximum number of alerts to return (default: all)
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        limit: Option<u64>,

        #[command(flatten)]
        db: DbArgs,
    },

    /// Retrieve aggregated metrics for an app
    ///
    /// Outputs newline-delimited JSON (one object per line).
    /// With --db, replaces the app's rows in the `metrics` table instead.
    ///
    /// Datetimes without a timezone are UTC.
    Metrics {
        #[command(flatten)]
        api: ApiArgs,

        /// App ID
        app_id: i64,

        /// Since datetime (ISO 8601 or relative duration, e.g. 24h, 7d)
        ///
        /// With CPU or memory metrics, or an interval shorter than PT30M, at most 31 days ago.
        #[arg(long)]
        since: String,

        /// Until datetime (ISO 8601 or relative duration, e.g. 24h, 7d; defaults to now)
        #[arg(long)]
        until: Option<String>,

        /// JSON array or comma-separated list of metric names to include
        ///
        /// Request metrics: requests, requests_per_minute, consumers, bytes_received,
        /// bytes_sent, request_size_avg, response_size_avg, client_errors, server_errors,
        /// error_rate, response_time_p50, response_time_p75, response_time_p90,
        /// response_time_p95, response_time_p99, apdex_satisfied, apdex_tolerated,
        /// apdex_frustrated, apdex_score.
        ///
        /// CPU and memory metrics: cpu_percent_avg, cpu_percent_min, cpu_percent_max,
        /// memory_rss_mb_avg, memory_rss_mb_min, memory_rss_mb_max. They can be combined
        /// with request metrics, but then env is the only field to group by and filter on.
        ///
        /// client_errors and error_rate leave out client errors marked as expected.
        #[arg(long)]
        metrics: String,

        /// Interval length as an ISO 8601 duration, to group by interval
        ///
        /// Available intervals: PT1M, PT2M, PT3M, PT5M, PT10M, PT15M, PT20M, PT30M,
        /// PT1H, PT2H, PT3H, PT6H, PT12H, P1D, P1W, P1M.
        /// When omitted, returns a single row per group for the entire time range.
        #[arg(long)]
        interval: Option<String>,

        /// JSON array or comma-separated list of field names to group by (in addition to time interval)
        ///
        /// Available fields: env, consumer_id, consumer_identifier, consumer_name,
        /// consumer_group, method, path, status_code, expected_error.
        #[arg(long)]
        group_by: Option<String>,

        /// JSON array of filter objects with "field", "op" and "value" keys, combined with AND
        ///
        /// Fields and operators:
        ///   env, method, path, consumer_identifier, consumer_name, consumer_group: eq, neq, in, not_in, like, not_like, ilike, not_ilike, contains, not_contains
        ///   status_code: eq, neq, gt, gte, lt, lte, in, not_in
        ///   consumer_id: eq, neq, in, not_in
        ///   expected_error: eq, neq, in, not_in (true or false)
        ///
        /// The consumer fields also accept is_null and is_not_null.
        ///
        /// in/not_in take an array. Omit "value" for is_null and is_not_null.
        /// like/ilike use % and _ wildcards; contains is case-insensitive. neq and
        /// the not_ operators also match rows where the field is null; add
        /// is_not_null on the same field to exclude them.
        ///
        /// Examples:
        ///   [{"field":"method","op":"eq","value":"GET"}]
        ///   [{"field":"status_code","op":"gte","value":400}]
        ///   [{"field":"consumer_identifier","op":"eq","value":"user@example.com"}]
        #[arg(long, verbatim_doc_comment)]
        filters: Option<String>,

        /// IANA timezone in which intervals begin and end (default: UTC)
        ///
        /// Example: America/New_York. Only affects interval boundaries.
        #[arg(long)]
        timezone: Option<String>,

        /// Metric to sort rows by, one of --metrics
        ///
        /// Without --interval, rows are sorted by the first metric by default,
        /// ascending for apdex_score and descending otherwise. Can't be combined
        /// with --interval, where rows are ordered by time.
        #[arg(long, conflicts_with = "interval")]
        sort_by: Option<String>,

        /// Sort direction (default: asc for apdex_score, desc otherwise)
        ///
        /// Without --sort-by, sorts by the first metric. Can't be combined with --interval.
        #[arg(long, value_parser = ["asc", "desc"], conflicts_with = "interval")]
        sort_direction: Option<String>,

        /// Maximum number of rows to return, applied after sorting (default and maximum: 1,000,000)
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..=1_000_000))]
        limit: Option<u64>,

        #[command(flatten)]
        db: DbArgs,

        /// Keep the app's stored rows in the `metrics` table instead of replacing them
        #[arg(long, requires = "db")]
        append: bool,
    },

    /// Retrieve request log data for an app, newest first
    ///
    /// Outputs newline-delimited JSON (one object per line).
    /// With --db, replaces matching rows in the `request_logs` table instead.
    RequestLogs {
        #[command(flatten)]
        api: ApiArgs,

        /// App ID
        app_id: i64,

        /// Since datetime (ISO 8601 or relative duration, e.g. 24h, 7d)
        ///
        /// Required unless filters contain a request_uuid eq/in lookup.
        /// Datetimes without a timezone are UTC.
        #[arg(long)]
        since: Option<String>,

        /// Until datetime (ISO 8601 or relative duration, e.g. 24h, 7d; defaults to now)
        #[arg(long)]
        until: Option<String>,

        /// JSON array or comma-separated list of field names to include
        ///
        /// Available fields: timestamp, request_uuid, env, method, path,
        /// url, consumer_id, consumer_identifier, consumer_name, consumer_group,
        /// request_headers, request_size_bytes, request_body_json, request_body_text,
        /// status_code, response_time_ms, response_headers, response_size_bytes,
        /// response_body_json, response_body_text, client_ip, client_country_iso_code,
        /// custom_attributes, exception_type, exception_message, exception_stacktrace,
        /// sentry_event_id, trace_id.
        ///
        /// Replaces the defaults. Always included: timestamp, request_uuid, method,
        /// url, trace_id and the --sort-by field.
        ///
        /// Defaults to timestamp, request_uuid, trace_id, env, method, path, url,
        /// consumer_identifier, request_size_bytes, status_code, response_time_ms,
        /// response_size_bytes, client_ip, client_country_iso_code.
        /// With --db, refetching replaces whole rows; omitted fields become null.
        ///
        /// request_body_text and response_body_text return the body as stored, or
        /// [BODY_TOO_LARGE] (over 50 KB) or [REDACTED] in its place.
        /// request_body_json and response_body_json return the same body only if
        /// it is valid JSON, and null otherwise; select them instead of the text
        /// fields to run SQL JSON functions on the body. custom_attributes is an
        /// object mapping attribute names to JSON values ({} when none are set).
        #[arg(long)]
        fields: Option<String>,

        /// JSON array of filter objects with "field", "op" and "value" keys, combined with AND
        ///
        /// Operators by field type:
        ///   int (request_size_bytes, status_code, response_time_ms, response_size_bytes): eq, neq, gt, gte, lt, lte, in, not_in
        ///   datetime (timestamp): eq, neq, gt, gte, lt, lte
        ///   ID (request_uuid, consumer_id, trace_id, sentry_event_id): eq, neq, in, not_in
        ///   headers (request_headers, response_headers): string operators, exists, not_exists
        ///   custom_attributes, request_body_json, response_body_json: operators of the value's type, exists, not_exists, is_null, is_not_null
        ///   string (all other fields): eq, neq, in, not_in, like, not_like, ilike, not_ilike, contains, not_contains
        ///
        /// String and ID fields except request_uuid, env, method and url also accept
        /// is_null and is_not_null.
        ///
        /// Headers, custom_attributes and JSON bodies require "key": the header name
        /// (any letter case), the case-sensitive attribute name, or a JSONPath to
        /// values in the body, such as $.customer.country or $.items[*].sku. A
        /// filter matches if any value of the key matches.
        ///
        /// in/not_in take an array. Omit "value" for exists, not_exists, is_null and
        /// is_not_null. like/ilike use % and _ wildcards; contains is
        /// case-insensitive.
        ///
        /// neq, not_in, not_like, not_ilike and not_contains match every row the
        /// positive operator doesn't, including rows where the field or key is
        /// missing or null. Add is_not_null on the same field, or exists on the same
        /// key, to exclude those rows.
        ///
        /// For custom_attributes and JSON bodies, eq, neq, in and not_in also
        /// compare values as text, so "42" matches 42. Other operators only match
        /// values of the same JSON type as the filter value. is_null matches a key
        /// holding JSON null; use not_exists for a missing key.
        ///
        /// Examples:
        ///   [{"field":"status_code","op":"gte","value":400}]
        ///   [{"field":"consumer_identifier","op":"eq","value":"user@example.com"}]
        ///   [{"field":"request_uuid","op":"eq","value":"6aa45b84-35a3-4fb9-b5ae-30f514babdcd"}]
        ///   [{"field":"request_headers","key":"content-type","op":"eq","value":"application/json"}]
        ///   [{"field":"custom_attributes","key":"tenant.id","op":"eq","value":"acme"}]
        ///   [{"field":"response_body_json","key":"$.error.code","op":"eq","value":"invalid_token"}]
        ///   [{"field":"response_body_text","op":"contains","value":"timeout"}]
        #[arg(long, verbatim_doc_comment)]
        filters: Option<String>,

        /// Field to sort by (default: timestamp)
        ///
        /// Available fields: timestamp, response_time_ms, request_size_bytes,
        /// response_size_bytes.
        #[arg(long)]
        sort_by: Option<String>,

        /// Sort direction (default: desc)
        #[arg(long, value_parser = ["asc", "desc"])]
        sort_direction: Option<String>,

        /// Approximate sample size (integer) or sample rate (float > 0 and <= 0.5)
        ///
        /// Pass an integer for size-based sampling (e.g. 1000 for ~1000 rows).
        /// Pass a float between 0 (exclusive) and 0.5 (inclusive) for rate-based
        /// sampling (e.g. 0.1 for ~10% of rows).
        #[arg(long)]
        sample: Option<String>,

        /// Maximum number of rows to return (1 to 1000000; default 1000000)
        ///
        /// Applied after sorting. Without --sort-by or --sort-direction, these are
        /// the newest rows in the time range.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..=1_000_000))]
        limit: Option<u64>,

        #[command(flatten)]
        db: DbArgs,
    },

    /// Get details for a specific request
    ///
    /// Outputs a JSON object with all fields of the request, including headers,
    /// bodies, exception, consumer and custom attributes, the application logs
    /// written while handling it and the spans of its trace (oldest first, at
    /// most 1,000). Use spans with a trace_id filter for all spans of a trace,
    /// and application-logs to search logs across requests.
    RequestDetails {
        #[command(flatten)]
        api: ApiArgs,

        /// App ID
        app_id: i64,

        /// Request UUID
        request_uuid: String,
    },

    /// Retrieve application logs for an app, newest first
    ///
    /// Outputs newline-delimited JSON (one log per line) with the logs the app
    /// wrote while handling requests, ordered by timestamp descending unless
    /// --sort-direction asc is given.
    ///
    /// With --db, replaces matching rows in the `application_logs` table instead.
    /// Omitted fields become null. Join request_logs by app_id and request_uuid,
    /// and spans by app_id, trace_id and span_id.
    ApplicationLogs {
        #[command(flatten)]
        api: ApiArgs,

        /// App ID
        app_id: i64,

        /// Since datetime (ISO 8601 or relative duration, e.g. 24h, 7d)
        ///
        /// Inclusive bound. Required unless filters contain a request_uuid eq/in
        /// lookup. Datetimes without a timezone are UTC.
        #[arg(long)]
        since: Option<String>,

        /// Until datetime (ISO 8601 or relative duration, e.g. 24h, 7d)
        ///
        /// Exclusive bound. Defaults to now, except for a request_uuid eq/in lookup
        /// without --since, which stays unbounded.
        #[arg(long)]
        until: Option<String>,

        /// JSON array or comma-separated list of field names to include
        ///
        /// Replaces the defaults. Always included: timestamp, log_id and
        /// request_uuid. An empty JSON array selects only these fields.
        ///
        /// Default fields:
        ///   timestamp: ISO 8601 UTC timestamp with millisecond precision
        ///   log_id: 16-character hex ID
        ///   request_uuid: ID of the request during which the app wrote the log
        ///   trace_id: 32-character hex ID of the request's trace, or null
        ///   span_id: 16-character hex ID of the span that wrote the log, or null
        ///   env: environment name
        ///   level: lowercase level as named by the language or framework, or null
        ///   message: log message
        ///
        /// Opt-in fields:
        ///   logger: logger name, or null
        ///   file: file that wrote the log, or null
        ///   line: line number in the file, or null
        #[arg(long, verbatim_doc_comment)]
        fields: Option<String>,

        /// JSON array of filter objects with "field", "op" and "value" keys, combined with AND
        ///
        /// Operators by field type:
        ///   string (env, level, logger, file, message): eq, neq, in, not_in, like, not_like, ilike, not_ilike, contains, not_contains
        ///   datetime (timestamp): eq, neq, gt, gte, lt, lte
        ///   int (line): eq, neq, gt, gte, lt, lte, in, not_in
        ///   ID (log_id, request_uuid, trace_id, span_id): eq, neq, in, not_in
        ///
        /// trace_id, span_id, level, logger, file and line also accept is_null and
        /// is_not_null.
        ///
        /// in/not_in take an array. Omit "value" for is_null and is_not_null.
        /// like/ilike use % and _ wildcards; contains is case-insensitive.
        ///
        /// neq, not_in, not_like, not_ilike and not_contains match every log the
        /// positive operator doesn't, including logs where the field is null. Add
        /// is_not_null on the same field to exclude those logs.
        ///
        /// Levels are not standardized: languages and frameworks name the same
        /// level differently (e.g. warn and warning). Use in to match all variants.
        ///
        /// Examples:
        ///   [{"field":"message","op":"contains","value":"payment declined"}]
        ///   [{"field":"level","op":"in","value":["warn","warning","error"]}]
        ///   [{"field":"logger","op":"like","value":"app.orders%"}]
        ///   [{"field":"request_uuid","op":"eq","value":"6aa45b84-35a3-4fb9-b5ae-30f514babdcd"}]
        #[arg(long, verbatim_doc_comment)]
        filters: Option<String>,

        /// Field to sort by (default: timestamp)
        ///
        /// Available fields: timestamp.
        #[arg(long)]
        sort_by: Option<String>,

        /// Sort direction (default: desc)
        #[arg(long, value_parser = ["asc", "desc"])]
        sort_direction: Option<String>,

        /// Approximate sample size (integer) or sample rate (float > 0 and <= 0.5)
        ///
        /// Pass an integer for size-based sampling (e.g. 1000 for ~1000 logs).
        /// Pass a float between 0 (exclusive) and 0.5 (inclusive) for rate-based
        /// sampling (e.g. 0.1 for ~10% of logs).
        #[arg(long)]
        sample: Option<String>,

        /// Maximum number of logs to return (1 to 1000000; default 1000000)
        ///
        /// Applied after sorting. Without --sort-direction, these are the newest
        /// logs in the time range.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..=1_000_000))]
        limit: Option<u64>,

        #[command(flatten)]
        db: DbArgs,
    },

    /// Retrieve trace spans for an app, newest first
    ///
    /// Outputs newline-delimited JSON (one span per line), ordered by start time
    /// descending unless --sort-by or --sort-direction is given. Use
    /// --sort-direction asc to read a trace in order. Filters select individual
    /// spans, not complete traces. Sampling, limits and time bounds can leave
    /// traces incomplete. Matching request logs need not exist. To expand a
    /// discovered trace, fetch its trace ID without discovery filters, sampling or
    /// unnecessary time bounds.
    ///
    /// With --db, replaces matching rows in the `spans` table instead. Omitted
    /// fields become null. Join request_logs by app_id and trace_id.
    #[command(alias = "traces")]
    Spans {
        #[command(flatten)]
        api: ApiArgs,

        /// App ID
        app_id: i64,

        /// Since datetime (ISO 8601 or relative duration, e.g. 24h, 7d)
        ///
        /// Inclusive span start time bound. Required unless filters contain a
        /// trace_id eq/in lookup. Datetimes without a timezone are UTC.
        #[arg(long)]
        since: Option<String>,

        /// Until datetime (ISO 8601 or relative duration, e.g. 24h, 7d)
        ///
        /// Exclusive span start time bound. Defaults to now, except for a trace_id
        /// eq/in lookup without --since, which stays unbounded.
        #[arg(long)]
        until: Option<String>,

        /// JSON array or comma-separated list of field names to include
        ///
        /// Replaces the defaults. Always included: trace_id, span_id, start_time and
        /// the --sort-by field. An empty JSON array selects only these fields.
        ///
        /// Default fields:
        ///   trace_id: 32-character hex ID
        ///   span_id: 16-character hex ID
        ///   parent_span_id: 16-character hex ID, or null for no parent
        ///   env: environment name
        ///   name: span operation name
        ///   kind: UNSPECIFIED, INTERNAL, SERVER, CLIENT, PRODUCER, CONSUMER
        ///   status: UNSET, OK, ERROR
        ///   start_time: ISO 8601 UTC timestamp with nanosecond precision
        ///   end_time: ISO 8601 UTC timestamp with nanosecond precision
        ///   duration_ns: int64 nanoseconds (1000000 ns = 1 ms)
        ///
        /// Opt-in fields:
        ///   attributes: object mapping attribute names to JSON values
        ///   events: array of {timestamp, name, attributes}; timestamps have nanosecond precision
        ///   scope_name: instrumentation scope name, or null
        ///   scope_version: instrumentation scope version, or null
        ///
        /// Selected empty attributes/events are {} and [], not null. Output IDs
        /// are lowercase hex. In the database, start_time and end_time are
        /// TIMESTAMP_NS values in UTC, without a timezone.
        #[arg(long, verbatim_doc_comment)]
        fields: Option<String>,

        /// JSON array of filter objects with "field", "op" and "value" keys, combined with AND
        ///
        /// Operators by field type:
        ///   string (env, name, scope_name, scope_version): eq, neq, in, not_in, like, not_like, ilike, not_ilike, contains, not_contains
        ///   datetime (start_time, end_time): eq, neq, gt, gte, lt, lte (ISO 8601 timestamps)
        ///   int (duration_ns): eq, neq, gt, gte, lt, lte, in, not_in
        ///   enum (kind, status), ID (trace_id, span_id, parent_span_id): eq, neq, in, not_in
        ///   attributes, events: operators of the attribute value's type, exists, not_exists, is_null, is_not_null
        ///
        /// parent_span_id, scope_name and scope_version also accept is_null and
        /// is_not_null. attributes and events require "key" (the case-sensitive
        /// attribute name).
        ///
        /// in/not_in take an array. Omit "value" for exists, not_exists, is_null and
        /// is_not_null. like/ilike use % and _ wildcards; contains is
        /// case-insensitive.
        ///
        /// neq, not_in, not_like, not_ilike and not_contains match every span the
        /// positive operator doesn't, including spans where the field or key is
        /// missing or null. Add is_not_null on the same field, or exists on the same
        /// key, to exclude those spans.
        ///
        /// For attributes and events, eq, neq, in and not_in also compare values as
        /// text, so "42" matches 42. Other operators only match values of the same
        /// JSON type as the filter value. is_null matches a key holding JSON null;
        /// use not_exists for a missing key.
        ///
        /// An events filter matches if any event of the span matches, and separate
        /// filters may match different events. With neq, not_exists and the other
        /// not_ operators, it matches if no event matches.
        ///
        /// Examples:
        ///   [{"field":"trace_id","op":"eq","value":"0123456789abcdef0123456789abcdef"}]
        ///   [{"field":"duration_ns","op":"gte","value":100000000}]
        ///   [{"field":"start_time","op":"gte","value":"2026-01-01T00:00:00.000000001Z"}]
        ///   [{"field":"attributes","key":"db.system","op":"eq","value":"postgresql"}]
        ///   [{"field":"events","key":"exception.type","op":"exists"}]
        #[arg(long, verbatim_doc_comment)]
        filters: Option<String>,

        /// Field to sort by (default: start_time)
        ///
        /// Available fields: start_time, end_time, duration_ns.
        #[arg(long)]
        sort_by: Option<String>,

        /// Sort direction (default: desc)
        #[arg(long, value_parser = ["asc", "desc"])]
        sort_direction: Option<String>,

        /// Approximate sample size (integer) or sample rate (float > 0 and <= 0.5)
        ///
        /// Integer counts (e.g. 1000) and float rates (e.g. 0.1) sample individual
        /// spans, not whole traces. The limit still applies after sampling.
        #[arg(long)]
        sample: Option<String>,

        /// Maximum number of spans to return (1 to 1000000; default 1000000)
        ///
        /// Applied after sorting. Without --sort-by or --sort-direction, these are
        /// the newest spans in the time range.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..=1_000_000))]
        limit: Option<u64>,

        #[command(flatten)]
        db: DbArgs,
    },

    /// Run a SQL query against local DuckDB
    ///
    /// Available tables: apps, app_envs, consumers, consumer_groups, endpoints,
    /// annotations, alerts, metrics, request_logs, application_logs, spans.
    Sql {
        /// SQL query to execute (reads from stdin if omitted)
        #[arg(allow_hyphen_values = true)]
        query: Option<String>,

        /// Path to DuckDB database file
        ///
        /// Defaults to ~/.apitally/data.duckdb.
        #[arg(long)]
        db: Option<PathBuf>,
    },

    /// Drop and recreate the CLI's tables in the local DuckDB database
    ResetDb {
        /// Path to DuckDB database file
        ///
        /// Defaults to ~/.apitally/data.duckdb.
        #[arg(long)]
        db: Option<PathBuf>,
    },
}

fn main() {
    let cli = Cli::parse();
    if let Err(err) = run(cli) {
        // The reader of stdout stopped early, e.g. `| head`, which is not a failure.
        if is_broken_pipe(&err) {
            std::process::exit(0);
        }
        utils::print_message(format!("{} {err:#}", utils::ansi("1;31", "error:")));
        std::process::exit(exit_code(&err));
    }
}

fn is_broken_pipe(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        // serde_json::Error doesn't have the io::Error it wraps in its source chain.
        let kind = cause
            .downcast_ref::<std::io::Error>()
            .map(std::io::Error::kind)
            .or_else(|| cause.downcast_ref::<serde_json::Error>()?.io_error_kind());
        kind == Some(std::io::ErrorKind::BrokenPipe)
    })
}

fn exit_code(err: &anyhow::Error) -> i32 {
    for cause in err.chain() {
        // io::Error skips the wrapped error itself in its source chain.
        let cli_err = cause.downcast_ref::<CliError>().or_else(|| {
            cause
                .downcast_ref::<std::io::Error>()?
                .get_ref()?
                .downcast_ref::<CliError>()
        });
        if let Some(cli_err) = cli_err {
            return match cli_err {
                CliError::Auth(_) => 3,
                CliError::Input(_) => 4,
                CliError::Api(_) => 5,
            };
        }
    }
    1
}

fn run(cli: Cli) -> Result<()> {
    let stdout = std::io::stdout().lock();
    match cli.command {
        Command::Auth { api } => auth::run(api.api_key, api.api_base_url, &auth::auth_file_path()?),
        Command::Whoami { api } => {
            whoami::run(api.api_key.as_deref(), api.api_base_url.as_deref(), stdout)
        }
        Command::Apps { api, db } => apps::run(
            utils::resolve_db(db.db)?.as_deref(),
            api.api_key.as_deref(),
            api.api_base_url.as_deref(),
            stdout,
        ),
        Command::Consumers {
            api,
            app_id,
            id,
            identifier,
            name,
            group,
            requests_since,
            limit,
            db,
        } => consumers::run(
            app_id,
            &id,
            &identifier,
            &name,
            &group,
            requests_since.as_deref(),
            limit,
            utils::resolve_db(db.db)?.as_deref(),
            api.api_key.as_deref(),
            api.api_base_url.as_deref(),
            stdout,
        ),
        Command::ConsumerGroups {
            api,
            app_id,
            name,
            limit,
            db,
        } => consumer_groups::run(
            app_id,
            &name,
            limit,
            utils::resolve_db(db.db)?.as_deref(),
            api.api_key.as_deref(),
            api.api_base_url.as_deref(),
            stdout,
        ),
        Command::Endpoints {
            api,
            app_id,
            env,
            method,
            path,
            limit,
            db,
        } => endpoints::run(
            app_id,
            &env,
            &method,
            &path,
            limit,
            utils::resolve_db(db.db)?.as_deref(),
            api.api_key.as_deref(),
            api.api_base_url.as_deref(),
            stdout,
        ),
        Command::Annotations {
            api,
            app_id,
            env,
            since,
            until,
            limit,
            db,
        } => annotations::run(
            app_id,
            &env,
            since.as_deref(),
            until.as_deref(),
            limit,
            utils::resolve_db(db.db)?.as_deref(),
            api.api_key.as_deref(),
            api.api_base_url.as_deref(),
            stdout,
        ),
        Command::Alerts {
            api,
            app_id,
            env,
            alert_rule_id,
            since,
            until,
            limit,
            db,
        } => alerts::run(
            app_id,
            &env,
            &alert_rule_id,
            since.as_deref(),
            until.as_deref(),
            limit,
            utils::resolve_db(db.db)?.as_deref(),
            api.api_key.as_deref(),
            api.api_base_url.as_deref(),
            stdout,
        ),
        Command::Metrics {
            api,
            app_id,
            since,
            until,
            metrics,
            interval,
            group_by,
            filters,
            timezone,
            sort_by,
            sort_direction,
            limit,
            db,
            append,
        } => metrics::run(
            app_id,
            &since,
            until.as_deref(),
            &metrics,
            interval.as_deref(),
            group_by.as_deref(),
            filters.as_deref(),
            timezone.as_deref(),
            sort_by.as_deref(),
            sort_direction.as_deref(),
            limit,
            utils::resolve_db(db.db)?.as_deref(),
            append,
            api.api_key.as_deref(),
            api.api_base_url.as_deref(),
            stdout,
        ),
        Command::RequestLogs {
            api,
            app_id,
            since,
            until,
            fields,
            filters,
            sort_by,
            sort_direction,
            sample,
            limit,
            db,
        } => request_logs::run(
            app_id,
            since.as_deref(),
            until.as_deref(),
            fields.as_deref(),
            filters.as_deref(),
            sort_by.as_deref(),
            sort_direction.as_deref(),
            sample.as_deref(),
            limit,
            utils::resolve_db(db.db)?.as_deref(),
            api.api_key.as_deref(),
            api.api_base_url.as_deref(),
            stdout,
        ),
        Command::RequestDetails {
            api,
            app_id,
            request_uuid,
        } => request_details::run(
            app_id,
            &request_uuid,
            api.api_key.as_deref(),
            api.api_base_url.as_deref(),
            stdout,
        ),
        Command::ApplicationLogs {
            api,
            app_id,
            since,
            until,
            fields,
            filters,
            sort_by,
            sort_direction,
            sample,
            limit,
            db,
        } => application_logs::run(
            app_id,
            since.as_deref(),
            until.as_deref(),
            fields.as_deref(),
            filters.as_deref(),
            sort_by.as_deref(),
            sort_direction.as_deref(),
            sample.as_deref(),
            limit,
            utils::resolve_db(db.db)?.as_deref(),
            api.api_key.as_deref(),
            api.api_base_url.as_deref(),
            stdout,
        ),
        Command::Spans {
            api,
            app_id,
            since,
            until,
            fields,
            filters,
            sort_by,
            sort_direction,
            sample,
            limit,
            db,
        } => spans::run(
            app_id,
            since.as_deref(),
            until.as_deref(),
            fields.as_deref(),
            filters.as_deref(),
            sort_by.as_deref(),
            sort_direction.as_deref(),
            sample.as_deref(),
            limit,
            utils::resolve_db(db.db)?.as_deref(),
            api.api_key.as_deref(),
            api.api_base_url.as_deref(),
            stdout,
        ),
        Command::Sql { query, db } => {
            let db = db.map_or_else(utils::default_db_path, Ok)?;
            let query = match query {
                Some(q) => q,
                None => {
                    let mut buf = String::new();
                    std::io::stdin().read_to_string(&mut buf)?;
                    buf
                }
            };
            sql::run(&query, &db, stdout)
        }
        Command::ResetDb { db } => {
            let db = db.map_or_else(utils::default_db_path, Ok)?;
            reset_db::run(&db)
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn test_exit_code() {
        // Each CliError variant maps to a specific exit code
        assert_eq!(exit_code(&utils::auth_err("test")), 3);
        assert_eq!(exit_code(&utils::input_err("test")), 4);
        assert_eq!(exit_code(&utils::api_err("test")), 5);

        // Non-CliError falls back to 1
        assert_eq!(exit_code(&anyhow::anyhow!("generic")), 1);
        assert_eq!(exit_code(&std::io::Error::other("write failed").into()), 1);
    }

    #[test]
    fn test_is_broken_pipe() {
        struct ClosedPipe;
        impl std::io::Write for ClosedPipe {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let io_err = std::io::Write::write_all(&mut ClosedPipe, b"row").unwrap_err();
        assert!(is_broken_pipe(&io_err.into()));
        let json_err = serde_json::to_writer(ClosedPipe, "row").unwrap_err();
        assert!(is_broken_pipe(&json_err.into()));
        assert!(!is_broken_pipe(&utils::api_err("test")));
    }

    #[test]
    fn test_cli_parsing() {
        // Missing required args should fail
        for args in [
            &["apitally"][..],
            &["apitally", "consumers"],
            &["apitally", "consumer-groups"],
            &["apitally", "endpoints"],
            &["apitally", "annotations"],
            &["apitally", "alerts"],
            &["apitally", "metrics", "42"],
            &["apitally", "metrics", "42", "--since", "2025-01-01"],
            &["apitally", "request-details", "42"],
            &["apitally", "spans"],
            &["apitally", "sql", "SELECT 1", "--db"],
            // Invalid values
            &["apitally", "consumers", "42", "--limit", "0"],
            &["apitally", "request-logs", "42", "--sort-direction", "up"],
            &["apitally", "spans", "42", "--sort-direction", "ASC"],
            &[
                "apitally",
                "metrics",
                "42",
                "--since",
                "7d",
                "--metrics",
                "requests",
                "--sort-direction",
                "down",
            ],
            // Removed options
            &["apitally", "request-details", "42", "abc", "--db"],
        ] {
            assert!(Cli::try_parse_from(args).is_err(), "{args:?}");
        }

        // Valid subcommands should parse correctly
        assert!(matches!(
            Cli::try_parse_from(["apitally", "auth"]).unwrap().command,
            Command::Auth { .. }
        ));
        assert!(matches!(
            Cli::try_parse_from(["apitally", "whoami"]).unwrap().command,
            Command::Whoami { .. }
        ));
        assert!(matches!(
            Cli::try_parse_from(["apitally", "apps"]).unwrap().command,
            Command::Apps {
                db: DbArgs { db: None },
                ..
            }
        ));
        assert!(matches!(
            Cli::try_parse_from([
                "apitally", "consumers", "42", "--id", "1", "--id", "2", "--name", "Doe, J*",
                "--requests-since", "7d", "--limit", "10"
            ])
            .unwrap()
            .command,
            Command::Consumers { app_id: 42, ref id, ref name, limit: Some(10), .. }
                if id == &[1, 2] && name == &["Doe, J*"]
        ));
        assert!(matches!(
            Cli::try_parse_from(["apitally", "consumer-groups", "42", "--name", "Pro"])
                .unwrap()
                .command,
            Command::ConsumerGroups { app_id: 42, .. }
        ));
        assert!(matches!(
            Cli::try_parse_from([
                "apitally", "endpoints", "42", "--method", "GET,POST", "--method", "PUT",
                "--path", "/a,b"
            ])
            .unwrap()
            .command,
            Command::Endpoints { app_id: 42, ref method, ref path, .. }
                if method == &["GET", "POST", "PUT"] && path == &["/a,b"]
        ));
        assert!(matches!(
            Cli::try_parse_from([
                "apitally",
                "annotations",
                "42",
                "--env",
                "prod",
                "--since",
                "30d"
            ])
            .unwrap()
            .command,
            Command::Annotations { app_id: 42, .. }
        ));
        assert!(matches!(
            Cli::try_parse_from(["apitally", "alerts", "42", "--alert-rule-id", "64"])
                .unwrap()
                .command,
            Command::Alerts { app_id: 42, ref alert_rule_id, .. } if alert_rule_id == &[64]
        ));
        assert!(matches!(
            Cli::try_parse_from([
                "apitally",
                "metrics",
                "42",
                "--since",
                "2025-01-01",
                "--metrics",
                r#"["requests","error_rate"]"#,
                "--sort-direction",
                "asc",
                "--limit",
                "10"
            ])
            .unwrap()
            .command,
            Command::Metrics {
                app_id: 42,
                limit: Some(10),
                ..
            }
        ));
        assert!(matches!(
            Cli::try_parse_from(["apitally", "request-logs", "42", "--since", "2025-01-01"])
                .unwrap()
                .command,
            Command::RequestLogs { app_id: 42, .. }
        ));
        assert!(matches!(
            Cli::try_parse_from([
                "apitally",
                "request-details",
                "42",
                "f328bb2a-93e1-4c4a-a263-47be6a1bcb15"
            ])
            .unwrap()
            .command,
            Command::RequestDetails {
                app_id: 42,
                ref request_uuid,
                ..
            } if request_uuid == "f328bb2a-93e1-4c4a-a263-47be6a1bcb15"
        ));
        assert!(matches!(
            Cli::try_parse_from(["apitally", "application-logs", "42", "--since", "24h"])
                .unwrap()
                .command,
            Command::ApplicationLogs {
                app_id: 42,
                since: Some(_),
                ..
            }
        ));
        // traces is a hidden alias of spans
        for name in ["spans", "traces"] {
            assert!(matches!(
                Cli::try_parse_from([
                    "apitally",
                    name,
                    "42",
                    "--since",
                    "24h",
                    "--sort-direction",
                    "asc"
                ])
                .unwrap()
                .command,
                Command::Spans {
                    app_id: 42,
                    since: Some(_),
                    ..
                }
            ));
        }
        assert!(matches!(
            Cli::try_parse_from(["apitally", "spans", "42"])
                .unwrap()
                .command,
            Command::Spans {
                app_id: 42,
                since: None,
                until: None,
                ..
            }
        ));
        let help = Cli::command().render_help().to_string();
        assert!(help.contains("spans") && !help.contains("traces"), "{help}");
        assert!(matches!(
            Cli::try_parse_from(["apitally", "sql", "--db", "test.duckdb"])
                .unwrap()
                .command,
            Command::Sql { query: None, .. }
        ));
        assert!(matches!(
            Cli::try_parse_from(["apitally", "sql", "SELECT 1"])
                .unwrap()
                .command,
            Command::Sql { db: None, .. }
        ));
        assert!(matches!(
            Cli::try_parse_from(["apitally", "sql", "-- comment\nSELECT 1"])
                .unwrap()
                .command,
            Command::Sql { query: Some(_), .. }
        ));
        assert!(matches!(
            Cli::try_parse_from(["apitally", "reset-db"])
                .unwrap()
                .command,
            Command::ResetDb { db: None }
        ));
        assert!(matches!(
            Cli::try_parse_from(["apitally", "reset-db", "--db", "test.duckdb"])
                .unwrap()
                .command,
            Command::ResetDb { db: Some(_) }
        ));

        // --db without a value should parse to Some(None)
        assert!(matches!(
            Cli::try_parse_from(["apitally", "apps", "--db"])
                .unwrap()
                .command,
            Command::Apps {
                db: DbArgs { db: Some(None) },
                ..
            }
        ));
    }
}
