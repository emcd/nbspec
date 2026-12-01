//! SEP-2575 discover-probe regression: a `server/discover` request
//! sent before `initialize` must be answered with a discovery result
//! instead of terminating the server, and the normal
//! initialize-first flow must keep working afterwards.

use super::harness::Fixture;
use super::mcp_client::McpHarness;

#[tokio::test]
async fn mcp_server_answers_discover_before_initialize() {
    let fixture = Fixture::new();
    let mut harness = McpHarness::spawn_uninitialized(&fixture).await;
    let response = harness.discover().await;
    let result = response
        .get("result")
        .expect("discover response must contain result");
    assert!(
        result
            .get("supportedVersions")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|versions| versions
                .iter()
                .any(|v| v.as_str() == Some("2026-07-28"))),
        "discover result advertises 2026-07-28: {result}"
    );
    // The server survives the pre-initialize probe: the normal
    // initialize-first flow works on the same connection.
    harness.initialize().await;
    let tools = harness.list_tools().await;
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .expect("result.tools array")
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool name"))
        .collect();
    for verb in [
        "create", "display", "validate", "render", "merge", "review",
        "import", "export",
    ] {
        assert!(names.contains(&verb), "tool {verb} listed: {names:?}");
    }
}
