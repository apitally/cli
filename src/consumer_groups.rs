use std::io::Write;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::auth::{resolve_api_base_url, resolve_api_key};
use crate::utils::{
    TableDefinition, ensure_table, fetch_pages, open_db, print_message, write_ndjson,
};

pub(crate) const CONSUMER_GROUPS_TABLE: TableDefinition = TableDefinition {
    name: "consumer_groups",
    create_sql: "CREATE TABLE consumer_groups (
        app_id INTEGER NOT NULL,
        consumer_group_id INTEGER NOT NULL,
        name VARCHAR NOT NULL,
        consumers BIGINT NOT NULL,
        UNIQUE (app_id, consumer_group_id)
    )",
    refetchable: true,
};

#[derive(Deserialize, Serialize)]
struct ConsumerGroup {
    id: i64,
    name: String,
    consumers: i64,
}

pub fn run(
    app_id: i64,
    names: &[String],
    limit: Option<u64>,
    db: Option<&Path>,
    api_key: Option<&str>,
    api_base_url: Option<&str>,
    mut writer: impl Write,
) -> Result<()> {
    let api_key = resolve_api_key(api_key)?;
    let api_base_url = resolve_api_base_url(api_base_url);
    let url = format!("{api_base_url}/v2/apps/{app_id}/consumer-groups");
    let query: Vec<(&str, String)> = names.iter().map(|v| ("name", v.clone())).collect();

    let Some(db_path) = db else {
        fetch_pages(
            &url,
            &api_key,
            &query,
            limit,
            None,
            |groups: Vec<ConsumerGroup>| write_ndjson(&mut writer, &groups),
        )?;
        return Ok(());
    };
    let conn = open_db(db_path)?;
    ensure_table(&conn, &CONSUMER_GROUPS_TABLE)?;
    let mut stmt = conn.prepare(
        "INSERT OR REPLACE INTO consumer_groups (app_id, consumer_group_id, name, consumers)
         VALUES (?, ?, ?, ?)",
    )?;
    let total = fetch_pages(
        &url,
        &api_key,
        &query,
        limit,
        Some("consumer groups"),
        |groups: Vec<ConsumerGroup>| {
            for group in groups {
                stmt.execute(duckdb::params![
                    app_id,
                    group.id,
                    group.name,
                    group.consumers
                ])?;
            }
            Ok(())
        },
    )?;
    print_message(format!(
        "{total} consumer groups written to table 'consumer_groups' in {}.",
        db_path.display()
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use mockito::Matcher;

    use super::*;
    use crate::utils::test_utils::{parse_ndjson, query_is, temp_db};

    const GROUPS_JSON: &str = r#"{"data": [
        {"id": 31, "name": "Enterprise", "consumers": 12},
        {"id": 30, "name": "Pro, annual", "consumers": 96}
    ], "next_token": null}"#;

    fn mock_groups_endpoint(server: &mut mockito::Server, expected: usize) -> mockito::Mock {
        server
            .mock("GET", "/v2/apps/1/consumer-groups")
            .match_header("authorization", "Bearer test-key")
            .match_query(Matcher::Any)
            .match_request(query_is(&[
                ("name", "Enterprise"),
                ("name", "Pro, annual"),
                ("limit", "1000"),
            ]))
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(GROUPS_JSON)
            .expect(expected)
            .create()
    }

    fn run_groups(server: &mockito::Server, db: Option<&Path>) -> Vec<u8> {
        let mut buf = Vec::new();
        run(
            1,
            &["Enterprise".to_owned(), "Pro, annual".to_owned()],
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
        let mock = mock_groups_endpoint(&mut server, 1);
        let rows = parse_ndjson(&run_groups(&server, None));
        mock.assert();
        assert_eq!(
            rows,
            [
                serde_json::json!({"id": 31, "name": "Enterprise", "consumers": 12}),
                serde_json::json!({"id": 30, "name": "Pro, annual", "consumers": 96}),
            ]
        );
    }

    #[test]
    fn test_run_with_db() {
        let mut server = mockito::Server::new();
        let mock = mock_groups_endpoint(&mut server, 2);
        let (_dir, db_path) = temp_db();
        run_groups(&server, Some(&db_path));
        run_groups(&server, Some(&db_path));
        mock.assert();

        let conn = open_db(&db_path).unwrap();
        let rows: Vec<(i64, i64, String, i64)> = conn
            .prepare(
                "SELECT app_id, consumer_group_id, name, consumers FROM consumer_groups ORDER BY 2",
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
                (1, 30, "Pro, annual".to_owned(), 96),
                (1, 31, "Enterprise".to_owned(), 12)
            ]
        );
    }
}
