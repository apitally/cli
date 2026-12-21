use std::io;
use std::path::Path;

use anyhow::Result;
use duckdb::arrow::ipc::reader::StreamReader;
use duckdb::vtab::arrow::{ArrowBatchRegistration, ArrowVTab};

use crate::auth::{resolve_api_base_url, resolve_api_key};
use crate::utils::{
    ARROW_MEDIA_TYPE, ArrowBodyReader, NDJSON_MEDIA_TYPE, TableDefinition, api_post, ensure_table,
    open_db, query_body, staging_insert_sql,
};

const DEFAULT_FIELDS: [&str; 8] = [
    "timestamp",
    "log_id",
    "request_uuid",
    "trace_id",
    "span_id",
    "env",
    "level",
    "message",
];

pub(crate) const APPLICATION_LOGS_TABLE: TableDefinition = TableDefinition {
    name: "application_logs",
    create_sql: "CREATE TABLE application_logs (
        app_id INTEGER NOT NULL,
        timestamp TIMESTAMPTZ NOT NULL,
        log_id VARCHAR NOT NULL,
        request_uuid VARCHAR NOT NULL,
        trace_id VARCHAR,
        span_id VARCHAR,
        env VARCHAR,
        level VARCHAR,
        logger VARCHAR,
        file VARCHAR,
        line INTEGER,
        message VARCHAR,
        UNIQUE (app_id, log_id)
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
    limit: Option<u64>,
    db: Option<&Path>,
    api_key: Option<&str>,
    api_base_url: Option<&str>,
    mut writer: impl io::Write,
) -> Result<()> {
    let api_key = resolve_api_key(api_key)?;
    let api_base_url = resolve_api_base_url(api_base_url);
    let db = db.map(|p| open_db(p).map(|c| (p, c))).transpose()?;
    if let Some((_, conn)) = &db {
        ensure_table(conn, &APPLICATION_LOGS_TABLE)?;
    }

    let body = query_body(
        since,
        until,
        fields,
        &DEFAULT_FIELDS,
        filters,
        sort_by,
        sort_direction,
        sample,
        limit,
    )?;
    let url = format!("{api_base_url}/v2/apps/{app_id}/application-logs");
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
        "application_logs",
        "application_logs_staging",
        &reader.schema(),
        app_id,
    )?;
    conn.execute_batch(
        "CREATE TEMPORARY TABLE application_logs_staging AS SELECT * FROM application_logs LIMIT 0",
    )?;

    let mut total = 0usize;
    eprint!(
        "0 application logs written to table 'application_logs' in {}...",
        db_path.display()
    );
    for batch in reader {
        let batch = batch?;
        total += batch.num_rows();
        conn.execute(&insert_sql, [&ArrowBatchRegistration::new(batch)])?;
        eprint!(
            "\r{total} application logs written to table 'application_logs' in {}...",
            db_path.display()
        );
    }

    conn.execute_batch(
        "INSERT OR REPLACE INTO application_logs BY NAME SELECT * FROM application_logs_staging; \
         DROP TABLE application_logs_staging;",
    )?;
    eprintln!("\nDone.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use duckdb::arrow::array::{ArrayRef, StringArray, TimestampMillisecondArray, UInt16Array};
    use duckdb::arrow::ipc::writer::StreamWriter;
    use duckdb::arrow::record_batch::RecordBatch;
    use mockito::Matcher;
    use serde_json::json;

    use super::*;
    use crate::utils::parse_string_list;
    use crate::utils::test_utils::temp_db;

    const ALL_FIELDS: &str =
        "timestamp,log_id,request_uuid,trace_id,span_id,env,level,logger,file,line,message";
    const REQUEST_UUID: &str = "6aa45b84-35a3-4fb9-b5ae-30f514babdcd";

    /// Two application logs as the API returns them in Arrow format, with the first `field_count` fields
    fn sample_application_logs_batch(field_count: usize) -> RecordBatch {
        let text = |values: [Option<&str>; 2]| -> ArrayRef {
            Arc::new(StringArray::from(values.to_vec()))
        };
        RecordBatch::try_from_iter([
            (
                "timestamp",
                Arc::new(
                    TimestampMillisecondArray::from(vec![1_767_225_600_101, 1_767_225_600_102])
                        .with_timezone("UTC"),
                ) as ArrayRef,
            ),
            (
                "log_id",
                text([Some("0000000000000001"), Some("0000000000000002")]),
            ),
            (
                "request_uuid",
                text([Some(REQUEST_UUID), Some(REQUEST_UUID)]),
            ),
            (
                "trace_id",
                text([Some("0123456789abcdef0123456789abcdef"), None]),
            ),
            ("span_id", text([Some("9c4a1f0b6d2e7a35"), None])),
            ("env", text([Some("prod"), Some("prod")])),
            ("level", text([Some("warning"), None])),
            ("logger", text([Some("app.orders"), None])),
            ("file", text([Some("orders.py"), None])),
            (
                "line",
                Arc::new(UInt16Array::from(vec![Some(42), None])) as ArrayRef,
            ),
            (
                "message",
                text([Some("Book 201 is out of stock"), Some("Order failed")]),
            ),
        ])
        .unwrap()
        .project(&(0..field_count).collect::<Vec<_>>())
        .unwrap()
    }

    #[test]
    fn test_run_ndjson() {
        let filters = r#"[{"field":"message","op":"contains","value":"stock"}]"#;
        let response = r#"{"timestamp":"2026-01-01T00:00:00.101Z","log_id":"0000000000000001","request_uuid":"6aa45b84-35a3-4fb9-b5ae-30f514babdcd","logger":"app.orders","message":"Book 201 is out of stock"}
"#;
        let mut server = mockito::Server::new();
        let mock = server
            .mock("POST", "/v2/apps/42/application-logs")
            .match_header("authorization", "Bearer test-key")
            .match_header("accept", NDJSON_MEDIA_TYPE)
            .match_body(Matcher::Json(json!({
                "since": "PT24H",
                "fields": ["logger", "message"],
                "filters": serde_json::from_str::<serde_json::Value>(filters).unwrap(),
                "sort_by": {"field": "timestamp", "direction": "asc"},
                "sample": 0.1,
                "limit": 100
            })))
            .with_body(response)
            .create();
        let mut output = Vec::new();
        run(
            42,
            Some("24h"),
            None,
            Some("logger,message"),
            Some(filters),
            Some("timestamp"),
            Some("asc"),
            Some("0.1"),
            Some(100),
            None,
            Some("test-key"),
            Some(&server.url()),
            &mut output,
        )
        .unwrap();
        mock.assert();
        assert_eq!(output, response.as_bytes());

        // Without --fields, the request selects the default fields
        let mock = server
            .mock("POST", "/v2/apps/42/application-logs")
            .match_body(Matcher::Json(
                json!({"since": "2026-01-01", "fields": DEFAULT_FIELDS}),
            ))
            .with_body("")
            .create();
        run(
            42,
            Some("2026-01-01"),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some("test-key"),
            Some(&server.url()),
            Vec::new(),
        )
        .unwrap();
        mock.assert();
    }

    #[test]
    fn test_run_with_db() {
        let mut server = mockito::Server::new();
        let (_dir, db_path) = temp_db();
        fetch_application_logs(
            &mut server,
            &db_path,
            &sample_application_logs_batch(11),
            ALL_FIELDS,
        );
        let conn = open_db(&db_path).unwrap();
        let stored: Vec<(i64, String)> = conn
            .prepare(
                "SELECT epoch_ms(timestamp), to_json(application_logs)::VARCHAR
                FROM application_logs ORDER BY log_id",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let stored: Vec<(i64, serde_json::Value)> = stored
            .iter()
            .map(|(timestamp, row)| {
                let mut row: serde_json::Value = serde_json::from_str(row).unwrap();
                row.as_object_mut().unwrap().remove("timestamp");
                (*timestamp, row)
            })
            .collect();
        assert_eq!(
            stored,
            [
                (
                    1_767_225_600_101,
                    json!({
                        "app_id": 42, "log_id": "0000000000000001",
                        "request_uuid": REQUEST_UUID, "trace_id": "0123456789abcdef0123456789abcdef",
                        "span_id": "9c4a1f0b6d2e7a35", "env": "prod", "level": "warning", "logger": "app.orders",
                        "file": "orders.py", "line": 42, "message": "Book 201 is out of stock"
                    })
                ),
                (
                    1_767_225_600_102,
                    json!({
                        "app_id": 42, "log_id": "0000000000000002",
                        "request_uuid": REQUEST_UUID, "trace_id": null, "span_id": null, "env": "prod",
                        "level": null, "logger": null, "file": null, "line": null, "message": "Order failed"
                    })
                ),
            ]
        );
        conn.execute_batch(&format!(
            "INSERT INTO application_logs (app_id, timestamp, log_id, request_uuid, message) VALUES \
            (42, '2026-01-01', '0000000000000003', '{REQUEST_UUID}', 'other log'), \
            (99, '2026-01-01', '0000000000000001', '{REQUEST_UUID}', 'other app')",
        ))
        .unwrap();
        drop(conn);

        // Refetching with only the required fields clears the other fields of the matching rows
        fetch_application_logs(
            &mut server,
            &db_path,
            &sample_application_logs_batch(3),
            "[]",
        );
        let conn = open_db(&db_path).unwrap();
        let (total, cleared, retained): (i64, i64, i64) = conn
            .query_row(
                "SELECT count(*),
                    count(*) FILTER (WHERE log_id IN ('0000000000000001', '0000000000000002')
                        AND app_id = 42 AND trace_id IS NULL AND span_id IS NULL AND env IS NULL
                        AND level IS NULL AND logger IS NULL AND file IS NULL AND line IS NULL
                        AND message IS NULL),
                    count(*) FILTER (WHERE message IN ('other log', 'other app'))
                FROM application_logs",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!((total, cleared, retained), (4, 2, 2));
    }

    #[test]
    fn test_run_with_db_table_without_key() {
        // The layout `request-details --db` created up to v0.6.1
        let (_dir, db_path) = temp_db();
        let conn = open_db(&db_path).unwrap();
        conn.execute_batch(&format!(
            "CREATE TABLE application_logs (app_id INTEGER NOT NULL, request_uuid VARCHAR NOT NULL,
                timestamp TIMESTAMPTZ NOT NULL, message VARCHAR NOT NULL, level VARCHAR, logger VARCHAR,
                file VARCHAR, line INTEGER);
             INSERT INTO application_logs VALUES (42, '{REQUEST_UUID}', '2026-01-01', 'old', NULL, NULL, NULL, NULL);",
        ))
        .unwrap();
        drop(conn);
        let err = run(
            42,
            Some("2026-01-01"),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&db_path),
            Some("test-key"),
            Some("http://127.0.0.1:1"),
            Vec::new(),
        )
        .unwrap_err();
        assert_eq!(crate::exit_code(&err), 4);
        assert!(
            err.to_string().contains("'application_logs' table"),
            "{err}"
        );
        let (rows, columns): (i64, i64) = open_db(&db_path)
            .unwrap()
            .query_row(
                "SELECT (SELECT count(*) FROM application_logs),
                    (SELECT count(*) FROM information_schema.columns WHERE table_name = 'application_logs')",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((rows, columns), (1, 8));
    }

    fn fetch_application_logs(
        server: &mut mockito::Server,
        db: &Path,
        batch: &RecordBatch,
        fields: &str,
    ) {
        let mut ipc = Vec::new();
        let mut writer = StreamWriter::try_new(&mut ipc, &batch.schema()).unwrap();
        writer.write(batch).unwrap();
        writer.finish().unwrap();
        let mock = server
            .mock("POST", "/v2/apps/42/application-logs")
            .match_header("authorization", "Bearer test-key")
            .match_header("accept", ARROW_MEDIA_TYPE)
            .match_body(Matcher::Json(json!({
                "since": "2026-01-01",
                "fields": parse_string_list(fields).unwrap()
            })))
            .with_body(ipc)
            .create();
        let mut output = Vec::new();
        run(
            42,
            Some("2026-01-01"),
            None,
            Some(fields),
            None,
            None,
            None,
            None,
            None,
            Some(db),
            Some("test-key"),
            Some(&server.url()),
            &mut output,
        )
        .unwrap();
        mock.assert();
        mock.remove();
        assert!(output.is_empty());
    }
}
