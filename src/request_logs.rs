use std::io;
use std::path::Path;

use anyhow::Result;
use duckdb::arrow::ipc::reader::StreamReader;
use duckdb::vtab::arrow::{ArrowBatchRegistration, ArrowVTab};

use crate::auth::{resolve_api_base_url, resolve_api_key};
use crate::utils::{
    ARROW_MEDIA_TYPE, ArrowBodyReader, NDJSON_MEDIA_TYPE, TableDefinition, api_post, ensure_table,
    input_err, open_db, parse_string_list, resolve_relative_datetime, staging_insert_sql,
};

const DEFAULT_FIELDS: [&str; 14] = [
    "timestamp",
    "request_uuid",
    "trace_id",
    "env",
    "method",
    "path",
    "url",
    "consumer_identifier",
    "request_size_bytes",
    "status_code",
    "response_time_ms",
    "response_size_bytes",
    "client_ip",
    "client_country_iso_code",
];

pub(crate) const REQUEST_LOGS_TABLE: TableDefinition = TableDefinition {
    name: "request_logs",
    create_sql: "CREATE TABLE request_logs (
        app_id INTEGER NOT NULL,
        timestamp TIMESTAMPTZ NOT NULL,
        request_uuid VARCHAR NOT NULL,
        trace_id VARCHAR,
        env VARCHAR,
        method VARCHAR NOT NULL,
        path VARCHAR,
        url VARCHAR NOT NULL,
        consumer_id INTEGER,
        consumer_identifier VARCHAR,
        consumer_name VARCHAR,
        consumer_group VARCHAR,
        request_headers STRUCT(name VARCHAR, value VARCHAR)[],
        request_size_bytes BIGINT,
        request_body_json JSON,
        request_body_text VARCHAR,
        status_code INTEGER,
        response_time_ms INTEGER,
        response_headers STRUCT(name VARCHAR, value VARCHAR)[],
        response_size_bytes BIGINT,
        response_body_json JSON,
        response_body_text VARCHAR,
        client_ip VARCHAR,
        client_country_iso_code VARCHAR,
        custom_attributes JSON,
        exception_type VARCHAR,
        exception_message VARCHAR,
        exception_stacktrace VARCHAR,
        sentry_event_id VARCHAR,
        UNIQUE (app_id, request_uuid)
    )",
    refetchable: false,
};

#[allow(clippy::too_many_arguments)]
pub fn run(
    app_id: i64,
    since: Option<&str>,
    until: Option<&str>,
    fields: Option<&str>,
    filters: Option<&str>,
    sort_by: Option<&str>,
    sort_direction: Option<&str>,
    sample: Option<&str>,
    limit: Option<i64>,
    db: Option<&Path>,
    api_key: Option<&str>,
    api_base_url: Option<&str>,
    mut writer: impl io::Write,
) -> Result<()> {
    let api_key = resolve_api_key(api_key)?;
    let api_base_url = resolve_api_base_url(api_base_url);
    let db = db.map(|p| open_db(p).map(|c| (p, c))).transpose()?;
    if let Some((_, conn)) = &db {
        ensure_table(conn, &REQUEST_LOGS_TABLE)?;
    }

    let mut body = serde_json::json!({});
    if let Some(since) = since {
        body["since"] = resolve_relative_datetime(since).into();
    }
    if let Some(until) = until {
        body["until"] = resolve_relative_datetime(until).into();
    }
    body["fields"] = match fields {
        Some(fields) => parse_string_list(fields)
            .map_err(|e| input_err(format!("invalid JSON for --fields: {e}")))?,
        None => DEFAULT_FIELDS.as_slice().into(),
    };
    if let Some(filters) = filters {
        let filters_value: serde_json::Value = serde_json::from_str(filters)
            .map_err(|e| input_err(format!("invalid JSON for --filters: {e}")))?;
        body["filters"] = filters_value;
    }
    if let Some(sort_by) = sort_by {
        body["sort_by"]["field"] = sort_by.into();
    }
    if let Some(sort_direction) = sort_direction {
        body["sort_by"]["direction"] = sort_direction.into();
    }
    if let Some(sample) = sample {
        if let Ok(n) = sample.parse::<i64>() {
            if n < 1 {
                return Err(input_err("--sample as integer must be greater than 0"));
            }
            body["sample"] = serde_json::json!(n);
        } else if let Ok(f) = sample.parse::<f64>() {
            if !f.is_finite() || f <= 0.0 || f > 0.5 {
                return Err(input_err(
                    "--sample as float must be between 0 (exclusive) and 0.5 (inclusive)",
                ));
            }
            body["sample"] = serde_json::json!(f);
        } else {
            return Err(input_err("--sample must be an integer or float"));
        }
    }
    if let Some(limit) = limit {
        body["limit"] = serde_json::json!(limit);
    }
    let url = format!("{api_base_url}/v2/apps/{app_id}/request-logs");
    let accept = if db.is_some() {
        ARROW_MEDIA_TYPE
    } else {
        NDJSON_MEDIA_TYPE
    };
    let response = api_post(&url, &api_key, accept, &body)?;

    let Some((db_path, conn)) = &db else {
        io::copy(&mut response.into_body().into_reader(), &mut writer)?;
        return Ok(());
    };
    conn.register_table_function::<ArrowVTab>("arrow")?;
    let reader = StreamReader::try_new(ArrowBodyReader(response.into_body().into_reader()), None)?;
    let insert_sql = staging_insert_sql(
        conn,
        "request_logs",
        "request_logs_staging",
        &reader.schema(),
        app_id,
    )?;
    // Arrow IPC serializes header tuples as structs with fields "1" and "2", so the staging table
    // uses those names to accept the Arrow data. The final INSERT renames them to "name" and "value".
    conn.execute_batch(
        "CREATE TEMPORARY TABLE request_logs_staging AS \
         SELECT * EXCLUDE (request_headers, response_headers) FROM request_logs LIMIT 0; \
         ALTER TABLE request_logs_staging ADD COLUMN request_headers STRUCT(\"1\" VARCHAR, \"2\" VARCHAR)[]; \
         ALTER TABLE request_logs_staging ADD COLUMN response_headers STRUCT(\"1\" VARCHAR, \"2\" VARCHAR)[];",
    )?;

    let mut total = 0usize;
    eprint!(
        "0 request logs written to table 'request_logs' in {}...",
        db_path.display()
    );
    for batch in reader {
        let batch = batch?;
        total += batch.num_rows();
        conn.execute(&insert_sql, [&ArrowBatchRegistration::new(batch)])?;
        eprint!(
            "\r{total} request logs written to table 'request_logs' in {}...",
            db_path.display()
        );
    }

    conn.execute_batch(
        "INSERT OR REPLACE INTO request_logs BY NAME \
         SELECT * REPLACE (\
             [{'name': s.\"1\", 'value': s.\"2\"} FOR s IN request_headers] AS request_headers, \
             [{'name': s.\"1\", 'value': s.\"2\"} FOR s IN response_headers] AS response_headers \
         ) FROM request_logs_staging; \
         DROP TABLE request_logs_staging;",
    )?;
    eprintln!("\nDone.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use duckdb::arrow::array::{ListArray, StringArray, StructArray, TimestampMillisecondArray};
    use duckdb::arrow::datatypes::{DataType, Field, Fields, Schema, TimeUnit};
    use duckdb::arrow::ipc::writer::StreamWriter;
    use duckdb::arrow::record_batch::RecordBatch;

    use super::*;
    use crate::utils::open_db;
    use crate::utils::test_utils::{parse_ndjson, temp_db};

    fn sample_request_logs_ndjson() -> &'static str {
        "{\"timestamp\":\"2025-01-01T00:00:00Z\",\"request_uuid\":\"abc\",\"method\":\"GET\",\"url\":\"https://api.example.com/test\",\"status_code\":200,\"trace_id\":\"0123456789abcdef0123456789abcdef\"}\n\
         {\"timestamp\":\"2025-01-01T00:01:00Z\",\"request_uuid\":\"def\",\"method\":\"POST\",\"url\":\"https://api.example.com/test2\",\"status_code\":201,\"trace_id\":null}\n"
    }

    fn sample_request_logs_batch() -> RecordBatch {
        const ROW_COUNT: usize = 2049;
        let header_fields = Fields::from(vec![
            Field::new("1", DataType::Utf8, false),
            Field::new("2", DataType::Utf8, false),
        ]);
        let header_struct_type = DataType::Struct(header_fields.clone());
        let headers_list_type =
            DataType::List(Arc::new(Field::new_list_field(header_struct_type, true)));
        let schema = Arc::new(Schema::new(vec![
            Field::new(
                "timestamp",
                DataType::Timestamp(TimeUnit::Millisecond, Some("UTC".into())),
                false,
            ),
            Field::new("request_uuid", DataType::Utf8, false),
            Field::new("method", DataType::Utf8, false),
            Field::new("url", DataType::Utf8, false),
            Field::new("trace_id", DataType::Utf8, true),
            Field::new("request_headers", headers_list_type.clone(), true),
            Field::new("custom_attributes", DataType::Utf8, false),
            Field::new("consumer_identifier", DataType::Utf8, true),
            Field::new("consumer_name", DataType::Utf8, true),
            Field::new("consumer_group", DataType::Utf8, true),
            Field::new("request_body_text", DataType::Utf8, true),
            Field::new("response_body_text", DataType::Utf8, true),
        ]));
        let headers_struct = StructArray::from(vec![
            (
                Arc::new(Field::new("1", DataType::Utf8, false)),
                Arc::new(StringArray::from(vec!["x-request-id"; ROW_COUNT])) as _,
            ),
            (
                Arc::new(Field::new("2", DataType::Utf8, false)),
                Arc::new(StringArray::from_iter_values(
                    (0..ROW_COUNT).map(|i| format!("abc-{i}")),
                )) as _,
            ),
        ]);
        let headers_list = ListArray::new(
            Arc::new(Field::new_list_field(DataType::Struct(header_fields), true)),
            duckdb::arrow::buffer::OffsetBuffer::from_lengths(std::iter::repeat_n(1, ROW_COUNT)),
            Arc::new(headers_struct),
            None,
        );
        RecordBatch::try_new(
            schema,
            vec![
                Arc::new(
                    TimestampMillisecondArray::from(vec![1_735_689_600_000i64; ROW_COUNT])
                        .with_timezone("UTC"),
                ),
                Arc::new(StringArray::from_iter_values(
                    (0..ROW_COUNT).map(|i| format!("abc-{i}")),
                )),
                Arc::new(StringArray::from(vec!["GET"; ROW_COUNT])),
                Arc::new(StringArray::from(vec![
                    "https://api.example.com/test";
                    ROW_COUNT
                ])),
                Arc::new(StringArray::from(vec![
                    "0123456789abcdef0123456789abcdef";
                    ROW_COUNT
                ])),
                Arc::new(headers_list),
                Arc::new(StringArray::from(vec![
                    r#"{"tenant.id":"acme","cart.item_count":3}"#;
                    ROW_COUNT
                ])),
                Arc::new(StringArray::from(vec!["bob@example.com"; ROW_COUNT])),
                Arc::new(StringArray::from(vec!["Bob"; ROW_COUNT])),
                Arc::new(StringArray::from(vec!["Admins"; ROW_COUNT])),
                Arc::new(StringArray::from(vec!["a=1"; ROW_COUNT])),
                Arc::new(StringArray::from(vec!["OK"; ROW_COUNT])),
            ],
        )
        .unwrap()
    }

    fn arrow_ipc(batch: &RecordBatch) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut writer = StreamWriter::try_new(&mut buf, &batch.schema()).unwrap();
        writer.write(batch).unwrap();
        writer.finish().unwrap();
        buf
    }

    #[test]
    fn test_run_ndjson() {
        let mut server = mockito::Server::new();
        let rate_limited = server
            .mock("POST", "/v2/apps/1/request-logs")
            .with_status(429)
            .with_header("Retry-After", "0")
            .expect(1)
            .create();
        let mock = server
            .mock("POST", "/v2/apps/1/request-logs")
            .match_header("authorization", "Bearer test-key")
            .match_header("accept", NDJSON_MEDIA_TYPE)
            .match_body(mockito::Matcher::Json(serde_json::json!({
                "since": "2025-01-01",
                "until": "2025-01-02",
                "fields": ["method", "url", "status_code"],
                "filters": [{"field": "status_code", "op": "gte", "value": 500}],
                "limit": 10,
            })))
            .with_body(sample_request_logs_ndjson())
            .create();

        let mut buf = Vec::new();
        run(
            1,
            Some("2025-01-01"),
            Some("2025-01-02"),
            Some(r#"["method","url","status_code"]"#),
            Some(r#"[{"field":"status_code","op":"gte","value":500}]"#),
            None,
            None,
            None,
            Some(10),
            None,
            Some("test-key"),
            Some(&server.url()),
            &mut buf,
        )
        .unwrap();
        rate_limited.assert();
        mock.assert();

        let rows = parse_ndjson(&buf);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["method"], "GET");
        assert_eq!(rows[0]["status_code"], 200);
        assert_eq!(rows[1]["method"], "POST");
        assert_eq!(rows[1]["url"], "https://api.example.com/test2");
        assert_eq!(rows[0]["trace_id"], "0123456789abcdef0123456789abcdef");
        assert!(rows[1]["trace_id"].is_null());
    }

    #[test]
    fn test_run_ndjson_with_sample() {
        for (sample, expected_json) in
            [("500", r#"{"sample":500}"#), ("0.25", r#"{"sample":0.25}"#)]
        {
            let mut server = mockito::Server::new();
            let mock = server
                .mock("POST", "/v2/apps/1/request-logs")
                .match_body(mockito::Matcher::PartialJsonString(expected_json.into()))
                .with_status(200)
                .with_body(sample_request_logs_ndjson())
                .create();

            run(
                1,
                Some("2025-01-01"),
                None,
                None,
                None,
                None,
                None,
                Some(sample),
                None,
                None,
                Some("test-key"),
                Some(&server.url()),
                &mut Vec::new(),
            )
            .unwrap();
            mock.assert();
        }
    }

    #[test]
    fn test_run_ndjson_with_sort_and_without_since() {
        let filters = r#"[{"field":"request_uuid","op":"eq","value":"abc"}]"#;
        let mut server = mockito::Server::new();
        let mock = server
            .mock("POST", "/v2/apps/1/request-logs")
            .match_body(mockito::Matcher::Json(serde_json::json!({
                "fields": [
                    "timestamp", "request_uuid", "trace_id", "env", "method", "path", "url",
                    "consumer_identifier", "request_size_bytes", "status_code", "response_time_ms",
                    "response_size_bytes", "client_ip", "client_country_iso_code"
                ],
                "filters": [{"field": "request_uuid", "op": "eq", "value": "abc"}],
                "sort_by": {"field": "response_time_ms", "direction": "desc"},
            })))
            .with_status(200)
            .with_body(sample_request_logs_ndjson())
            .create();

        run(
            1,
            None,
            None,
            None,
            Some(filters),
            Some("response_time_ms"),
            Some("desc"),
            None,
            None,
            None,
            Some("test-key"),
            Some(&server.url()),
            &mut Vec::new(),
        )
        .unwrap();
        mock.assert();
    }

    #[test]
    fn test_run_with_db() {
        let mut server = mockito::Server::new();
        let batch = sample_request_logs_batch();
        let mock = server
            .mock("POST", "/v2/apps/1/request-logs")
            .match_header("accept", ARROW_MEDIA_TYPE)
            .with_body(arrow_ipc(&batch))
            .create();
        let (_dir, db_path) = temp_db();
        let conn = open_db(&db_path).unwrap();
        ensure_table(&conn, &REQUEST_LOGS_TABLE).unwrap();
        conn.execute_batch(
            "INSERT INTO request_logs (app_id, timestamp, request_uuid, method, url)
             VALUES (1, '2024-01-01', 'other', 'GET', 'https://api.example.com/other')",
        )
        .unwrap();
        drop(conn);
        let url = server.url();
        let run_with_db = || {
            run(
                1,
                Some("2025-01-01"),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(&db_path),
                Some("test-key"),
                Some(&url),
                Vec::new(),
            )
            .unwrap()
        };

        run_with_db();
        mock.assert();
        let conn = open_db(&db_path).unwrap();
        let (count, matching): (i64, i64) = conn
            .query_row(
                "SELECT count(*), count(*) FILTER (
                    WHERE app_id = 1 AND url = 'https://api.example.com/test'
                    AND request_headers[1].name = 'x-request-id'
                    AND request_headers[1].value = request_uuid
                    AND trace_id = '0123456789abcdef0123456789abcdef'
                    AND (custom_attributes->>'$.\"tenant.id\"') = 'acme'
                    AND (custom_attributes->>'$.\"cart.item_count\"')::BIGINT = 3
                    AND consumer_identifier = 'bob@example.com' AND consumer_name = 'Bob'
                    AND consumer_group = 'Admins'
                    AND request_body_text = 'a=1' AND response_body_text = 'OK'
                 ) FROM request_logs",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((count, matching), (2050, 2049));
        drop(conn);

        // Refetching a row with fewer fields replaces the whole row
        mock.remove();
        let mock = server
            .mock("POST", "/v2/apps/1/request-logs")
            .with_body(arrow_ipc(
                &batch.project(&[0, 1, 2, 3, 4]).unwrap().slice(0, 1),
            ))
            .create();
        run_with_db();
        mock.assert();
        let conn = open_db(&db_path).unwrap();
        let (count, cleared): (i64, i64) = conn
            .query_row(
                "SELECT count(*), count(*) FILTER (
                    WHERE request_uuid = 'abc-0' AND consumer_name IS NULL AND request_headers IS NULL
                 ) FROM request_logs",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((count, cleared), (2050, 1));
    }
}
