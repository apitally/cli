use std::io::Write;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::auth::{resolve_api_base_url, resolve_api_key};
use crate::utils::{
    TableDefinition, ensure_table, fetch_pages, open_db, print_message, write_ndjson,
};

pub(crate) const ENDPOINTS_TABLE: TableDefinition = TableDefinition {
    name: "endpoints",
    create_sql: "CREATE TABLE endpoints (
        app_id INTEGER NOT NULL,
        method VARCHAR NOT NULL,
        path VARCHAR NOT NULL,
        summary VARCHAR,
        description VARCHAR,
        excluded BOOLEAN NOT NULL,
        target_response_time_ms INTEGER,
        expected_error_status_codes INTEGER[] NOT NULL,
        UNIQUE (app_id, method, path)
    )",
    refetchable: true,
};

#[derive(Deserialize, Serialize)]
struct Endpoint {
    method: String,
    path: String,
    summary: Option<String>,
    description: Option<String>,
    excluded: bool,
    target_response_time_ms: Option<i64>,
    expected_error_status_codes: Vec<i64>,
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    app_id: i64,
    envs: &[String],
    methods: &[String],
    paths: &[String],
    limit: Option<u64>,
    db: Option<&Path>,
    api_key: Option<&str>,
    api_base_url: Option<&str>,
    mut writer: impl Write,
) -> Result<()> {
    let api_key = resolve_api_key(api_key)?;
    let api_base_url = resolve_api_base_url(api_base_url);
    let url = format!("{api_base_url}/v2/apps/{app_id}/endpoints");
    let mut query: Vec<(&str, String)> = envs.iter().map(|v| ("env", v.clone())).collect();
    query.extend(methods.iter().map(|v| ("method", v.trim().to_owned())));
    query.extend(paths.iter().map(|v| ("path", v.clone())));

    let Some(db_path) = db else {
        fetch_pages(
            &url,
            &api_key,
            &query,
            limit,
            None,
            |endpoints: Vec<Endpoint>| write_ndjson(&mut writer, &endpoints),
        )?;
        return Ok(());
    };
    let conn = open_db(db_path)?;
    ensure_table(&conn, &ENDPOINTS_TABLE)?;
    let mut stmt = conn.prepare(
        "INSERT OR REPLACE INTO endpoints (
            app_id, method, path, summary, description, excluded, target_response_time_ms,
            expected_error_status_codes
        ) VALUES (?, ?, ?, ?, ?, ?, ?, CAST(? AS INTEGER[]))",
    )?;
    let total = fetch_pages(
        &url,
        &api_key,
        &query,
        limit,
        Some("endpoints"),
        |endpoints: Vec<Endpoint>| {
            for endpoint in endpoints {
                stmt.execute(duckdb::params![
                    app_id,
                    endpoint.method,
                    endpoint.path,
                    endpoint.summary,
                    endpoint.description,
                    endpoint.excluded,
                    endpoint.target_response_time_ms,
                    serde_json::to_string(&endpoint.expected_error_status_codes)?,
                ])?;
            }
            Ok(())
        },
    )?;
    print_message(format!(
        "{total} endpoints written to table 'endpoints' in {}.",
        db_path.display()
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use mockito::Matcher;

    use super::*;
    use crate::utils::test_utils::{parse_ndjson, query_is, temp_db};

    const ENDPOINTS_JSON: &str = r#"{"data": [
        {"method": "GET", "path": "/books/{book_id}", "summary": "Get a book",
         "description": "Returns the book.", "excluded": false, "target_response_time_ms": null,
         "expected_error_status_codes": [404, 409]},
        {"method": "POST", "path": "/orders", "summary": null, "description": null,
         "excluded": true, "target_response_time_ms": 800, "expected_error_status_codes": []}
    ], "next_token": null}"#;

    fn mock_endpoints_endpoint(server: &mut mockito::Server, expected: usize) -> mockito::Mock {
        server
            .mock("GET", "/v2/apps/1/endpoints")
            .match_header("authorization", "Bearer test-key")
            .match_query(Matcher::Any)
            .match_request(query_is(&[
                ("env", "prod"),
                ("method", "GET"),
                ("method", "POST"),
                ("path", "/books*"),
                ("path", "/orders"),
                ("limit", "5"),
            ]))
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(ENDPOINTS_JSON)
            .expect(expected)
            .create()
    }

    fn run_endpoints(server: &mockito::Server, db: Option<&Path>) -> Vec<u8> {
        let mut buf = Vec::new();
        run(
            1,
            &["prod".to_owned()],
            &["GET ".to_owned(), " POST".to_owned()],
            &["/books*".to_owned(), "/orders".to_owned()],
            Some(5),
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
        let mock = mock_endpoints_endpoint(&mut server, 1);
        let rows = parse_ndjson(&run_endpoints(&server, None));
        mock.assert();
        let expected: serde_json::Value = serde_json::from_str(ENDPOINTS_JSON).unwrap();
        assert_eq!(rows, expected["data"].as_array().unwrap().as_slice());
    }

    #[test]
    fn test_run_with_db() {
        let mut server = mockito::Server::new();
        let mock = mock_endpoints_endpoint(&mut server, 2);
        let (_dir, db_path) = temp_db();
        run_endpoints(&server, Some(&db_path));
        run_endpoints(&server, Some(&db_path));
        mock.assert();

        let conn = open_db(&db_path).unwrap();
        type EndpointRow = (String, Option<String>, bool, Option<i64>, String);
        let rows: Vec<EndpointRow> = conn
            .prepare(
                "SELECT method || ' ' || path, summary, excluded, target_response_time_ms,
                    expected_error_status_codes::VARCHAR
                 FROM endpoints WHERE app_id = 1 ORDER BY path",
            )
            .unwrap()
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            rows,
            [
                (
                    "GET /books/{book_id}".to_owned(),
                    Some("Get a book".to_owned()),
                    false,
                    None,
                    "[404, 409]".to_owned()
                ),
                (
                    "POST /orders".to_owned(),
                    None,
                    true,
                    Some(800),
                    "[]".to_owned()
                ),
            ]
        );
    }
}
