use std::io::Write;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::auth::{resolve_api_base_url, resolve_api_key};
use crate::utils::api_get;

#[derive(Deserialize, Serialize)]
struct TeamResponse {
    id: i64,
    name: String,
}

#[derive(Serialize)]
struct WhoamiResponse {
    team: TeamResponse,
}

pub fn run(
    api_key: Option<&str>,
    api_base_url: Option<&str>,
    mut writer: impl Write,
) -> Result<()> {
    let api_key = resolve_api_key(api_key)?;
    let api_base_url = resolve_api_base_url(api_base_url);
    let url = format!("{api_base_url}/v2/team");
    let mut response = api_get(&url, &api_key, &[])?;
    let team: TeamResponse = response.body_mut().read_json()?;
    let output = WhoamiResponse { team };
    serde_json::to_writer(&mut writer, &output)?;
    writeln!(writer)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_run() {
        let mut server = mockito::Server::new();
        let mock = server
            .mock("GET", "/v2/team")
            .match_header("authorization", "Bearer test-key")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(
                r#"{"id":1,"name":"Test Team","plan":{"name":"Starter plan"},"integrations":{"slack":null}}"#,
            )
            .create();

        let mut buf = Vec::new();
        run(Some("test-key"), Some(&server.url()), &mut buf).unwrap();
        mock.assert();

        assert_eq!(buf, b"{\"team\":{\"id\":1,\"name\":\"Test Team\"}}\n");
    }
}
