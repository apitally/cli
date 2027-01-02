use std::io::Write;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::auth::{resolve_api_base_url, resolve_api_key};
use crate::utils::{TableDefinition, api_get, ensure_table, open_db, print_message, write_ndjson};

pub(crate) const APPS_TABLE: TableDefinition = TableDefinition {
    name: "apps",
    create_sql: "CREATE TABLE apps (
        app_id INTEGER NOT NULL,
        name VARCHAR NOT NULL,
        framework VARCHAR NOT NULL,
        created_at TIMESTAMPTZ NOT NULL,
        target_response_time_ms INTEGER NOT NULL,
        UNIQUE (app_id)
    )",
    refetchable: true,
};

pub(crate) const APP_ENVS_TABLE: TableDefinition = TableDefinition {
    name: "app_envs",
    create_sql: "CREATE TABLE app_envs (
        app_id INTEGER NOT NULL,
        name VARCHAR NOT NULL,
        created_at TIMESTAMPTZ NOT NULL,
        last_seen_at TIMESTAMPTZ,
        UNIQUE (app_id, name)
    )",
    refetchable: true,
};

#[derive(Deserialize)]
struct AppsResponse {
    data: Vec<App>,
}

#[derive(Deserialize, Serialize)]
struct App {
    id: i64,
    name: String,
    framework: String,
    created_at: String,
    target_response_time_ms: i64,
    envs: Vec<AppEnv>,
}

#[derive(Deserialize, Serialize)]
struct AppEnv {
    name: String,
    created_at: String,
    last_seen_at: Option<String>,
}

pub fn run(
    db: Option<&Path>,
    api_key: Option<&str>,
    api_base_url: Option<&str>,
    writer: impl Write,
) -> Result<()> {
    let api_key = resolve_api_key(api_key)?;
    let api_base_url = resolve_api_base_url(api_base_url);
    let url = format!("{api_base_url}/v2/apps");
    let apps = api_get(&url, &api_key, &[])?
        .body_mut()
        .read_json::<AppsResponse>()?
        .data;

    let Some(db_path) = db else {
        return write_ndjson(writer, &apps);
    };
    let conn = open_db(db_path)?;
    ensure_table(&conn, &APPS_TABLE)?;
    ensure_table(&conn, &APP_ENVS_TABLE)?;
    let mut app_stmt = conn.prepare(
        "INSERT OR REPLACE INTO apps (app_id, name, framework, created_at, target_response_time_ms)
         VALUES (?, ?, ?, ?, ?)",
    )?;
    let mut env_stmt = conn.prepare(
        "INSERT OR REPLACE INTO app_envs (app_id, name, created_at, last_seen_at)
         VALUES (?, ?, ?, ?)",
    )?;
    for app in &apps {
        app_stmt.execute(duckdb::params![
            app.id,
            app.name,
            app.framework,
            app.created_at,
            app.target_response_time_ms,
        ])?;
        for env in &app.envs {
            env_stmt.execute(duckdb::params![
                app.id,
                env.name,
                env.created_at,
                env.last_seen_at,
            ])?;
        }
    }
    print_message(format!(
        "{} apps written to tables 'apps' and 'app_envs' in {}.",
        apps.len(),
        db_path.display(),
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::test_utils::{parse_ndjson, temp_db};

    const APPS_JSON: &str = r#"{"data": [{
        "id": 1, "name": "Test App", "framework": "FastAPI", "target_response_time_ms": 500,
        "suspended": false, "suspended_reasons": [],
        "setup_guide_url": "https://docs.apitally.io/setup-guides/fastapi.md",
        "created_at": "2025-01-01T00:00:00Z",
        "envs": [
            {"name": "prod", "online": true, "created_at": "2025-01-01T00:00:00Z",
             "last_seen_at": "2025-06-01T12:00:00Z", "liveness_check": null,
             "health_check": {"url": null, "enabled": false, "state": "disabled"}},
            {"name": "dev", "online": null, "created_at": "2025-02-01T00:00:00Z",
             "last_seen_at": null, "liveness_check": null,
             "health_check": {"url": null, "enabled": false, "state": "disabled"}}
        ]
    }]}"#;

    fn mock_apps_endpoint(server: &mut mockito::Server, expected: usize) -> mockito::Mock {
        server
            .mock("GET", "/v2/apps")
            .match_header("authorization", "Bearer test-key")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(APPS_JSON)
            .expect(expected)
            .create()
    }

    #[test]
    fn test_run_ndjson() {
        let mut server = mockito::Server::new();
        let mock = mock_apps_endpoint(&mut server, 1);

        let mut buf = Vec::new();
        run(None, Some("test-key"), Some(&server.url()), &mut buf).unwrap();
        mock.assert();

        let rows = parse_ndjson(&buf);
        assert_eq!(
            rows,
            [serde_json::json!({
                "id": 1, "name": "Test App", "framework": "FastAPI",
                "created_at": "2025-01-01T00:00:00Z", "target_response_time_ms": 500,
                "envs": [
                    {"name": "prod", "created_at": "2025-01-01T00:00:00Z", "last_seen_at": "2025-06-01T12:00:00Z"},
                    {"name": "dev", "created_at": "2025-02-01T00:00:00Z", "last_seen_at": null}
                ]
            })]
        );
    }

    #[test]
    fn test_run_with_db() {
        let mut server = mockito::Server::new();
        let mock = mock_apps_endpoint(&mut server, 2);
        let (_dir, db_path) = temp_db();

        // Tables of an older version are recreated, keeping other tables
        let conn = open_db(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE apps (app_id INTEGER NOT NULL, name TEXT NOT NULL, framework TEXT NOT NULL,
                client_id TEXT NOT NULL, created_at TIMESTAMPTZ NOT NULL, UNIQUE (app_id));
             INSERT INTO apps VALUES (1, 'Old', 'Flask', 'abc', '2024-01-01');
             CREATE TABLE app_envs (app_id INTEGER NOT NULL, app_env_id INTEGER NOT NULL,
                name TEXT NOT NULL, created_at TIMESTAMPTZ NOT NULL, last_sync_at TIMESTAMPTZ,
                UNIQUE (app_id, app_env_id));
             CREATE TABLE other (id INTEGER);",
        )
        .unwrap();
        drop(conn);

        for _ in 0..2 {
            run(
                Some(&db_path),
                Some("test-key"),
                Some(&server.url()),
                Vec::new(),
            )
            .unwrap();
        }
        mock.assert();

        let conn = open_db(&db_path).unwrap();
        let app: (String, i64) = conn
            .query_row(
                "SELECT name, target_response_time_ms FROM apps WHERE app_id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(app, ("Test App".to_owned(), 500));
        let envs: Vec<(String, bool)> = conn
            .prepare(
                "SELECT name, last_seen_at IS NULL FROM app_envs WHERE app_id = 1 ORDER BY name",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(envs, [("dev".to_owned(), true), ("prod".to_owned(), false)]);
        let other_tables: i64 = conn
            .query_row(
                "SELECT count(*) FROM information_schema.tables WHERE table_name = 'other'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(other_tables, 1);
    }
}
