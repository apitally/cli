use std::path::Path;

use anyhow::Result;

use crate::utils::open_db;
use crate::{
    alerts, annotations, application_logs, apps, consumer_groups, consumers, endpoints, metrics,
    request_logs, spans,
};

pub fn run(db: &Path) -> Result<()> {
    let mut conn = open_db(db)?;
    let tx = conn.transaction()?;
    for table in [
        &apps::APPS_TABLE,
        &apps::APP_ENVS_TABLE,
        &consumers::CONSUMERS_TABLE,
        &consumer_groups::CONSUMER_GROUPS_TABLE,
        &endpoints::ENDPOINTS_TABLE,
        &annotations::ANNOTATIONS_TABLE,
        &alerts::ALERTS_TABLE,
        &metrics::METRICS_TABLE,
        &request_logs::REQUEST_LOGS_TABLE,
        &application_logs::APPLICATION_LOGS_TABLE,
        &spans::SPANS_TABLE,
    ] {
        tx.execute_batch(&format!("DROP TABLE IF EXISTS {};", table.name))?;
        tx.execute_batch(table.create_sql)?;
    }
    tx.commit()?;

    eprintln!("Database reset: {}", db.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::test_utils;

    #[test]
    fn test_run() {
        let (_dir, db_path) = test_utils::temp_db();

        // Seed with a pre-existing table and row, and objects the CLI doesn't manage
        let conn = open_db(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE apps (app_id INTEGER); INSERT INTO apps VALUES (1);
             CREATE TABLE notes (note VARCHAR); CREATE VIEW app_ids AS SELECT app_id FROM apps;",
        )
        .unwrap();
        drop(conn);

        run(&db_path).unwrap();

        let conn = open_db(&db_path).unwrap();
        let tables: Vec<String> = conn
            .prepare("SELECT table_name FROM information_schema.tables WHERE table_schema = 'main' ORDER BY table_name")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(
            tables,
            vec![
                "alerts",
                "annotations",
                "app_envs",
                "app_ids",
                "application_logs",
                "apps",
                "consumer_groups",
                "consumers",
                "endpoints",
                "metrics",
                "notes",
                "request_logs",
                "spans"
            ]
        );

        let count: i64 = conn
            .prepare("SELECT COUNT(*) FROM apps")
            .unwrap()
            .query_row([], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }
}
