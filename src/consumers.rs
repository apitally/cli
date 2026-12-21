use std::io::Write;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::auth::{resolve_api_base_url, resolve_api_key};
use crate::utils::{
    TableDefinition, ensure_table, fetch_pages, normalize_time_bound, open_db, print_message,
    write_ndjson,
};

pub(crate) const CONSUMERS_TABLE: TableDefinition = TableDefinition {
    name: "consumers",
    create_sql: "CREATE TABLE consumers (
        app_id INTEGER NOT NULL,
        consumer_id INTEGER NOT NULL,
        identifier VARCHAR NOT NULL,
        name VARCHAR NOT NULL,
        \"group\" VARCHAR,
        attributes JSON,
        created_at TIMESTAMPTZ NOT NULL,
        last_request_at TIMESTAMPTZ,
        UNIQUE (app_id, consumer_id)
    )",
    refetchable: true,
};

#[derive(Deserialize, Serialize)]
struct Consumer {
    id: i64,
    identifier: String,
    name: String,
    group: Option<String>,
    attributes: serde_json::Value,
    created_at: String,
    last_request_at: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    app_id: i64,
    ids: &[i64],
    identifiers: &[String],
    names: &[String],
    groups: &[String],
    requests_since: Option<&str>,
    limit: Option<u64>,
    db: Option<&Path>,
    api_key: Option<&str>,
    api_base_url: Option<&str>,
    mut writer: impl Write,
) -> Result<()> {
    let api_key = resolve_api_key(api_key)?;
    let api_base_url = resolve_api_base_url(api_base_url);
    let url = format!("{api_base_url}/v2/apps/{app_id}/consumers");
    let mut query: Vec<(&str, String)> = ids.iter().map(|id| ("id", id.to_string())).collect();
    query.extend(identifiers.iter().map(|v| ("identifier", v.clone())));
    query.extend(names.iter().map(|v| ("name", v.clone())));
    query.extend(groups.iter().map(|v| ("group", v.clone())));
    if let Some(since) = requests_since {
        query.push(("requests_since", normalize_time_bound(since)));
    }

    let Some(db_path) = db else {
        fetch_pages(
            &url,
            &api_key,
            &query,
            limit,
            None,
            |consumers: Vec<Consumer>| write_ndjson(&mut writer, &consumers),
        )?;
        return Ok(());
    };
    let conn = open_db(db_path)?;
    ensure_table(&conn, &CONSUMERS_TABLE)?;
    let mut stmt = conn.prepare(
        "INSERT OR REPLACE INTO consumers (
            app_id, consumer_id, identifier, name, \"group\", attributes, created_at, last_request_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )?;
    let total = fetch_pages(
        &url,
        &api_key,
        &query,
        limit,
        Some("consumers"),
        |consumers: Vec<Consumer>| {
            for consumer in consumers {
                stmt.execute(duckdb::params![
                    app_id,
                    consumer.id,
                    consumer.identifier,
                    consumer.name,
                    consumer.group,
                    consumer.attributes.to_string(),
                    consumer.created_at,
                    consumer.last_request_at,
                ])?;
            }
            Ok(())
        },
    )?;
    print_message(format!(
        "{total} consumers written to table 'consumers' in {}.",
        db_path.display()
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use mockito::Matcher;

    use super::*;
    use crate::utils::test_utils::{parse_ndjson, query_is, temp_db};

    const PAGE1_JSON: &str = r#"{
        "data": [
            {"id": 2, "identifier": "user-2", "name": "User Two", "group": "Admins",
             "attributes": {"plan": "pro"}, "created_at": "2025-02-01T00:00:00Z",
             "last_request_at": "2025-06-15T12:00:00Z"},
            {"id": 1, "identifier": "user-1", "name": "User One", "group": null,
             "attributes": {}, "created_at": "2025-01-01T00:00:00Z", "last_request_at": null}
        ],
        "next_token": "token123"
    }"#;
    const PAGE2_JSON: &str = r#"{
        "data": [
            {"id": 3, "identifier": "user-3", "name": "User, Three", "group": null,
             "attributes": {}, "created_at": "2024-12-01T00:00:00Z", "last_request_at": null}
        ],
        "next_token": "token456"
    }"#;

    fn mock_page(
        server: &mut mockito::Server,
        page_size: &str,
        next_token: Option<&str>,
        body: &str,
    ) -> mockito::Mock {
        let mut query = vec![
            ("id", "1"),
            ("id", "2"),
            ("name", "User, *"),
            ("requests_since", "2025-01-01T00:00:00Z"),
            ("limit", page_size),
        ];
        if let Some(token) = next_token {
            query.push(("next_token", token));
        }
        server
            .mock("GET", "/v2/apps/1/consumers")
            .match_header("authorization", "Bearer test-key")
            .match_query(Matcher::Any)
            .match_request(query_is(&query))
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(body)
            .expect(1)
            .create()
    }

    fn run_consumers(server: &mockito::Server, limit: Option<u64>, db: Option<&Path>) -> Vec<u8> {
        let mut buf = Vec::new();
        run(
            1,
            &[1, 2],
            &[],
            &["User, *".to_owned()],
            &[],
            Some("2025-01-01T00:00:00Z"),
            limit,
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
        // A limit of 3 ends on the second page, without fetching a third
        let mut server = mockito::Server::new();
        let page1 = mock_page(&mut server, "3", None, PAGE1_JSON);
        let page2 = mock_page(&mut server, "1", Some("token123"), PAGE2_JSON);

        let rows = parse_ndjson(&run_consumers(&server, Some(3), None));
        page1.assert();
        page2.assert();
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows[0],
            serde_json::json!({
                "id": 2, "identifier": "user-2", "name": "User Two", "group": "Admins",
                "attributes": {"plan": "pro"}, "created_at": "2025-02-01T00:00:00Z",
                "last_request_at": "2025-06-15T12:00:00Z"
            })
        );
        assert!(rows[1]["group"].is_null());
        assert!(rows[1]["last_request_at"].is_null());
        assert_eq!(rows[2]["name"], "User, Three");
    }

    #[test]
    fn test_run_with_db() {
        let mut server = mockito::Server::new();
        let page1 = mock_page(&mut server, "1000", None, PAGE1_JSON);
        let page2 = mock_page(
            &mut server,
            "1000",
            Some("token123"),
            &PAGE2_JSON.replace("\"token456\"", "null"),
        );
        let (_dir, db_path) = temp_db();
        let conn = open_db(&db_path).unwrap();
        ensure_table(&conn, &CONSUMERS_TABLE).unwrap();
        conn.execute_batch(
            "INSERT INTO consumers VALUES
                (1, 1, 'user-1', 'Old name', 'Old group', '{}', '2025-01-01', '2025-01-02'),
                (1, 99, 'user-99', 'Other', NULL, '{}', '2025-01-01', NULL),
                (2, 1, 'user-1', 'Other app', NULL, '{}', '2025-01-01', NULL)",
        )
        .unwrap();
        drop(conn);

        assert!(run_consumers(&server, None, Some(&db_path)).is_empty());
        page1.assert();
        page2.assert();

        let conn = open_db(&db_path).unwrap();
        type ConsumerRow = (i64, i64, String, Option<String>, Option<String>, bool);
        let rows: Vec<ConsumerRow> = conn
            .prepare(
                "SELECT app_id, consumer_id, name, \"group\", attributes->>'$.plan',
                    last_request_at IS NULL
                 FROM consumers ORDER BY app_id, consumer_id",
            )
            .unwrap()
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            rows,
            [
                (1, 1, "User One".to_owned(), None, None, true),
                (
                    1,
                    2,
                    "User Two".to_owned(),
                    Some("Admins".to_owned()),
                    Some("pro".to_owned()),
                    false
                ),
                (1, 3, "User, Three".to_owned(), None, None, true),
                (1, 99, "Other".to_owned(), None, None, true),
                (2, 1, "Other app".to_owned(), None, None, true),
            ]
        );
    }
}
