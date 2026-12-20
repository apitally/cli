use std::io;
use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use duckdb::arrow::array::make_array;
use duckdb::arrow::datatypes::{DataType, Field, Schema, SchemaRef};
use duckdb::arrow::ipc::reader::StreamReader;
use duckdb::arrow::record_batch::RecordBatch;
use duckdb::vtab::arrow::{ArrowBatchRegistration, ArrowVTab};

use crate::auth::{resolve_api_base_url, resolve_api_key};
use crate::utils::{
    ARROW_MEDIA_TYPE, ArrowBodyReader, NDJSON_MEDIA_TYPE, TableDefinition, api_post, ensure_table,
    input_err, open_db, parse_string_list, resolve_relative_datetime, staging_insert_sql,
};

const DEFAULT_FIELDS: [&str; 10] = [
    "trace_id",
    "span_id",
    "parent_span_id",
    "env",
    "name",
    "kind",
    "status",
    "start_time",
    "end_time",
    "duration_ns",
];

pub(crate) const SPANS_TABLE: TableDefinition = TableDefinition {
    name: "spans",
    create_sql: "CREATE TABLE spans (
        app_id INTEGER NOT NULL,
        trace_id VARCHAR NOT NULL,
        span_id VARCHAR NOT NULL,
        parent_span_id VARCHAR,
        env VARCHAR,
        name VARCHAR,
        kind VARCHAR,
        status VARCHAR,
        start_time TIMESTAMP_NS NOT NULL,
        end_time TIMESTAMP_NS,
        duration_ns BIGINT,
        attributes JSON,
        events JSON,
        scope_name VARCHAR,
        scope_version VARCHAR,
        UNIQUE (app_id, trace_id, span_id)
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
        ensure_table(conn, &SPANS_TABLE)?;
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
    let url = format!("{api_base_url}/v2/apps/{app_id}/spans");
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
    let schema = schema_without_timezones(&reader.schema());
    let insert_sql = staging_insert_sql(conn, "spans", "spans_staging", &schema, app_id)?;
    conn.execute_batch("CREATE TEMPORARY TABLE spans_staging AS SELECT * FROM spans LIMIT 0")?;

    let mut total = 0usize;
    eprint!(
        "0 spans written to table 'spans' in {}...",
        db_path.display()
    );
    for batch in reader {
        let batch = batch?;
        total += batch.num_rows();
        // Columns keep their values, which for timestamps are nanoseconds since the epoch in UTC
        let columns = batch
            .columns()
            .iter()
            .zip(schema.fields())
            .map(|(column, field)| {
                let data = column
                    .to_data()
                    .into_builder()
                    .data_type(field.data_type().clone());
                Ok(make_array(data.build()?))
            })
            .collect::<Result<_>>()?;
        let batch = RecordBatch::try_new(schema.clone(), columns)?;
        conn.execute(&insert_sql, [&ArrowBatchRegistration::new(batch)])?;
        eprint!(
            "\r{total} spans written to table 'spans' in {}...",
            db_path.display()
        );
    }

    conn.execute_batch(
        "INSERT OR REPLACE INTO spans BY NAME SELECT * FROM spans_staging; \
         DROP TABLE spans_staging;",
    )?;
    eprintln!("\nDone.");
    Ok(())
}

/// duckdb-rs imports an Arrow timestamp with a timezone as a microsecond TIMESTAMPTZ, which can't be cast to
/// TIMESTAMP_NS, so the span times are imported as timestamps without a timezone.
fn schema_without_timezones(schema: &Schema) -> SchemaRef {
    let fields: Vec<Field> = schema
        .fields()
        .iter()
        .map(|field| match field.data_type() {
            DataType::Timestamp(unit, Some(_)) => field
                .as_ref()
                .clone()
                .with_data_type(DataType::Timestamp(*unit, None)),
            _ => field.as_ref().clone(),
        })
        .collect();
    Arc::new(Schema::new(fields))
}

#[cfg(test)]
mod tests {
    use duckdb::arrow::array::{ArrayRef, Int64Array, StringArray, TimestampNanosecondArray};
    use duckdb::arrow::compute::concat_batches;
    use duckdb::arrow::datatypes::TimeUnit;
    use duckdb::arrow::ipc::writer::StreamWriter;
    use mockito::Matcher;
    use serde_json::json;

    use super::*;
    use crate::utils::test_utils::{parse_ndjson, temp_db};

    const ALL_FIELDS: &str = "trace_id,span_id,parent_span_id,env,name,kind,status,start_time,end_time,duration_ns,attributes,events,scope_name,scope_version";
    const TRACE_ID: &str = "0123456789abcdef0123456789abcdef";
    const START_TIME_NS: i64 = 1_767_225_600_123_456_001;

    fn sample_spans_ndjson() -> &'static str {
        r#"{"trace_id":"0123456789abcdef0123456789abcdef","span_id":"0000000000000001","start_time":"2026-01-01T00:00:00.123456001Z","parent_span_id":null,"env":"prod","name":"GET /books","kind":"SERVER","status":"UNSET","end_time":"2026-01-01T00:00:00.373456001Z","duration_ns":250000000,"attributes":{"http.route":"/books","retry.count":2,"cached":true,"details":{"key":null},"labels":["a",1]},"events":[{"timestamp":"2026-01-01T00:00:00.123456001Z","name":"exception","attributes":{"exception.type":"TimeoutError","code":503}}],"scope_name":"test.instrumentation","scope_version":"1.2.3"}
{"trace_id":"0123456789abcdef0123456789abcdef","span_id":"0000000000000002","start_time":"2026-01-01T00:00:00.123456002Z","parent_span_id":"0000000000000001","env":"prod","name":"db.query","kind":"CLIENT","status":"ERROR","end_time":"2026-01-01T00:00:00.323456002Z","duration_ns":200000000,"attributes":{},"events":[],"scope_name":null,"scope_version":null}
"#
    }

    /// The spans of sample_spans_ndjson as the API returns them in Arrow format, with the first `field_count`
    /// fields and `row_count` rows
    fn sample_spans_batch(field_count: usize, row_count: usize) -> RecordBatch {
        let rows = parse_ndjson(sample_spans_ndjson().as_bytes());
        let text = |name: &str| -> ArrayRef {
            Arc::new(StringArray::from_iter(rows.iter().map(|row| {
                match &row[name] {
                    serde_json::Value::Null => None,
                    serde_json::Value::String(s) => Some(s.clone()),
                    other => Some(other.to_string()),
                }
            })))
        };
        let timestamps = |values: [i64; 2]| -> ArrayRef {
            Arc::new(TimestampNanosecondArray::from(values.to_vec()).with_timezone("UTC"))
        };
        let duration_ns: ArrayRef = Arc::new(Int64Array::from(vec![250_000_000, 200_000_000]));
        RecordBatch::try_from_iter([
            ("trace_id", text("trace_id")),
            ("span_id", text("span_id")),
            ("start_time", timestamps([START_TIME_NS, START_TIME_NS + 1])),
            ("parent_span_id", text("parent_span_id")),
            ("env", text("env")),
            ("name", text("name")),
            ("kind", text("kind")),
            ("status", text("status")),
            (
                "end_time",
                timestamps([START_TIME_NS + 250_000_000, START_TIME_NS + 200_000_001]),
            ),
            ("duration_ns", duration_ns),
            ("attributes", text("attributes")),
            ("events", text("events")),
            ("scope_name", text("scope_name")),
            ("scope_version", text("scope_version")),
        ])
        .unwrap()
        .project(&(0..field_count).collect::<Vec<_>>())
        .unwrap()
        .slice(0, row_count)
    }

    #[test]
    fn test_run_ndjson() {
        let filters = format!(r#"[{{"field":"trace_id","op":"eq","value":"{TRACE_ID}"}}]"#);
        let response = sample_spans_ndjson();
        let mut server = mockito::Server::new();
        let mock = server
            .mock("POST", "/v2/apps/42/spans")
            .match_header("authorization", "Bearer test-key")
            .match_header("accept", NDJSON_MEDIA_TYPE)
            .match_body(Matcher::Json(json!({
                "fields": ["attributes", "events"],
                "filters": serde_json::from_str::<serde_json::Value>(&filters).unwrap(),
                "sort_by": {"direction": "asc"}
            })))
            .with_body(response)
            .create();
        let mut output = Vec::new();
        run(
            42,
            None,
            None,
            Some("attributes,events"),
            Some(&filters),
            None,
            Some("asc"),
            None,
            None,
            None,
            Some("test-key"),
            Some(&server.url()),
            &mut output,
        )
        .unwrap();
        mock.assert();
        assert_eq!(output, response.as_bytes());

        // A limited search without sort options gets the newest spans from the API
        for (sample, expected) in [("1000", json!(1000)), ("0.1", json!(0.1))] {
            let mock = server
                .mock("POST", "/v2/apps/42/spans")
                .match_body(Matcher::Json(json!({
                    "since": "2026-01-01", "until": "2026-01-02", "fields": DEFAULT_FIELDS,
                    "sample": expected, "limit": 100
                })))
                .with_body("")
                .create();
            run(
                42,
                Some("2026-01-01"),
                Some("2026-01-02"),
                None,
                None,
                None,
                None,
                Some(sample),
                Some(100),
                None,
                Some("test-key"),
                Some(&server.url()),
                Vec::new(),
            )
            .unwrap();
            mock.assert();
        }
    }

    #[test]
    fn test_run_input_errors() {
        for (fields, filters, sample, message) in [
            (Some("[invalid]"), None, None, "--fields"),
            (None, Some("[invalid]"), None, "--filters"),
            (None, None, Some("0"), "integer"),
            (None, None, Some("0.0"), "float"),
            (None, None, Some("0.6"), "float"),
            (None, None, Some("NaN"), "float"),
            (None, None, Some("many"), "integer or float"),
        ] {
            let err = run(
                42,
                None,
                None,
                fields,
                filters,
                None,
                None,
                sample,
                None,
                None,
                Some("test-key"),
                Some("http://127.0.0.1:1"),
                Vec::new(),
            )
            .unwrap_err();
            assert_eq!(crate::exit_code(&err), 4);
            assert!(err.to_string().contains(message), "{err}");
        }
    }

    #[test]
    fn test_run_with_db() {
        let mut server = mockito::Server::new();
        let (_dir, db_path) = temp_db();
        fetch_spans(
            &mut server,
            &db_path,
            &sample_spans_batch(14, 2),
            ALL_FIELDS,
        );
        let conn = open_db(&db_path).unwrap();
        let stored: Vec<(i64, i64, String)> = conn
            .prepare(
                "SELECT epoch_ns(start_time), epoch_ns(end_time),
                    to_json(spans)::VARCHAR FROM spans ORDER BY start_time",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(stored.len(), 2);
        assert_eq!(
            (stored[0].0, stored[0].1),
            (START_TIME_NS, START_TIME_NS + 250_000_000)
        );
        assert_eq!(
            (stored[1].0, stored[1].1),
            (START_TIME_NS + 1, START_TIME_NS + 200_000_001)
        );
        let expected = parse_ndjson(sample_spans_ndjson().as_bytes());
        for ((_, _, stored), expected) in stored.iter().zip(&expected) {
            let mut stored: serde_json::Value = serde_json::from_str(stored).unwrap();
            assert_eq!(stored["app_id"], 42);
            for field in ["start_time", "end_time", "app_id"] {
                stored.as_object_mut().unwrap().remove(field);
            }
            let mut expected = expected.clone();
            for field in ["start_time", "end_time"] {
                expected.as_object_mut().unwrap().remove(field);
            }
            assert_eq!(stored, expected);
        }
        conn.execute_batch(&format!(
            "INSERT INTO spans (app_id, trace_id, span_id, start_time, name) VALUES \
            (42, 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', '0000000000000001', '2026-01-01', 'other trace'), \
            (99, '{TRACE_ID}', '0000000000000001', '2026-01-01', 'other app')",
        ))
        .unwrap();
        drop(conn);

        // Refetching with only the required fields clears the other fields of the matching rows
        fetch_spans(&mut server, &db_path, &sample_spans_batch(3, 2), "[]");
        let conn = open_db(&db_path).unwrap();
        let cleared: i64 = conn.query_row("SELECT count(*) FROM spans WHERE app_id = 42 \
            AND name IS NULL AND parent_span_id IS NULL AND env IS NULL AND kind IS NULL AND status IS NULL \
            AND end_time IS NULL AND duration_ns IS NULL AND attributes IS NULL AND events IS NULL \
            AND scope_name IS NULL AND scope_version IS NULL", [], |row| row.get(0)).unwrap();
        assert_eq!(cleared, 2);
        drop(conn);
        fetch_spans(
            &mut server,
            &db_path,
            &sample_spans_batch(14, 0),
            ALL_FIELDS,
        );
        let conn = open_db(&db_path).unwrap();
        let (total, retained): (i64, i64) = conn.query_row("SELECT count(*), count(*) FILTER (WHERE name IN ('other trace', 'other app')) FROM spans",
            [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        assert_eq!((total, retained), (4, 2));
    }

    #[test]
    fn test_run_with_db_large_batch() {
        let first = sample_spans_batch(14, 1);
        let schema = first.schema();
        // Cross DuckDB's 2,048-row vector boundary.
        let batch = concat_batches(&schema, std::iter::repeat_n(&first, 2049)).unwrap();
        let mut columns = batch.columns().to_vec();
        columns[schema.index_of("span_id").unwrap()] = Arc::new(StringArray::from(
            (0..2049).map(|i| format!("{i:016x}")).collect::<Vec<_>>(),
        ));
        let batch = RecordBatch::try_new(schema, columns).unwrap();
        let mut server = mockito::Server::new();
        let (_dir, db_path) = temp_db();
        fetch_spans(&mut server, &db_path, &batch, ALL_FIELDS);
        let conn = open_db(&db_path).unwrap();
        let (count, timestamps): (i64, i64) = conn
            .query_row(
                &format!(
                    "SELECT count(*), count(*) FILTER (WHERE epoch_ns(start_time) = {START_TIME_NS}) FROM spans"
                ),
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((count, timestamps), (2049, 2049));
    }

    #[test]
    fn test_run_with_db_incompatible_table() {
        let (_dir, db_path) = temp_db();
        let conn = open_db(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE spans (app_id INTEGER NOT NULL, trace_id VARCHAR NOT NULL,
                span_id VARCHAR NOT NULL, start_time_ns BIGINT NOT NULL);
             INSERT INTO spans VALUES (42, 'a', 'b', 1);",
        )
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
        assert!(err.to_string().contains("'spans' table"), "{err}");
        let count: i64 = open_db(&db_path)
            .unwrap()
            .query_row("SELECT count(*) FROM spans", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    fn fetch_spans(server: &mut mockito::Server, db: &Path, batch: &RecordBatch, fields: &str) {
        assert_eq!(
            batch
                .schema()
                .field_with_name("start_time")
                .unwrap()
                .data_type(),
            &DataType::Timestamp(TimeUnit::Nanosecond, Some("UTC".into()))
        );
        let mut ipc = Vec::new();
        let mut writer = StreamWriter::try_new(&mut ipc, &batch.schema()).unwrap();
        if batch.num_rows() > 0 {
            writer.write(batch).unwrap();
        }
        writer.finish().unwrap();
        let mock = server
            .mock("POST", "/v2/apps/42/spans")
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
