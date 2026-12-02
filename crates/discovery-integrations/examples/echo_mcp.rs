//! Tiny stdio MCP server used by `discovery-integrations` tests.
//!
//! Tools: `echo` (text), `add` (structured), `pixel` (image), `fail` (isError), `slow`.
//! Run: `cargo run -p discovery-ai-integrations --example echo_mcp` (speaks JSON-RPC on stdio).

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, ServerCapabilities, ServerConfig};
use rmcp::{ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router};

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct EchoArgs {
    /// Text to echo back.
    text: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct AddArgs {
    a: i64,
    b: i64,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct SlowArgs {
    millis: u64,
}

#[derive(Clone)]
struct Echo {
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl Echo {
    #[tool(
        description = "Echo the given text back.",
        annotations(read_only_hint = true)
    )]
    fn echo(&self, Parameters(EchoArgs { text }): Parameters<EchoArgs>) -> String {
        format!("echo: {text}")
    }

    #[tool(description = "Add two integers; returns structured content.")]
    fn add(&self, Parameters(AddArgs { a, b }): Parameters<AddArgs>) -> CallToolResult {
        let mut r = CallToolResult::success(vec![ContentBlock::text(format!("{}", a + b))]);
        r.structured_content = Some(serde_json::json!({ "sum": a + b }));
        r
    }

    #[tool(description = "Return a 1x1 PNG image.")]
    fn pixel(&self) -> CallToolResult {
        const PNG_1X1: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        CallToolResult::success(vec![
            ContentBlock::text("a pixel"),
            ContentBlock::image(PNG_1X1, "image/png"),
        ])
    }

    #[tool(description = "Always fails with isError=true.")]
    fn fail(&self) -> CallToolResult {
        CallToolResult::error(vec![ContentBlock::text("this tool always fails")])
    }

    #[tool(description = "Sleep for the given milliseconds, then answer.")]
    async fn slow(&self, Parameters(SlowArgs { millis }): Parameters<SlowArgs>) -> String {
        tokio::time::sleep(std::time::Duration::from_millis(millis)).await;
        "done".into()
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Echo {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_instructions("Echo test server")
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let server = Echo {
        tool_router: Echo::tool_router(),
    }
    .serve(rmcp::transport::stdio())
    .await?;
    server.waiting().await?;
    Ok(())
}
