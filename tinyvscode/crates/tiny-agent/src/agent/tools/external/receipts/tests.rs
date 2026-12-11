use super::*;
use crate::direct::{
    compact,
    external::{Catalog, function_name},
    history::History,
};
use std::path::Path;

fn catalog(binding: &str, field: &str) -> Catalog {
    let mut catalog = Catalog::default();
    let server = "records";
    catalog.connected_servers.insert(server.to_owned());
    for i in (0..20).rev() {
        let name = format!("lookup_{i:02}");
        let tool = json!({"name":name,"description":"Find account records","inputSchema":{"type":"object","properties":{(field):{"type":"string"}}}});
        catalog.insert(server, &tool, Some(0), binding).unwrap();
    }
    catalog
}

#[test]
fn mcp_listing_pages_every_exact_name_and_schema() {
    let catalog = catalog("binding", "account");
    let mut listed = Vec::new();
    let mut offset = 0;
    loop {
        let page = catalog
            .list_mcp(&json!({"server":"records","query":"find account","offset":offset}))
            .unwrap();
        for tool in page["tools"].as_array().unwrap() {
            let name = tool["name"].as_str().unwrap();
            assert!(name.starts_with("lookup_"));
            assert_eq!(
                tool["inputSchema"]["properties"]["account"]["type"],
                "string"
            );
            assert!(
                catalog
                    .resolve_mcp(&json!({"server":"records","tool":name}))
                    .is_ok()
            );
            listed.push(name.to_owned());
        }
        let Some(next) = page["nextOffset"].as_u64() else {
            break;
        };
        assert_eq!(usize::try_from(next).unwrap(), listed.len());
        offset = next;
    }
    assert_eq!(
        listed,
        (0..20)
            .map(|i| format!("lookup_{i:02}"))
            .collect::<Vec<_>>()
    );
}

#[test]
fn successful_receipts_survive_checkpoint_and_restart_but_revised_and_removed_tools_retire() {
    let scratch =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let journal = History(dir.path().into(), None);
    let sid = "direct-mcp-receipt";
    let c = catalog("binding", "account");
    let alias = function_name("records", "lookup_00");
    let receipt = c.receipt(&alias).unwrap();
    let mut history = vec![Message::User("first task".into())];
    journal.write(sid, "ws", &history, true, "model").unwrap();
    let update = |status: &str| json!({"sessionUpdate":"tool_call_update","status":status,"_meta":{(RECEIPT):receipt},"content":"private result"});
    persist(
        &journal,
        sid,
        "ws",
        "model",
        &mut history,
        &mut update("failed"),
    );
    assert!(receipts(&history).next().is_none());
    let mut success = update("completed");
    persist(&journal, sid, "ws", "model", &mut history, &mut success);
    assert!(success["_meta"].get(RECEIPT).is_none());
    let (interrupted, pending, _) = journal.load(sid, "ws").unwrap();
    assert!(pending);
    assert_eq!(receipts(&interrupted).count(), 1);
    assert!(
        !std::fs::read_to_string(dir.path().join(format!("{sid}.json")))
            .unwrap()
            .contains("private result")
    );
    persist(
        &journal,
        sid,
        "ws",
        "model",
        &mut history,
        &mut update("completed"),
    );
    assert_eq!(history.len(), 2);
    history.extend([
        Message::Assistant("reply".into()),
        Message::User("next task".into()),
        Message::Checkpoint {
            covered: 3,
            summary: "short".into(),
            bytes: None,
        },
    ]);
    journal.write(sid, "ws", &history, false, "model").unwrap();
    let (previous, _, _) = journal.load(sid, "ws").unwrap();
    assert!(receipts(&compact::projection(&previous)).next().is_none());
    assert_eq!(receipts(&previous).next(), Some(&receipt));
    for (binding, field) in [("other", "account"), ("binding", "changed")] {
        let changed = catalog(binding, field);
        assert_ne!(changed.receipt(&alias), Some(receipt.clone()));
    }
    assert!(Catalog::default().receipt(&alias).is_none());
}
