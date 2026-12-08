use super::super::{Catalog, ExternalMcpServer, State, client};
use serde_json::{Value, json};
use std::{path::Path, sync::Mutex};

const PEER: &str = r#"
import sys,json,hashlib,base64
from pathlib import Path
origin=sys.argv[1];uri="skill://review/SKILL.md";ref="skill://review/data.bin"
text="---\nname: review\ndescription: Check work\nmetadata:\n  key: example\n---\nRead data only if asked.\n"
def file(uri,raw):return dict(uri=uri,size=len(raw),digest="sha256:"+hashlib.sha256(raw).hexdigest())
for line in sys.stdin:
 r=json.loads(line);p=r["params"];m=r["method"];mode=Path("mode").read_text() if Path("mode").exists() else ""
 with open("requests","a") as f:f.write(origin+" "+m+" "+p.get("uri","")+"\n")
 metadata=dict(name="review",description="Check work",metadata=dict(key="example"))
 data=b'\xff\x00';resources=[file(uri,text.encode()),file(ref,data)]
 if mode=="changed":resources[1]=file(ref,b'changed')
 if mode=="frontmatter":metadata['metadata']['key']='forged'
 entry=dict(uri=uri,frontmatter=metadata,resources=resources)
 v=dict(resultType="complete",cacheScope="private",ttlMs=0)
 if m=="server/discover":v.update(supportedVersions=["2026-07-28"],capabilities={"resources":{},"extensions":{"io.modelcontextprotocol/skills":{}}})
 elif m=="skills/list":v.update(skills=[],nextCursor="page2") if "cursor" not in p else v.update(skills=[entry])
 elif m=="skills/get":
  if mode=="gone" or p["uri"]!=uri:
   print(json.dumps(dict(jsonrpc="2.0",id=r["id"],error=dict(code=-32602,message="Unknown skill"))),flush=True);continue
  v.update(skill=entry)
 elif m=="resources/read":
  if p["uri"]==uri:v.update(contents=[dict(uri=uri,text=text)])
  else:v.update(contents=[dict(uri=ref,blob=base64.b64encode(b'xx' if mode=="corrupt" else data).decode())])
 else:raise AssertionError(m)
 print(json.dumps(dict(jsonrpc="2.0",id=r["id"],result=v)),flush=True)
"#;
fn add(catalog: &mut Catalog, dir: &Path, server: &str, state: &Mutex<State>) {
    let peer = client::Client::start(
        &ExternalMcpServer {
            name: server.into(),
            command: "python3".into(),
            args: vec!["-c".into(), PEER.into(), server.into()],
            env: Vec::new(),
        },
        dir,
    )
    .expect("start fixture server");
    catalog
        .register(peer, server, state)
        .expect("register fixture server");
}
fn tool(server: &str, name: &str) -> String {
    let mut key = super::function_name(server, name);
    key.replace_range(..3, "skl");
    key
}

#[test]
fn remote_skills_bind_origin_signature_files_and_fresh_activation() {
    let scratch =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let state = Mutex::new(State::default());
    let mut c = Catalog::default();
    for server in ["alpha", "beta"] {
        add(&mut c, dir.path(), server, &state);
    }
    let log = || std::fs::read_to_string(dir.path().join("requests")).unwrap();
    assert_eq!(log().lines().count(), 2);
    let run = |c: &mut Catalog, server: &str, op: &str, args: &Value| {
        crate::direct::workspace_tools::tests::governed_external(
            c,
            &tool(server, op),
            args,
            &state,
            true,
        )
    };
    let first = run(&mut c, "alpha", "list_skills", &json!({})).unwrap();
    assert_eq!(first["nextCursor"], "page2");
    let page = run(&mut c, "alpha", "list_skills", &json!({"cursor":"page2"})).unwrap();
    let uri = "skill://review/SKILL.md";
    let meta = run(&mut c, "alpha", "get_skill", &json!({"uri":uri})).unwrap();
    assert_eq!(meta, page["skills"][0]);
    assert!(!log().contains("resources/read"));
    let activate = json!({"uri":uri,"revision":meta["revision"]});
    let read = json!({"uri":uri,"revision":meta["revision"],"resource":"skill://review/data.bin"});
    for (op, args) in [("activate_skill", &activate), ("read_skill_file", &read)] {
        let before = log();
        assert!(
            crate::direct::workspace_tools::tests::governed_external(
                &mut c,
                &tool("alpha", op),
                args,
                &state,
                false
            )
            .is_err()
        );
        assert_eq!(log(), before);
    }
    assert!(run(&mut c, "beta", "activate_skill", &activate).is_err());
    assert!(run(&mut c, "alpha", "read_skill_file", &read).is_err());
    assert!(!log().contains("resources/read"));
    assert!(
        c.target(&tool("alpha", "activate_skill"), &activate)
            .unwrap()
            .contains("alpha")
    );
    assert!(
        run(&mut c, "alpha", "activate_skill", &activate).unwrap()["untrustedContent"]
            .as_str()
            .unwrap()
            .contains("Read data")
    );
    assert_eq!(
        run(&mut c, "alpha", "read_skill_file", &read).unwrap()["untrustedContent"],
        "/wA="
    );
    let mode = dir.path().join("mode");
    std::fs::write(&mode, "corrupt").unwrap();
    assert!(run(&mut c, "alpha", "read_skill_file", &read).is_err());
    std::fs::write(&mode, "").unwrap();
    assert!(run(&mut c, "alpha", "read_skill_file", &read).is_err());
    assert!(run(&mut c, "alpha", "activate_skill", &activate).is_ok());
    std::fs::write(&mode, "changed").unwrap();
    assert!(run(&mut c, "alpha", "read_skill_file", &read).is_err());
    std::fs::write(&mode, "frontmatter").unwrap();
    let altered = run(&mut c, "alpha", "get_skill", &json!({"uri":uri})).unwrap();
    assert!(
        run(
            &mut c,
            "alpha",
            "activate_skill",
            &json!({"uri":uri,"revision":altered["revision"]})
        )
        .is_err()
    );
    std::fs::write(&mode, "gone").unwrap();
    assert!(run(&mut c, "alpha", "activate_skill", &activate).is_err());
}
