use super::*;
use serde_json::Value;

fn answer(value: Value) -> Arc<Judged> {
    Arc::new(Judged {
        answers: vec![value],
        model: "test".to_owned(),
        provider_calls: 1,
        known_usage_calls: 1,
        input_tokens: 1,
        output_tokens: 1,
        long_context_retry: None,
        request_ids: Vec::new(),
        reused_after: None,
    })
}

#[test]
fn compact_wire_data_can_still_exceed_the_retained_budget() {
    let many = Value::Array(vec![Value::Null; MAX_BYTES / size_of::<Value>()]);
    assert!(json_size::bytes(&many).unwrap() < MAX_BYTES);
    let store = Reuse::default();
    store.keep(Mode::Packed, [0; 32], &answer(many));
    assert!(store.get(Mode::Packed, &[0; 32]).is_none());
}

#[test]
fn pressure_releases_only_the_oldest_owners_in_the_same_store() {
    let store = Reuse::default();
    let small = answer(Value::from("ordinary"));
    store.keep(Mode::Single, [0; 32], &small);
    let first = answer(Value::String("a".repeat(MAX_BYTES / 2)));
    let second = answer(Value::String("b".repeat(MAX_BYTES / 2)));
    store.keep(Mode::Packed, [1; 32], &first);
    let (reader, _) = store.get(Mode::Packed, &[1; 32]).unwrap();
    assert!(Arc::ptr_eq(&reader, &first));
    store.keep(Mode::Packed, [2; 32], &second);
    assert!(store.get(Mode::Packed, &[1; 32]).is_none());
    assert!(Arc::ptr_eq(
        &store.get(Mode::Packed, &[2; 32]).unwrap().0,
        &second
    ));
    assert!(Arc::ptr_eq(
        &store.get(Mode::Single, &[0; 32]).unwrap().0,
        &small
    ));
    drop(first);
    assert!(Arc::try_unwrap(reader).is_ok());
}
