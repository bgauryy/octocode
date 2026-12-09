//! The guest a worker drives: a loaded [`Plugin`], or a scripted stand-in in tests.

use anyhow::Result;
use serde_json::Value;
use tiny_plugin::{Plugin, ViewItem, ViewNode};

/// The plugin calls a worker makes, one at a time, on its own thread.
pub trait Guest: Send + 'static {
    fn run(&mut self, command: &str, context: &str) -> Result<String>;
    fn run_on(&mut self, command: &str, context: &str, selected: Option<&str>) -> Result<String>;
    fn view(&mut self, id: &str) -> Result<Vec<ViewItem>>;
    fn view_nodes(&mut self, id: &str) -> Result<Vec<ViewNode>>;
    fn event(&mut self, kind: &str, payload_json: &str) -> Result<String>;
    fn agent_tool(&mut self, tool_name: &str, arguments: &Value) -> Result<String>;
    fn notification(&mut self, key: &str, button: &str) -> Result<String>;
}

impl Guest for Plugin {
    fn run(&mut self, command: &str, context: &str) -> Result<String> {
        Self::run(self, command, context)
    }

    fn run_on(&mut self, command: &str, context: &str, selected: Option<&str>) -> Result<String> {
        Self::run_on(self, command, context, selected)
    }

    fn view(&mut self, id: &str) -> Result<Vec<ViewItem>> {
        Self::view(self, id)
    }

    fn view_nodes(&mut self, id: &str) -> Result<Vec<ViewNode>> {
        Self::view_nodes(self, id)
    }

    fn event(&mut self, kind: &str, payload_json: &str) -> Result<String> {
        Self::event(self, kind, payload_json)
    }

    fn agent_tool(&mut self, tool_name: &str, arguments: &Value) -> Result<String> {
        Self::agent_tool(self, tool_name, arguments)
    }

    fn notification(&mut self, key: &str, button: &str) -> Result<String> {
        Self::notification(self, key, button)
    }
}
