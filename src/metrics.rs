use std::io;
use std::path::Path;

use anyhow::Result;
use duckdb::arrow::ipc::reader::StreamReader;
use duckdb::vtab::arrow::{ArrowBatchRegistration, ArrowVTab};

use crate::auth::{resolve_api_base_url, resolve_api_key};
use crate::utils::{
    ARROW_MEDIA_TYPE, ArrowBodyReader, NDJSON_MEDIA_TYPE, TableDefinition, api_post, ensure_table,
    input_err, normalize_time_bound, open_db, parse_string_list, staging_insert_sql,
};

pub(crate) const METRICS_TABLE: TableDefinition = TableDefinition {
    name: "metrics",
    create_sql: "CREATE TABLE metrics (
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
        request_size_avg    DOUBLE,
        response_size_avg   DOUBLE,
        client_errors       BIGINT,
        server_errors       BIGINT,
        error_rate          DOUBLE,
        response_time_p50   INTEGER,
        response_time_p75   INTEGER,
        response_time_p90   INTEGER,
        response_time_p95   INTEGER,
        response_time_p99   INTEGER,
        apdex_satisfied     BIGINT,
        apdex_tolerated     BIGINT,
        apdex_frustrated    BIGINT,
        apdex_score         DOUBLE,
        cpu_percent_avg     DOUBLE,
        cpu_percent_min     DOUBLE,
        cpu_percent_max     DOUBLE,
        memory_rss_mb_avg   DOUBLE,
        memory_rss_mb_min   DOUBLE,
        memory_rss_mb_max   DOUBLE
    )",
    refetchable: false,
};

#[allow(clippy::too_many_arguments)]
pub fn run(
    app_id: i64,
    since: &str,
    until: Option<&str>,
    metrics: &str,
    interval: Option<&str>,
    group_by: Option<&str>,
    filters: Option<&str>,
    timezone: Option<&str>,
    sort_by: Option<&str>,
    sort_direction: Option<&str>,
    limit: Option<u64>,
    db: Option<&Path>,
    append: bool,
    api_key: Option<&str>,
    api_base_url: Option<&str>,
    mut writer: impl io::Write,
) -> Result<()> {
    let api_key = resolve_api_key(api_key)?;
    let api_base_url = resolve_api_base_url(api_base_url);
    let db = db.map(|p| open_db(p).map(|c| (p, c))).transpose()?;
    if let Some((_, conn)) = &db {
        ensure_table(conn, &METRICS_TABLE)?;
    }

    let metrics = parse_string_list(metrics)
        .map_err(|e| input_err(format!("invalid JSON for --metrics: {e}")))?;
    let mut body = serde_json::json!({
        "since": normalize_time_bound(since),
        "metrics": metrics,
    });
    if let Some(until) = until {
        body["until"] = normalize_time_bound(until).into();
    }
    if let Some(interval) = interval {
        body["interval"] = interval.into();
    }
    if let Some(group_by) = group_by {
        body["group_by"] = parse_string_list(group_by)
            .map_err(|e| input_err(format!("invalid JSON for --group-by: {e}")))?;
    }
    if let Some(filters) = filters {
        body["filters"] = serde_json::from_str(filters)
            .map_err(|e| input_err(format!("invalid JSON for --filters: {e}")))?;
    }
    if let Some(timezone) = timezone {
        body["timezone"] = timezone.into();
    }
    if let Some(sort_by) = sort_by {
        body["sort_by"]["field"] = sort_by.into();
    }
    if let Some(sort_direction) = sort_direction {
        if sort_by.is_none() {
            body["sort_by"]["field"] = body["metrics"][0].clone();
        }
        body["sort_by"]["direction"] = sort_direction.into();
    }
    if let Some(limit) = limit {
        body["limit"] = limit.into();
    }
    let url = format!("{api_base_url}/v2/apps/{app_id}/metrics");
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
    let insert_sql =
        staging_insert_sql(conn, "metrics", "metrics_staging", &reader.schema(), app_id)?;
    conn.execute_batch("CREATE TEMPORARY TABLE metrics_staging AS SELECT * FROM metrics LIMIT 0")?;

    let mut total = 0usize;
    eprint!(
        "0 metrics rows written to table 'metrics' in {}...",
        db_path.display()
    );
    for batch in reader {
        let batch = batch?;
        total += batch.num_rows();
        conn.execute(&insert_sql, [&ArrowBatchRegistration::new(batch)])?;
        eprint!(
            "\r{total} metrics rows written to table 'metrics' in {}...",
            db_path.display()
        );
    }

    let delete_sql = if append {
        String::new()
    } else {
        format!("DELETE FROM metrics WHERE app_id = {app_id};")
    };
    conn.execute_batch(&format!(
        "{delete_sql} \
         INSERT INTO metrics BY NAME SELECT * FROM metrics_staging; \
         DROP TABLE metrics_staging;"
    ))?;
    eprintln!("\nDone.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use duckdb::arrow::array::{
        ArrayRef, BooleanArray, Float64Array, Int64Array, StringArray, TimestampSecondArray,
    };
    use duckdb::arrow::ipc::writer::StreamWriter;
    use duckdb::arrow::record_batch::RecordBatch;
    use mockito::Matcher;
    use serde_json::json;

    use super::*;
    use crate::utils::test_utils::temp_db;

    const ROW_COUNT: usize = 2049;

    /// Hourly rows from 2025-01-01, with the given columns after period_start and period_end
    fn metrics_arrow_ipc(columns: Vec<(&str, ArrayRef)>) -> Vec<u8> {
        let timestamps = |offset: i64| -> ArrayRef {
            Arc::new(
                TimestampSecondArray::from_iter_values(
                    (0..ROW_COUNT as i64).map(|i| 1_735_689_600 + (i + offset) * 3600),
                )
                .with_timezone("UTC"),
            )
        };
        let columns: Vec<(&str, ArrayRef)> = [
            ("period_start", timestamps(0)),
            ("period_end", timestamps(1)),
        ]
        .into_iter()
        .chain(columns)
        .collect();
        let batch = RecordBatch::try_from_iter(columns).unwrap();
        let mut buf = Vec::new();
        let mut writer = StreamWriter::try_new(&mut buf, &batch.schema()).unwrap();
        writer.write(&batch).unwrap();
        writer.finish().unwrap();
        buf
    }

    fn run_metrics(
        server: &mockito::Server,
        metrics: &str,
        group_by: Option<&str>,
        db: Option<&Path>,
        append: bool,
    ) -> Result<Vec<u8>> {
        let mut buf = Vec::new();
        run(
            1,
            "2025-01-01",
            None,
            metrics,
            Some("PT1H"),
            group_by,
            None,
            None,
            None,
            None,
            None,
            db,
            append,
            Some("test-key"),
            Some(&server.url()),
            &mut buf,
        )?;
        Ok(buf)
    }

    #[test]
    fn test_run_ndjson() {
        let ndjson = "{\"period_start\":\"2025-01-01T00:00:00Z\",\"period_end\":\"2025-01-02T00:00:00Z\",\"method\":\"GET\",\"requests\":100}\n";
        let mut server = mockito::Server::new();
        let mock = server
            .mock("POST", "/v2/apps/1/metrics")
            .match_header("authorization", "Bearer test-key")
            .match_header("accept", NDJSON_MEDIA_TYPE)
            .match_body(Matcher::Json(json!({
                "since": "2025-01-01",
                "until": "2025-01-02",
                "metrics": ["requests", "error_rate"],
                "interval": "P1D",
                "group_by": ["method"],
                "filters": [{"field": "expected_error", "op": "eq", "value": false}],
                "timezone": "Australia/Brisbane",
            })))
            .with_body(ndjson)
            .create();
        let mut buf = Vec::new();
        run(
            1,
            "2025-01-01",
            Some("2025-01-02"),
            "requests,error_rate",
            Some("P1D"),
            Some("method"),
            Some(r#"[{"field":"expected_error","op":"eq","value":false}]"#),
            Some("Australia/Brisbane"),
            None,
            None,
            None,
            None,
            false,
            Some("test-key"),
            Some(&server.url()),
            &mut buf,
        )
        .unwrap();
        mock.assert();
        assert_eq!(buf, ndjson.as_bytes());

        // A sort direction alone sorts by the first metric, and the timezone defaults to UTC on the server
        for (sort_by, sort_direction, expected_sort) in [
            (
                None,
                Some("asc"),
                json!({"field": "apdex_score", "direction": "asc"}),
            ),
            (Some("requests"), None, json!({"field": "requests"})),
            (
                Some("requests"),
                Some("desc"),
                json!({"field": "requests", "direction": "desc"}),
            ),
        ] {
            let mock = server
                .mock("POST", "/v2/apps/1/metrics")
                .match_body(Matcher::Json(json!({
                    "since": "P31D",
                    "metrics": ["apdex_score", "requests"],
                    "group_by": ["path"],
                    "sort_by": expected_sort,
                    "limit": 10,
                })))
                .create();
            run(
                1,
                "31d",
                None,
                r#"["apdex_score","requests"]"#,
                None,
                Some(r#"["path"]"#),
                None,
                None,
                sort_by,
                sort_direction,
                Some(10),
                None,
                false,
                Some("test-key"),
                Some(&server.url()),
                Vec::new(),
            )
            .unwrap();
            mock.assert();
            mock.remove();
        }
    }

    #[test]
    fn test_run_with_db() {
        let body = metrics_arrow_ipc(vec![
            (
                "method",
                Arc::new(StringArray::from(vec!["GET"; ROW_COUNT])),
            ),
            (
                "expected_error",
                Arc::new(BooleanArray::from(vec![true; ROW_COUNT])),
            ),
            (
                "consumer_identifier",
                Arc::new(StringArray::from(vec!["bob@example.com"; ROW_COUNT])),
            ),
            ("requests", Arc::new(Int64Array::from(vec![100; ROW_COUNT]))),
            (
                "request_size_avg",
                Arc::new(Float64Array::from(vec![Some(12.5); ROW_COUNT])),
            ),
            (
                "apdex_satisfied",
                Arc::new(Int64Array::from(vec![90; ROW_COUNT])),
            ),
            (
                "apdex_score",
                Arc::new(Float64Array::from(vec![0.9; ROW_COUNT])),
            ),
        ]);
        let mut server = mockito::Server::new();
        let mock = server
            .mock("POST", "/v2/apps/1/metrics")
            .match_header("accept", ARROW_MEDIA_TYPE)
            .match_body(Matcher::PartialJson(
                json!({"group_by": ["method", "expected_error"]}),
            ))
            .with_body(body)
            .expect(2)
            .create();
        let (_dir, db_path) = temp_db();

        // A table of an older version gains the new columns and keeps its rows
        let conn = open_db(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE metrics (app_id INTEGER NOT NULL, period_start TIMESTAMPTZ NOT NULL,
                period_end TIMESTAMPTZ NOT NULL, method VARCHAR, requests BIGINT);
             INSERT INTO metrics VALUES
                (1, '2024-12-01', '2024-12-02', 'GET', 5),
                (1, '2025-01-01 00:00:00+00', '2025-01-01 01:00:00+00', 'POST', 7),
                (2, '2025-01-01 00:00:00+00', '2025-01-01 01:00:00+00', 'GET', 9);",
        )
        .unwrap();
        drop(conn);

        let output = run_metrics(
            &server,
            "requests,request_size_avg,apdex_satisfied,apdex_score",
            Some("method,expected_error"),
            Some(&db_path),
            false,
        )
        .unwrap();
        assert!(output.is_empty());

        let conn = open_db(&db_path).unwrap();
        let (count, matching, old_rows): (i64, i64, i64) = conn
            .query_row(
                "SELECT count(*) FILTER (WHERE period_start >= '2025-01-01 00:00:00+00'),
                    count(*) FILTER (
                        WHERE app_id = 1 AND method = 'GET' AND expected_error AND requests = 100
                        AND consumer_identifier = 'bob@example.com' AND request_size_avg = 12.5
                        AND apdex_satisfied = 90 AND apdex_score = 0.9 AND cpu_percent_avg IS NULL
                        AND epoch(period_end) - epoch(period_start) = 3600
                    ),
                    count(*) FILTER (WHERE requests IN (5, 9) AND expected_error IS NULL)
                 FROM metrics",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        // The app's rows are replaced; the other app's row stays
        assert_eq!((count, matching, old_rows), (2049 + 1, 2049, 1));
        drop(conn);

        run_metrics(
            &server,
            "requests,request_size_avg,apdex_satisfied,apdex_score",
            Some("method,expected_error"),
            Some(&db_path),
            true,
        )
        .unwrap();
        mock.assert();
        let count: i64 = open_db(&db_path)
            .unwrap()
            .query_row("SELECT count(*) FROM metrics WHERE app_id = 1", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 2049 * 2);
    }

    #[test]
    fn test_run_with_db_resource_metrics() {
        let body = metrics_arrow_ipc(vec![
            ("env", Arc::new(StringArray::from(vec!["prod"; ROW_COUNT]))),
            (
                "cpu_percent_avg",
                Arc::new(Float64Array::from(vec![21.4; ROW_COUNT])),
            ),
            (
                "cpu_percent_max",
                Arc::new(Float64Array::from(vec![Some(58.1); ROW_COUNT])),
            ),
            (
                "memory_rss_mb_avg",
                Arc::new(Float64Array::from(vec![165.36; ROW_COUNT])),
            ),
        ]);
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v2/apps/1/metrics")
            .with_body(body)
            .create();
        let (_dir, db_path) = temp_db();
        run_metrics(
            &server,
            "cpu_percent_avg,cpu_percent_max,memory_rss_mb_avg",
            Some("env"),
            Some(&db_path),
            false,
        )
        .unwrap();
        let matching: i64 = open_db(&db_path)
            .unwrap()
            .query_row(
                "SELECT count(*) FROM metrics WHERE env = 'prod' AND cpu_percent_avg = 21.4
                    AND cpu_percent_max = 58.1 AND memory_rss_mb_avg = 165.36 AND requests IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(matching, 2049);
    }

    #[test]
    fn test_run_with_db_failures_keep_existing_rows() {
        let (_dir, db_path) = temp_db();
        let conn = open_db(&db_path).unwrap();
        ensure_table(&conn, &METRICS_TABLE).unwrap();
        conn.execute_batch(
            "INSERT INTO metrics (app_id, period_start, period_end, requests)
             VALUES (1, '2025-01-01 00:00:00+00', '2025-01-01 01:00:00+00', 5)",
        )
        .unwrap();
        drop(conn);

        let unknown_column = metrics_arrow_ipc(vec![(
            "new_metric",
            Arc::new(Int64Array::from(vec![1; ROW_COUNT])),
        )]);
        let mut interrupted = metrics_arrow_ipc(vec![(
            "requests",
            Arc::new(Int64Array::from(vec![1; ROW_COUNT])),
        )]);
        interrupted.truncate(interrupted.len() - 100);
        for (body, message) in [(unknown_column, "column 'new_metric'"), (interrupted, "")] {
            let mut server = mockito::Server::new();
            server
                .mock("POST", "/v2/apps/1/metrics")
                .with_body(body)
                .create();
            let err = run_metrics(&server, "requests", None, Some(&db_path), false).unwrap_err();
            assert!(err.to_string().contains(message), "{err}");
            let requests: Vec<i64> = open_db(&db_path)
                .unwrap()
                .prepare("SELECT requests FROM metrics")
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            assert_eq!(requests, [5]);
        }
    }

    #[test]
    fn test_run_with_db_incompatible_table() {
        let (_dir, db_path) = temp_db();
        let conn = open_db(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE metrics (app_id INTEGER, period_start TIMESTAMPTZ, period_end TIMESTAMPTZ,
                requests VARCHAR);
             INSERT INTO metrics VALUES (1, '2025-01-01', '2025-01-02', '5');",
        )
        .unwrap();
        drop(conn);

        let server = mockito::Server::new();
        let err = run_metrics(&server, "requests", None, Some(&db_path), false).unwrap_err();
        assert_eq!(crate::exit_code(&err), 4);
        assert!(err.to_string().contains("'metrics' table"), "{err}");
        assert!(err.to_string().contains("reset-db"), "{err}");

        // The old data stays readable, and a reset creates the current tables
        let mut output = Vec::new();
        crate::sql::run("SELECT requests FROM metrics", &db_path, &mut output).unwrap();
        assert_eq!(output, b"{\"requests\":\"5\"}\n");
        crate::reset_db::run(&db_path).unwrap();
        let (rows, requests_type): (i64, String) = open_db(&db_path)
            .unwrap()
            .query_row(
                "SELECT (SELECT count(*) FROM metrics), data_type FROM information_schema.columns
                 WHERE table_name = 'metrics' AND column_name = 'requests'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((rows, requests_type.as_str()), (0, "BIGINT"));
    }
}
