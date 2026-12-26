//! The small helper that an AI app starts. It speaks MCP on its standard input
//! and output, and passes every call on to the EKCAD that is open. It knows the
//! tools by itself, so an AI app can start before EKCAD does.

use ekcad_view::engine::Answer;
use ekcad_view::link::{self, Trouble};
use ekcad_view::tools::{ABOUT, Sort, known, list};
use rmcp::model::{CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

#[derive(Clone)]
struct Helper {
    folder: PathBuf,
    /// Every AI app starts a helper of its own.
    session: String,
}

fn tool(t: ekcad_view::tools::Info) -> Tool {
    let schema: JsonObject = if let Value::Object(m) = t.schema { m } else { JsonObject::new() };
    let hints = ToolAnnotations::with_title(t.title).read_only(t.sort == Sort::Looks).destructive(t.sort == Sort::Asks).open_world(false);
    Tool::new(t.name, t.about, Arc::new(schema)).with_title(t.title).with_annotations(hints)
}

fn told(a: Answer) -> CallToolResult {
    let mut parts = vec![ContentBlock::text(a.text)];
    parts.extend(a.images.into_iter().map(|i| ContentBlock::image(i, "image/png")));
    if a.failed { CallToolResult::error(parts) } else { CallToolResult::success(parts) }
}

fn trouble(t: Trouble) -> &'static str {
    match t {
        Trouble::Closed => "EKCAD is not open. Ask the person to open it, then try again.",
        Trouble::Off => "The AI connection is off in EKCAD. Ask the person to open EKCAD, click AI at the top, and switch it on. Then try again.",
        Trouble::Lost => "EKCAD did not finish this. It may have been closed. Look at the design before you do it again.",
    }
}

/// Tells the waiting thread when nobody wants the answer anymore.
struct Leaving(Arc<AtomicBool>);
impl Drop for Leaving {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

impl ServerHandler for Helper {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("ekcad", env!("CARGO_PKG_VERSION")).with_title("EKCAD"))
            .with_instructions(ABOUT)
    }

    async fn list_tools(&self, _: Option<PaginatedRequestParams>, _: RequestContext<RoleServer>) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(list().into_iter().map(tool).collect()))
    }

    async fn call_tool(&self, call: CallToolRequestParams, context: RequestContext<RoleServer>) -> Result<CallToolResponse, ErrorData> {
        if known(&call.name).is_none() {
            return Err(ErrorData::invalid_params(format!("There is no tool called {}.", call.name), None));
        }
        let client = context.client_info().map_or("An AI app".into(), |c| c.title.unwrap_or(c.name));
        // Shown in EKCAD's window, so it is kept short.
        let client: String = client.chars().filter(|c| !c.is_control()).take(40).collect();
        let args = call.arguments.map_or(Value::Null, Value::Object);
        let stop = Arc::new(AtomicBool::new(false));
        let _leaving = Leaving(stop.clone());
        let me = self.clone();
        let work = tokio::task::spawn_blocking(move || link::ask(&me.folder, &me.session, &client, &call.name, args, &stop));
        let result = tokio::select! {
            r = work => r.unwrap_or(Err(Trouble::Lost)),
            _ = context.ct.cancelled() => Err(Trouble::Lost),
        };
        let result = result.map_or_else(|t| CallToolResult::error(vec![ContentBlock::text(trouble(t))]), told);
        Ok(result.into())
    }
}

/// Runs until the AI app closes the connection. `folder` is where EKCAD keeps
/// its things.
pub fn run(folder: PathBuf) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|e| e.to_string())?;
    let started = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let helper = Helper { folder, session: format!("{}-{started}", std::process::id()) };
    let done = runtime.block_on(async {
        let running = helper.serve(rmcp::transport::stdio()).await.map_err(|e| e.to_string())?;
        running.waiting().await.map(|_| ()).map_err(|e| e.to_string())
    });
    // A thread may still wait for more input, which never comes.
    runtime.shutdown_timeout(Duration::from_millis(300));
    done
}
