//! Validated Agent Skills metadata and explicit MCP resource serving.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
mod catalog;
pub(crate) mod confined;
mod export;
pub use export::serve;
pub(crate) const HEADER_LIMIT: u64 = 32 * 1024;

pub(crate) fn frontmatter(descriptor: &[u8], directory: &str) -> Result<Value> {
    use std::io::{BufRead, Read};
    let mut lines = descriptor.take(HEADER_LIMIT).lines();
    ensure!(
        lines.next().transpose()?.as_deref() == Some("---"),
        "Missing skill metadata"
    );
    let mut header = String::new();
    for line in lines {
        let line = line?;
        if line == "---" {
            return parse_header(&header, directory);
        }
        header.push_str(&line);
        header.push('\n');
    }
    anyhow::bail!("Missing or oversized skill frontmatter")
}

fn as_json(yaml: &yaml_rust2::Yaml) -> Result<Value> {
    use yaml_rust2::Yaml;
    Ok(match yaml {
        Yaml::String(text) => json!(text),
        Yaml::Integer(num) => json!(num),
        Yaml::Boolean(value) => json!(value),
        Yaml::Null => Value::Null,
        Yaml::Real(_) => Value::Number(
            serde_json::Number::from_f64(yaml.as_f64().context("Invalid number")?)
                .context("Non-finite YAML value")?,
        ),
        Yaml::Array(items) => Value::Array(items.iter().map(as_json).collect::<Result<_>>()?),
        Yaml::Hash(fields) => {
            let mut result = serde_json::Map::new();
            for (key, value) in fields {
                result.insert(
                    key.as_str()
                        .context("Skill metadata requires string keys")?
                        .into(),
                    as_json(value)?,
                );
            }
            Value::Object(result)
        }
        _ => anyhow::bail!("Invalid YAML value"),
    })
}
pub(crate) fn parse_header(header: &str, directory: &str) -> Result<Value> {
    use yaml_rust2::{
        YamlLoader,
        parser::{Event, Parser},
    };
    // Limit nesting before building a YAML tree. Aliases would duplicate anchored subtrees.
    let mut parser = Parser::new_from_str(header);
    let mut depth = 0;
    loop {
        match parser.next_token()?.0 {
            Event::MappingStart(..) | Event::SequenceStart(..) => {
                depth += 1;
                ensure!(depth <= 64, "Skill metadata is too deeply nested");
            }
            Event::MappingEnd | Event::SequenceEnd => depth -= 1,
            Event::Alias(_) => anyhow::bail!("Aliases are unsupported in skill metadata"),
            Event::StreamEnd => break,
            _ => {}
        }
    }
    let documents = YamlLoader::load_from_str(header)?;
    let [doc] = documents.as_slice() else {
        anyhow::bail!("Expected one YAML document");
    };
    let name = doc["name"].as_str().context("Missing skill name")?;
    ensure!(
        name == directory
            && (1..=64).contains(&name.len())
            && !name.starts_with('-')
            && !name.ends_with('-')
            && !name.contains("--")
            && name
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'),
        "Invalid skill name or directory mismatch"
    );
    let description = doc["description"]
        .as_str()
        .context("Missing skill description")?;
    ensure!(
        !description.trim().is_empty() && description.chars().count() <= 1024,
        "Invalid skill description length"
    );
    as_json(doc)
}
