use std::io::Write;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::auth::{resolve_api_base_url, resolve_api_key};
use crate::utils::{
    TableDefinition, ensure_table, fetch_pages, normalize_time_bound, open_db, print_message,
    write_ndjson,
};

pub(crate) const ALERTS_TABLE: TableDefinition = TableDefinition {
    name: "alerts",
    create_sql: "CREATE TABLE alerts (
        app_id INTEGER NOT NULL,
        alert_id INTEGER NOT NULL,
        type VARCHAR NOT NULL,
        alert_rule_id INTEGER,
        name VARCHAR NOT NULL,
        env VARCHAR NOT NULL,
        triggered_at TIMESTAMPTZ NOT NULL,
        resolved_at TIMESTAMPTZ,
        muted BOOLEAN NOT NULL,
        UNIQUE (app_id, alert_id)
    )",
    refetchable: false,
};

#[derive(Deserialize, Serialize)]
struct Alert {
    id: i64,
    r#type: String,
    alert_rule_id: Option<i64>,
    name: String,
    env: String,
    triggered_at: String,
    resolved_at: Option<String>,
    muted: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    app_id: i64,
    envs: &[String],
    alert_rule_ids: &[i64],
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
    let url = format!("{api_base_url}/v2/apps/{app_id}/alerts");
    let mut query: Vec<(&str, String)> = envs.iter().map(|v| ("env", v.clone())).collect();
    query.extend(
        alert_rule_ids
            .iter()
            .map(|id| ("alert_rule_id", id.to_string())),
    );
    if let Some(since) = since {
        query.push(("since", normalize_time_bound(since)));
    }
    if let Some(until) = until {
        query.push(("until", normalize_time_bound(until)));
    }

    let Some(db_path) = db else {
        fetch_pages(&url, &api_key, &query, limit, None, |alerts: Vec<Alert>| {
            write_ndjson(&mut writer, &alerts)
        })?;
        return Ok(());
    };
    let conn = open_db(db_path)?;
    ensure_table(&conn, &ALERTS_TABLE)?;
    let mut stmt = conn.prepare(
        "INSERT OR REPLACE INTO alerts (
            app_id, alert_id, type, alert_rule_id, name, env, triggered_at, resolved_at, muted
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )?;
    let total = fetch_pages(
        &url,
        &api_key,
        &query,
        limit,
        Some("alerts"),
        |alerts: Vec<Alert>| {
            for alert in alerts {
                stmt.execute(duckdb::params![
                    app_id,
                    alert.id,
                    alert.r#type,
                    alert.alert_rule_id,
                    alert.name,
                    alert.env,
                    alert.triggered_at,
                    alert.resolved_at,
                    alert.muted,
                ])?;
            }
            Ok(())
        },
    )?;
    print_message(format!(
        "{total} alerts written to table 'alerts' in {}.",
        db_path.display()
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use mockito::Matcher;

    use super::*;
    use crate::utils::test_utils::{parse_ndjson, query_is, temp_db};

    const ALERTS_JSON: &str = r#"{"data": [
        {"id": 912, "type": "health_check_failed", "alert_rule_id": null, "name": "Health check failed",
         "env": "prod", "triggered_at": "2026-12-14T03:11:00Z", "resolved_at": null, "muted": false},
        {"id": 897, "type": "custom", "alert_rule_id": 64, "name": "High error rate", "env": "prod",
         "triggered_at": "2026-12-09T21:40:00Z", "resolved_at": "2026-12-09T22:05:00Z", "muted": true}
    ], "next_token": null}"#;

    fn mock_alerts_endpoint(server: &mut mockito::Server, expected: usize) -> mockito::Mock {
        server
            .mock("GET", "/v2/apps/1/alerts")
            .match_header("authorization", "Bearer test-key")
            .match_query(Matcher::Any)
            .match_request(query_is(&[
                ("env", "prod"),
                ("alert_rule_id", "64"),
                ("alert_rule_id", "65"),
                ("since", "2026-12-01T00:00:00Z"),
                ("limit", "1000"),
            ]))
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(ALERTS_JSON)
            .expect(expected)
            .create()
    }

    fn run_alerts(server: &mockito::Server, db: Option<&Path>) -> Vec<u8> {
        let mut buf = Vec::new();
        run(
            1,
            &["prod".to_owned()],
            &[64, 65],
            Some("2026-12-01T00:00:00Z"),
            None,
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
        let mock = mock_alerts_endpoint(&mut server, 1);
        let rows = parse_ndjson(&run_alerts(&server, None));
        mock.assert();
        let expected: serde_json::Value = serde_json::from_str(ALERTS_JSON).unwrap();
        assert_eq!(rows, expected["data"].as_array().unwrap().as_slice());
    }

    #[test]
    fn test_run_with_db() {
        let mut server = mockito::Server::new();
        let mock = mock_alerts_endpoint(&mut server, 2);
        let (_dir, db_path) = temp_db();
        run_alerts(&server, Some(&db_path));
        run_alerts(&server, Some(&db_path));
        mock.assert();

        let conn = open_db(&db_path).unwrap();
        let rows: Vec<(i64, String, Option<i64>, bool, bool)> = conn
            .prepare(
                "SELECT alert_id, type, alert_rule_id, resolved_at IS NULL, muted
                 FROM alerts WHERE app_id = 1 ORDER BY triggered_at",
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
                (897, "custom".to_owned(), Some(64), false, true),
                (912, "health_check_failed".to_owned(), None, true, false)
            ]
        );
    }
}
