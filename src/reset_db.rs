use std::path::Path;

use anyhow::Result;

use crate::utils::{ensure_table, open_db};
use crate::{
    alerts, annotations, application_logs, apps, consumer_groups, consumers, endpoints, metrics,
    request_logs, spans,
};

pub fn run(db: &Path) -> Result<()> {
    let conn = open_db(db)?;
    let tables: Vec<String> = conn
        .prepare("SELECT table_name FROM information_schema.tables WHERE table_schema = 'main'")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let drops: String = tables
        .iter()
        .map(|t| format!("DROP TABLE \"{t}\";"))
        .collect();
    conn.execute_batch(&drops)?;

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
        &spans::SPANS_TABLE,
        &application_logs::APPLICATION_LOGS_TABLE,
    ] {
        ensure_table(&conn, table)?;
    }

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

        // Seed with a pre-existing table and row
        let conn = open_db(&db_path).unwrap();
        conn.execute_batch("CREATE TABLE apps (app_id INTEGER); INSERT INTO apps VALUES (1);")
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
                "application_logs",
                "apps",
                "consumer_groups",
                "consumers",
                "endpoints",
                "metrics",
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
