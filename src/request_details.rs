use std::io::{Read, Write};

use anyhow::Result;

use crate::auth::{resolve_api_base_url, resolve_api_key};
use crate::utils::api_get;

pub fn run(
    app_id: i64,
    request_uuid: &str,
    api_key: Option<&str>,
    api_base_url: Option<&str>,
    mut writer: impl Write,
) -> Result<()> {
    let api_key = resolve_api_key(api_key)?;
    let api_base_url = resolve_api_base_url(api_base_url);
    let url = format!("{api_base_url}/v2/apps/{app_id}/request-logs/{request_uuid}");
    let response = api_get(&url, &api_key, &[])?;
    let mut details = Vec::new();
    response
        .into_body()
        .into_reader()
        .read_to_end(&mut details)?;
    writer.write_all(details.trim_ascii_end())?;
    writeln!(writer)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUEST_DETAILS_JSON: &str = r#"{"request_uuid":"6aa45b84-35a3-4fb9-b5ae-30f514babdcd","timestamp":"2026-12-16T08:57:04.079Z","env":"prod","method":"POST","path":"/orders","url":"https://api.example.com/orders","status_code":500,"response_time_ms":185,"request_size_bytes":15,"response_size_bytes":34,"request_headers":[["Content-Type","application/json"]],"request_body":"{\"book_id\":201}","response_headers":[["Content-Type","application/json"]],"response_body":"{\"detail\":\"Internal Server Error\"}","client_ip":"203.0.113.67","client_country_iso_code":"US","custom_attributes":{"tenant":"acme"},"consumer":{"id":4518,"identifier":"bob@example.com","name":"Bob Miller","group":"Pro","attributes":{"region":"eu"}},"exception":{"type":"KeyError","message":"'price'","stacktrace":"Traceback ...","sentry_event_id":null},"trace_id":"e251e75f07d36cc0d93186861bfc2109","logs":[{"timestamp":"2026-12-16T08:57:04.101Z","level":"ERROR","logger":"app.orders","file":"orders.py","line":42,"message":"Order failed"}],"spans":[{"trace_id":"e251e75f07d36cc0d93186861bfc2109","span_id":"9c4a1f0b6d2e7a35","parent_span_id":null,"env":"prod","name":"POST /orders","kind":"SERVER","status":"ERROR","start_time":"2026-12-16T08:57:04.079000001Z","end_time":"2026-12-16T08:57:04.264000000Z","duration_ns":184999999,"attributes":{"http.route":"/orders"},"events":[],"scope_name":"apitally","scope_version":"1.0.2"}]}"#;

    #[test]
    fn test_run_json() {
        let mut server = mockito::Server::new();
        let mock = server
            .mock(
                "GET",
                "/v2/apps/1/request-logs/6aa45b84-35a3-4fb9-b5ae-30f514babdcd",
            )
            .match_query(mockito::Matcher::Missing)
            .match_header("authorization", "Bearer test-key")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(REQUEST_DETAILS_JSON)
            .expect(1)
            .create();

        let mut buf = Vec::new();
        run(
            1,
            "6aa45b84-35a3-4fb9-b5ae-30f514babdcd",
            Some("test-key"),
            Some(&server.url()),
            &mut buf,
        )
        .unwrap();
        mock.assert();

        assert_eq!(buf, format!("{REQUEST_DETAILS_JSON}\n").as_bytes());
        let output: serde_json::Value = serde_json::from_slice(&buf).unwrap();
        assert_eq!(output["consumer"]["identifier"], "bob@example.com");
        assert_eq!(
            output["response_body"],
            "{\"detail\":\"Internal Server Error\"}"
        );
        assert_eq!(output["logs"][0]["message"], "Order failed");
        assert_eq!(
            output["spans"][0]["start_time"],
            "2026-12-16T08:57:04.079000001Z"
        );
    }
}
