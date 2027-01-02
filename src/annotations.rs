use std::io::Write;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::auth::{resolve_api_base_url, resolve_api_key};
use crate::utils::{
    TableDefinition, ensure_table, fetch_pages, normalize_time_bound, open_db, print_message,
    write_ndjson,
};

pub(crate) const ANNOTATIONS_TABLE: TableDefinition = TableDefinition {
    name: "annotations",
    create_sql: "CREATE TABLE annotations (
        app_id INTEGER NOT NULL,
        annotation_id INTEGER NOT NULL,
        label VARCHAR NOT NULL,
        timestamp TIMESTAMPTZ NOT NULL,
        env VARCHAR,
        url VARCHAR,
        created_at TIMESTAMPTZ NOT NULL,
        UNIQUE (app_id, annotation_id)
    )",
    refetchable: false,
};

#[derive(Deserialize, Serialize)]
struct Annotation {
    id: i64,
    label: String,
    timestamp: String,
    env: Option<String>,
    url: Option<String>,
    created_at: String,
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    app_id: i64,
    envs: &[String],
    since: Option<&str>,
    until: Option<&str>,
    limit: Option<u64>,
    db: Option<&Path>,
    api_key: Option<&str>,
    api_base_url: Option<&str>,
    mut writer: impl Write,
) -> Result<()> {
    let api_key = resolve_api_key(api_key)?;
    let api_base_url = resolve_api_base_url(api_base_url);
    let url = format!("{api_base_url}/v2/apps/{app_id}/annotations");
    let mut query: Vec<(&str, String)> = envs.iter().map(|v| ("env", v.clone())).collect();
    if let Some(since) = since {
        query.push(("since", normalize_time_bound(since)));
    }
    if let Some(until) = until {
        query.push(("until", normalize_time_bound(until)));
    }

    let Some(db_path) = db else {
        fetch_pages(
            &url,
            &api_key,
            &query,
            limit,
            None,
            |annotations: Vec<Annotation>| write_ndjson(&mut writer, &annotations),
        )?;
        return Ok(());
    };
    let conn = open_db(db_path)?;
    ensure_table(&conn, &ANNOTATIONS_TABLE)?;
    let mut stmt = conn.prepare(
        "INSERT OR REPLACE INTO annotations (
            app_id, annotation_id, label, timestamp, env, url, created_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?)",
    )?;
    let total = fetch_pages(
        &url,
        &api_key,
        &query,
        limit,
        Some("annotations"),
        |annotations: Vec<Annotation>| {
            for annotation in annotations {
                stmt.execute(duckdb::params![
                    app_id,
                    annotation.id,
                    annotation.label,
                    annotation.timestamp,
                    annotation.env,
                    annotation.url,
                    annotation.created_at,
                ])?;
            }
            Ok(())
        },
    )?;
    print_message(format!(
        "{total} annotations written to table 'annotations' in {}.",
        db_path.display()
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use mockito::Matcher;

    use super::*;
    use crate::utils::test_utils::{parse_ndjson, query_is, temp_db};

    const ANNOTATIONS_JSON: &str = r#"{"data": [
        {"id": 58, "label": "Release 2.4.0", "timestamp": "2026-12-15T14:00:00Z", "env": "prod",
         "url": "https://example.com/releases/2.4.0", "created_at": "2026-12-15T14:02:31Z"},
        {"id": 57, "label": "Database migration", "timestamp": "2026-12-14T09:00:00Z", "env": null,
         "url": null, "created_at": "2026-12-14T08:55:00Z"}
    ], "next_token": null}"#;

    fn mock_annotations_endpoint(server: &mut mockito::Server, expected: usize) -> mockito::Mock {
        server
            .mock("GET", "/v2/apps/1/annotations")
            .match_header("authorization", "Bearer test-key")
            .match_query(Matcher::Any)
            .match_request(query_is(&[
                ("env", "prod"),
                ("since", "2026-12-01T00:00:00Z"),
                ("until", "2026-12-16T00:00:00Z"),
                ("limit", "1000"),
            ]))
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(ANNOTATIONS_JSON)
            .expect(expected)
            .create()
    }

    fn run_annotations(server: &mockito::Server, db: Option<&Path>) -> Vec<u8> {
        let mut buf = Vec::new();
        run(
            1,
            &["prod".to_owned()],
            Some("2026-12-01T00:00:00Z"),
            Some("2026-12-16T00:00:00Z"),
            None,
            db,
            Some("test-key"),
            Some(&server.url()),
            &mut buf,
        )
        .unwrap();
        buf
    }

    #[test]
    fn test_run_ndjson() {
        let mut server = mockito::Server::new();
        let mock = mock_annotations_endpoint(&mut server, 1);
        let rows = parse_ndjson(&run_annotations(&server, None));
        mock.assert();
        let expected: serde_json::Value = serde_json::from_str(ANNOTATIONS_JSON).unwrap();
        assert_eq!(rows, expected["data"].as_array().unwrap().as_slice());
    }

    #[test]
    fn test_run_with_db() {
        let mut server = mockito::Server::new();
        let mock = mock_annotations_endpoint(&mut server, 2);
        let (_dir, db_path) = temp_db();
        run_annotations(&server, Some(&db_path));
        run_annotations(&server, Some(&db_path));
        mock.assert();

        let conn = open_db(&db_path).unwrap();
        let rows: Vec<(i64, i64, Option<String>, i64)> = conn
            .prepare(
                "SELECT app_id, annotation_id, env, epoch(timestamp)::BIGINT
                 FROM annotations ORDER BY timestamp",
            )
            .unwrap()
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            rows,
            [
                (1, 57, None, 1_797_238_800),
                (1, 58, Some("prod".to_owned()), 1_797_343_200)
            ]
        );
    }
}
