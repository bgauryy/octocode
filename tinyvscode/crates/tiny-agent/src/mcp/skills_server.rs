//! Resource-only MCP endpoint. Command-line selection is the complete sharing grant.
use crate::sandbox::skills::catalog::Catalog;
use crate::{
    mcp::version,
    rpc::{self, Incoming, RpcError},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub fn serve(directory: &Path) -> Result<()> {
    ensure!(
        directory.is_absolute(),
        "--share-skills requires an absolute directory"
    );
    let root = directory.canonicalize()?;
    ensure!(root.is_dir(), "Selected path is not a directory");
    let mut server = Server {
        root,
        catalog: None,
    };
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    while let Some(line) = rpc::read_line(&mut input)? {
        if let Some(reply) = server.answer(rpc::parse(&line)) {
            rpc::write_message(&mut output, &reply)?;
        }
    }
    Ok(())
}
struct Server {
    root: PathBuf,
    catalog: Option<Catalog>,
}

impl Server {
    fn answer(&mut self, message: Incoming) -> Option<Value> {
        let (id, method, params) = match message {
            Incoming::Request { id, method, params } => (id, method, params),
            Incoming::Invalid { id, error } => return Some(rpc::error_response(id, &error)),
            _ => return None,
        };
        let result = (|| {
            let params = rpc::params_object(params.as_ref())?;
            let modern = match version::mode(&id, &method, &params) {
                Ok(value) => value,
                Err(reply) => return Ok(reply),
            };
            let caps = json!({"resources":{},"extensions":{"io.modelcontextprotocol/skills":{}}});
            let info = json!({"name":"tinyeditor-skills","version":env!("CARGO_PKG_VERSION")});
            let mut result = match method.as_str() {
                "server/discover" => {
                    json!({"supportedVersions":version::versions(),"ttlMs":0,"cacheScope":"private","capabilities":caps,"_meta":{"io.modelcontextprotocol/serverInfo":info}})
                }
                "initialize" => {
                    json!({"protocolVersion":crate::mcp::negotiate(params.get("protocolVersion").and_then(Value::as_str)),"capabilities":caps,"serverInfo":info})
                }
                "ping" => json!({}),
                "skills/list" | "skills/get" | "resources/list" | "resources/read" => self
                    .resource(&method, &params)
                    .map_err(|e| RpcError::invalid_params(format!("{e:#}")))?,
                _ => {
                    return Err(RpcError::new(
                        rpc::METHOD_NOT_FOUND,
                        "Unknown skill export method",
                    ));
                }
            };
            if modern {
                result["resultType"] = json!("complete");
            }
            Ok(rpc::response(id.clone(), result))
        })();
        Some(result.unwrap_or_else(|err| rpc::error_response(id, &err)))
    }

    fn resource(&mut self, method: &str, params: &Map<String, Value>) -> Result<Value> {
        let cursor = params
            .get("cursor")
            .map(|v| v.as_str().context("Invalid cursor"))
            .transpose()?;
        if self.catalog.is_none()
            || method == "skills/get"
            || (method.ends_with("/list") && cursor.is_none())
        {
            self.catalog = Some(Catalog::load(&self.root)?);
        }
        let catalog = self.catalog.as_ref().context("No catalog")?;
        let uri = || {
            params
                .get("uri")
                .and_then(Value::as_str)
                .context("Missing resource URI")
        };
        let mut result = match method {
            "skills/list" => page("skills", catalog.skills.values(), cursor)?,
            "resources/list" => page("resources", catalog.resources(), cursor)?,
            "skills/get" => {
                json!({"skill":catalog.skills.get(uri()?).context("Unknown skill URI")?})
            }
            _ => json!({"contents":[catalog.content(&self.root,uri()?)?]}),
        };
        result["cacheScope"] = json!("private");
        result["ttlMs"] = json!(0);
        ensure!(
            serde_json::to_vec(&result)?.len() + 128 < rpc::MAX_LINE_BYTES,
            "Resource result exceeds the MCP frame limit"
        );
        Ok(result)
    }
}
fn page<'a>(
    key: &str,
    rows: impl Iterator<Item = &'a Value>,
    cursor: Option<&str>,
) -> Result<Value> {
    let rows = rows.collect::<Vec<_>>();
    let mut hash = Sha256::new();
    hash.update(key);
    for row in &rows {
        hash.update(serde_json::to_vec(row)?);
    }
    let revision = hex::encode(hash.finalize());
    let offset = match cursor {
        Some(token) => {
            let (rev, n) = token.split_once(':').context("Invalid cursor")?;
            ensure!(rev == revision, "Listing changed; restart pagination");
            n.parse::<usize>()?
        }
        None => 0,
    };
    ensure!(offset <= rows.len(), "Invalid cursor offset");
    let mut size = 0;
    let mut items = Vec::new();
    for row in rows.iter().skip(offset).take(32) {
        let next = size + serde_json::to_vec(row)?.len();
        if next > rpc::MAX_LINE_BYTES / 2 && !items.is_empty() {
            break;
        }
        size = next;
        items.push(row);
    }
    let end = offset + items.len();
    let mut result = json!({key:items});
    if end < rows.len() {
        result["nextCursor"] = json!(format!("{revision}:{end}"));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn export_retains_nested_manifests_and_rechecks_reads() {
        let temp =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&temp).unwrap();
        let temp = tempfile::tempdir_in(temp).unwrap();
        let root = temp.path().canonicalize().unwrap();
        let nested = root.join("outer/child");
        std::fs::create_dir_all(&nested).unwrap();
        for name in ["outer", "child"] {
            let dir = if name == "outer" {
                root.join("outer")
            } else {
                nested.clone()
            };
            std::fs::write(
                dir.join("SKILL.md"),
                format!("---\nname: {name}\ndescription: hello\nmetadata: {{tags: [a,b]}}\n---\n"),
            )
            .unwrap();
        }
        let data = nested.join("data");
        std::fs::write(&data, [0, 255]).unwrap();
        let mut server = Server {
            root,
            catalog: None,
        };
        let call = |server: &mut Server, method: &str, params: Value| {
            server
                .answer(rpc::parse(
                    &json!({"id":1,"jsonrpc":"2.0","method":method,"params":params}).to_string(),
                ))
                .unwrap()
        };
        let list = call(&mut server, "skills/list", json!({}));
        assert_eq!(list["result"]["skills"].as_array().unwrap().len(), 2);
        let uri = "skill://local/outer/child/SKILL.md";
        let entry = call(&mut server, "skills/get", json!({"uri":uri}));
        assert_eq!(
            entry["result"]["skill"]["frontmatter"]["metadata"]["tags"],
            json!(["a", "b"])
        );
        let uri = "skill://local/outer/child/data";
        assert_eq!(
            call(&mut server, "resources/read", json!({"uri":uri}))["result"]["contents"][0]["blob"],
            "AP8="
        );
        std::fs::write(data, [1, 255]).unwrap();
        assert!(
            call(&mut server, "resources/read", json!({"uri":uri}))
                .get("error")
                .is_some()
        );
        assert_eq!(
            call(&mut server, "tools/list", json!({}))["error"]["code"],
            rpc::METHOD_NOT_FOUND
        );
    }
}
