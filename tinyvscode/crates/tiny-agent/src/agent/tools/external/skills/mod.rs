//! A manifest and its approval belong to one personally configured MCP server.
mod manifest;
use super::{State, binding, client::Client, function_name};
use anyhow::{Context, Result, bail, ensure};
use manifest::Entry;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Mutex};

#[derive(Clone, Copy)]
enum Operation {
    List,
    Get,
    Activate,
    Read,
}
impl Operation {
    fn label(self) -> &'static str {
        match self {
            Self::List => "list_skills",
            Self::Get => "get_skill",
            Self::Activate => "activate_skill",
            Self::Read => "read_skill_file",
        }
    }
    fn mcp_name(self) -> &'static str {
        match self {
            Self::List => "skills/list",
            Self::Get => "skills/get",
            Self::Activate => "skills/activate",
            Self::Read => "skills/read",
        }
    }
    fn description(self) -> &'static str {
        match self {
            Self::List => "List skill manifests (`cursor`=`nextCursor`).",
            Self::Get => "Get skill manifest + `revision` (`uri`).",
            Self::Activate => "Load verified `SKILL.md` (`uri` + `revision`).",
            Self::Read => "Read `resource` from activated `uri` + `revision`.",
        }
    }
    fn schema(self) -> Value {
        let mut props = serde_json::Map::new();
        let mut required = Vec::new();
        let keys: &[&str] = match self {
            Self::List => &["cursor"],
            Self::Get => &["uri"],
            Self::Activate => &["uri", "revision"],
            Self::Read => &["uri", "revision", "resource"],
        };
        for key in keys {
            props.insert((*key).to_owned(), json!({"type":"string","minLength":1}));
            if *key != "cursor" {
                required.push(key);
            }
        }
        if matches!(self, Self::Activate | Self::Read) {
            props.insert("offset".to_owned(), json!({"type":"integer","minimum":0}));
        }
        json!({"type":"object","properties":props,"required":required,"additionalProperties":false})
    }
}

struct Route {
    server: String,
    index: usize,
    op: Operation,
    revision: String,
    definition: Value,
}
#[derive(Default)]
pub(super) struct Registry {
    routes: BTreeMap<String, Route>,
    activated: BTreeMap<(usize, String), String>,
}
impl Registry {
    pub fn register(
        &mut self,
        server: &str,
        index: usize,
        receipts: &mut super::receipts::Receipts,
        revision: &str,
    ) {
        for op in [
            Operation::List,
            Operation::Get,
            Operation::Activate,
            Operation::Read,
        ] {
            let mut name = function_name(server, op.label());
            name.replace_range(..3, "skl");
            let definition = json!({"type":"function","function":{"name":name,"description":op.description(),"parameters":op.schema()}});
            let rev_digest = super::tool_revision(revision, &definition);
            receipts.insert_digest(&name, server, op.label(), &rev_digest);
            self.routes.insert(
                name,
                Route {
                    server: server.to_owned(),
                    index,
                    op,
                    revision: rev_digest,
                    definition,
                },
            );
        }
    }
    pub(super) fn prompt_entries(
        &self,
    ) -> impl Iterator<Item = (&str, &'static str, &'static str, &str, &Value)> {
        self.routes.values().map(|r| {
            (
                r.server.as_str(),
                r.op.mcp_name(),
                r.op.description(),
                r.revision.as_str(),
                &r.definition["function"]["parameters"],
            )
        })
    }
    pub fn operations<'a>(
        &'a self,
        server: &'a str,
    ) -> impl Iterator<Item = (&'static str, &'a Value)> {
        self.routes
            .values()
            .filter(move |route| route.server == server)
            .map(|route| (route.op.mcp_name(), &route.definition))
    }
    pub fn resolve(&self, server: &str, tool: &str) -> Option<&str> {
        self.routes
            .iter()
            .find(|(_, route)| route.server == server && route.op.mcp_name() == tool)
            .map(|(name, _)| name.as_str())
    }
    pub fn definition(&self, name: &str) -> Option<&Value> {
        self.routes.get(name).map(|route| &route.definition)
    }
    pub fn server(&self, name: &str) -> Option<&str> {
        self.routes.get(name).map(|route| route.server.as_str())
    }
    pub fn has(&self, name: &str) -> bool {
        self.routes.contains_key(name)
    }
    pub fn route_info(&self, name: &str) -> Option<(&str, &'static str)> {
        let route = self.routes.get(name)?;
        Some((route.server.as_str(), route.op.label()))
    }
    pub fn target(&self, name: &str, args: &Value) -> Option<String> {
        let route = self.routes.get(name)?;
        Some(format!(
            "MCP skill server {} · {}\nArguments: {args}",
            route.server,
            route.op.label()
        ))
    }

    pub fn call(
        &mut self,
        name: &str,
        args: &Value,
        peers: &mut [Client],
        state: &Mutex<State>,
    ) -> Result<Value> {
        let route = self
            .routes
            .get(name)
            .context("Unknown remote skill operation")?;
        crate::tools::validate(&route.op.schema(), args, "arguments")
            .map_err(anyhow::Error::msg)?;
        let peer = &mut peers[route.index];
        binding::authorize(state)?;
        if matches!(route.op, Operation::List) {
            let page = peer.request("skills/list", args.clone(), state)?;
            manifest::require_metadata(&page)?;
            let mut entries = Vec::new();
            for entry in page["skills"].as_array().context("Invalid skills list")? {
                entries.push(manifest::summary(entry, &route.server)?);
            }
            let mut result = json!({"server":route.server,"skills":entries});
            if let Some(cursor) = page.get("nextCursor") {
                ensure!(
                    cursor.as_str().is_some_and(|s| !s.is_empty()),
                    "Invalid skill cursor"
                );
                result["nextCursor"] = cursor.clone();
            }
            return Ok(result);
        }
        let uri = args["uri"].as_str().context("Missing skill URI")?;
        let key = (route.index, uri.to_owned());
        let prior = self.activated.remove(&key);
        let page = peer.request("skills/get", json!({"uri":uri}), state)?;
        manifest::require_metadata(&page)?;
        let raw = &page["skill"];
        ensure!(
            raw["uri"] == uri,
            "Skill lookup returned a different descriptor"
        );
        if matches!(route.op, Operation::Get) {
            let summary = manifest::summary(raw, &route.server)?;
            if let Some(old) = prior
                && summary["revision"] == old
            {
                self.activated.insert(key, old);
            }
            return Ok(summary);
        }
        let entry = Entry::parse(raw, &route.server)?;
        if args["revision"] != entry.revision {
            bail!("Remote skill manifest changed. Refresh it and approve activation again");
        }
        let resource = if matches!(route.op, Operation::Read) {
            ensure!(
                prior.as_ref() == Some(&entry.revision),
                "Activate this revision of the skill before reading supporting files"
            );
            let file = args["resource"]
                .as_str()
                .context("Missing skill file URI")?;
            ensure!(
                !file.ends_with("/SKILL.md"),
                "A skill descriptor requires its own activation"
            );
            file
        } else {
            uri
        };
        let expected = entry
            .files
            .get(resource)
            .context("Resource is absent from the approved skill manifest")?;
        binding::authorize(state)?;
        let response = peer.request("resources/read", json!({"uri":resource}), state)?;
        let bytes = entry.verify(resource, expected, &response)?;
        let mut result = manifest::page(&bytes, args["offset"].as_u64().unwrap_or(0))?;
        result["server"] = json!(route.server);
        result["sha256"] = json!(expected.0);
        result["skillUri"] = json!(uri);
        result["uri"] = json!(resource);
        result["revision"] = json!(entry.revision);
        self.activated.insert(key, entry.revision);
        Ok(result)
    }
}

#[cfg(all(test, unix))]
mod tests;
