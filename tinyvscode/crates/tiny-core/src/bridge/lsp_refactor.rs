//! Read-only refactoring previews using the same LSP client as the editor UI.
use std::{path::Path, sync::mpsc::Sender};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use tiny_agent::window::{LspAction, LspQuery};
use tiny_lsp::{FormatOptions, Position, Range, RequestId, Server, TextEdit, WorkspaceEdit};

pub(super) fn preview(
    server: &mut Server,
    path: &Path,
    pos: Position,
    query: &LspQuery,
    reply: Sender<Result<Value>>,
) -> Result<RequestId> {
    let caps = server.capabilities().refactor;
    match query.action {
        LspAction::Rename => {
            ensure!(caps.rename, "Language server does not support rename");
            let name = query
                .refactor
                .new_name
                .as_deref()
                .context("rename needs newName")?;
            server.rename(path, pos, name, move |result| {
                let _ = reply.send(result.and_then(|edit| {
                    edit.map_or_else(|| Ok(json!({"preview":true,"changes":[]})), workspace)
                }));
            })
        }
        LspAction::Formatting => {
            ensure!(
                caps.formatting,
                "Language server does not support formatting"
            );
            let options = FormatOptions {
                tab_size: query
                    .refactor
                    .tab_size
                    .context("formatting needs tabSize")?,
                insert_spaces: query
                    .refactor
                    .insert_spaces
                    .context("formatting needs insertSpaces")?,
            };
            let path = path.to_owned();
            server.formatting(&path.clone(), options, move |result| {
                let _ = reply.send(result.and_then(|edits| {
                    workspace(WorkspaceEdit {
                        changes: vec![(path, edits)],
                        has_unsupported_resource_ops: false,
                    })
                }));
            })
        }
        LspAction::CodeActions => {
            ensure!(
                caps.code_action,
                "Language server does not support code actions"
            );
            server.code_actions(path, Range { start:pos, end:pos }, move |result| {
                let _ = reply.send(result.and_then(|actions| {
                    let items: Result<Vec<_>> = actions.into_iter().map(|action| {
                        Ok(json!({"title":action.title,"kind":action.kind,"isPreferred":action.is_preferred,"edit":workspace(action.edit)?}))
                    }).collect();
                    Ok(json!({"preview":true,"actions":items?,"scope":"Text-edit actions only; commands, resolve-only actions and file resource operations are not supported"}))
                }));
            })
        }
        _ => bail!("Expected a refactoring preview action"),
    }
}

fn workspace(edit: WorkspaceEdit) -> Result<Value> {
    ensure!(
        !edit.has_unsupported_resource_ops,
        "Refactoring includes unsupported file create/rename/delete operations; no changes applied"
    );
    let changes: Vec<_> = edit.changes.into_iter().map(|(path, edits)| {
        json!({"path":path,"edits":edits.iter().map(text_edit).collect::<Vec<_>>()})
    }).collect();
    Ok(
        json!({"preview":true,"positionEncoding":"utf-16","changes":changes,
        "next":"Read affected files and verify these ranges against their current contents before using edit/write with expectedRevision. This preview does not apply edits or reserve revisions."}),
    )
}

fn text_edit(edit: &TextEdit) -> Value {
    json!({"line":edit.range.start.line.saturating_add(1),"column":edit.range.start.character.saturating_add(1),
        "endLine":edit.range.end.line.saturating_add(1),"endColumn":edit.range.end.character.saturating_add(1),"newText":edit.new_text})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn previews_keep_every_edit_use_one_based_utf16_and_reject_resource_operations() {
        let edit = TextEdit {
            range: Range {
                start: Position {
                    line: 0,
                    character: 2,
                },
                end: Position {
                    line: 1,
                    character: 4,
                },
            },
            new_text: "replacement".into(),
        };
        let result = workspace(WorkspaceEdit {
            changes: vec![("file.rs".into(), vec![edit; 600])],
            has_unsupported_resource_ops: false,
        })
        .unwrap();
        assert_eq!(result["changes"][0]["edits"].as_array().unwrap().len(), 600);
        assert_eq!(result["changes"][0]["edits"][0]["line"], 1);
        assert_eq!(result["changes"][0]["edits"][0]["column"], 3);
        assert_eq!(result["changes"][0]["edits"][0]["endLine"], 2);
        assert!(
            workspace(WorkspaceEdit {
                has_unsupported_resource_ops: true,
                ..Default::default()
            })
            .is_err()
        );
    }
}
