use crate::simplify::simplify_json_schema;
use crate::{SimplifyMode, SimplifyOptions, strip_strict_nulls};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CompleteRequestParams, CompleteResult,
    CustomNotification, CustomRequest, CustomResult, GetPromptRequestParams, GetPromptResponse,
    InitializeRequestParams, InitializeResult, ListPromptsResult, ListResourceTemplatesResult,
    ListResourcesResult, ListToolsResult, PaginatedRequestParams, ProgressNotificationParam,
    ReadResourceRequestParams, ReadResourceResponse, ServerConfig, Tool,
};
use rmcp::service::{NotificationContext, RequestContext, RoleServer};
use rmcp::{ErrorData, ServerHandler};
use serde_json::Value;
use std::sync::Arc;

/// Options for [`LeanServer`] and [`lean_tool`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeanRmcpOptions {
    pub simplify: SimplifyOptions,
    /// Also simplify `tool.output_schema` when present. Default: `true`.
    pub include_output_schema: bool,
}

impl Default for LeanRmcpOptions {
    fn default() -> Self {
        Self {
            simplify: SimplifyOptions::default(),
            include_output_schema: true,
        }
    }
}

/// Simplifies an `rmcp::model::Tool`'s `input_schema` (and `output_schema` by default) in place.
pub fn lean_tool(mut tool: Tool, options: &LeanRmcpOptions) -> Tool {
    let raw_in = Value::Object((*tool.input_schema).clone());
    if let Value::Object(lean_in) = simplify_json_schema(&raw_in, &options.simplify) {
        tool.input_schema = Arc::new(lean_in);
    }

    if options.include_output_schema
        && let Some(out_schema) = tool.output_schema.take()
    {
        let raw_out = Value::Object((*out_schema).clone());
        let next_out = match simplify_json_schema(&raw_out, &options.simplify) {
            Value::Object(lean_out) => Arc::new(lean_out),
            _ => out_schema,
        };
        tool.output_schema = Some(next_out);
    }

    tool
}

/// Drop-in `rmcp::ServerHandler` wrapper that simplifies every tool's advertised JSON Schema on
/// `tools/list`. The inner handler still deserializes every call. Only strict
/// mode removes synthetic nulls before delegation.
///
/// ```ignore
/// use octocode_lean_protocols::LeanServer;
/// use rmcp::ServiceExt;
///
/// let service = LeanServer::new(my_handler).serve(rmcp::transport::stdio()).await?;
/// ```
#[derive(Debug, Clone)]
pub struct LeanServer<H> {
    inner: H,
    options: LeanRmcpOptions,
}

impl<H> LeanServer<H> {
    /// Wraps an `rmcp::ServerHandler` with default Lean JSON Schema options.
    pub fn new(inner: H) -> Self {
        Self {
            inner,
            options: LeanRmcpOptions::default(),
        }
    }

    /// Wraps an `rmcp::ServerHandler` with custom [`LeanRmcpOptions`].
    pub fn with_options(inner: H, options: LeanRmcpOptions) -> Self {
        Self { inner, options }
    }

    /// Access the wrapped handler.
    pub fn inner(&self) -> &H {
        &self.inner
    }
}

fn has_null(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Array(items) => items.iter().any(has_null),
        Value::Object(fields) => fields.values().any(has_null),
        _ => false,
    }
}

impl<H: ServerHandler> LeanServer<H> {
    // Routers often provide get_tool. For handlers implementing only list_tools,
    // use the current caller's context. Never reuse a schema across sessions.
    async fn original_tool(
        &self,
        name: &str,
        context: &RequestContext<RoleServer>,
    ) -> Result<Option<Tool>, ErrorData> {
        if let Some(tool) = self.inner.get_tool(name) {
            return Ok(Some(tool));
        }
        let mut request = None;
        let mut seen = std::collections::HashSet::new();
        loop {
            let page = self.inner.list_tools(request, context.clone()).await?;
            if let Some(tool) = page.tools.into_iter().find(|t| t.name == name) {
                return Ok(Some(tool));
            }
            let Some(cursor) = page.next_cursor else {
                return Ok(None);
            };
            if !seen.insert(cursor.clone()) {
                return Err(ErrorData::internal_error(
                    "repeated tools/list cursor",
                    None,
                ));
            }
            request = Some(PaginatedRequestParams::default().with_cursor(Some(cursor)));
        }
    }
}

impl<H: ServerHandler> ServerHandler for LeanServer<H> {
    fn get_info(&self) -> ServerConfig {
        self.inner.get_info()
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.inner
            .get_tool(name)
            .map(|tool| lean_tool(tool, &self.options))
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let mut result = self.inner.list_tools(request, context).await?;
        result.tools = result
            .tools
            .into_iter()
            .map(|t| lean_tool(t, &self.options))
            .collect();
        Ok(result)
    }

    async fn call_tool(
        &self,
        mut request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if self.options.simplify.mode == SimplifyMode::Strict
            && request
                .arguments
                .as_ref()
                .is_some_and(|args| args.values().any(has_null))
            && let Some(tool) = self.original_tool(&request.name, &context).await?
            && let Some(args) = request.arguments.take()
        {
            let original = Value::Object((*tool.input_schema).clone());
            if let Value::Object(cleaned) = strip_strict_nulls(&original, Value::Object(args)) {
                request.arguments = Some(cleaned);
            }
        }
        self.inner.call_tool(request, context).await
    }

    async fn initialize(
        &self,
        request: InitializeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<InitializeResult, ErrorData> {
        self.inner.initialize(request, context).await
    }

    async fn ping(&self, context: RequestContext<RoleServer>) -> Result<(), ErrorData> {
        self.inner.ping(context).await
    }

    async fn complete(
        &self,
        request: CompleteRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CompleteResult, ErrorData> {
        self.inner.complete(request, context).await
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, ErrorData> {
        self.inner.get_prompt(request, context).await
    }

    async fn list_prompts(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        self.inner.list_prompts(request, context).await
    }

    async fn list_resources(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        self.inner.list_resources(request, context).await
    }

    async fn list_resource_templates(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, ErrorData> {
        self.inner.list_resource_templates(request, context).await
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        self.inner.read_resource(request, context).await
    }

    async fn on_progress(
        &self,
        notification: ProgressNotificationParam,
        context: NotificationContext<RoleServer>,
    ) {
        self.inner.on_progress(notification, context).await;
    }

    async fn on_custom_request(
        &self,
        request: CustomRequest,
        context: RequestContext<RoleServer>,
    ) -> Result<CustomResult, ErrorData> {
        self.inner.on_custom_request(request, context).await
    }

    async fn on_custom_notification(
        &self,
        notification: CustomNotification,
        context: NotificationContext<RoleServer>,
    ) {
        self.inner
            .on_custom_notification(notification, context)
            .await;
    }
}
