use super::validate_wire;
use octocode_test_support::json_fixture;
use serde_json::{Value, json};

fn request() -> Value {
    json_fixture(
        r#"{
            "model": "jev-test",
            "state": null,
            "questions": {
                "truth": {"type": "noul", "instructions": null},
                "pick": {
                    "type": "choice",
                    "instructions": null,
                    "criteria": {"a": null, "b": {"meaning": "other"}}
                },
                "quality": {
                    "type": "score",
                    "instructions": null,
                    "criteria": ["missing", {"meaning": "good"}]
                },
                "region": {"type": "box"}
            }
        }"#,
    )
}

fn response() -> Value {
    json_fixture(
        r#"{
            "model": "jev-test",
            "usage": {"input_tokens": 12, "output_tokens": 3},
            "answers": {
                "truth": {"type": "noul", "noul": 0.5},
                "pick": {
                    "type": "choice",
                    "choice": "a",
                    "confidence": 0.8,
                    "probabilities": {"a": 0.8, "b": 0.2}
                },
                "quality": {
                    "type": "score",
                    "score": 0.75,
                    "confidence": 0.7,
                    "probabilities": {"0": 0.25, "1": 0.75},
                    "legend": {"0": "missing", "1": {"meaning": "good"}}
                },
                "region": {
                    "type": "box",
                    "box": {"top": 0.1, "bottom": 0.9, "left": 0.0, "right": 1.0},
                    "confidence": null
                }
            }
        }"#,
    )
}

#[test]
fn validates_all_primitives_without_interpreting_ambiguous_judgments() {
    validate_wire(&request(), &response()).unwrap();
}

#[test]
fn score_agrees_with_distribution_allowing_two_decimal_rounding() {
    for (levels, probabilities, score, valid) in [
        (3, vec![0.21, 0.66, 0.13], 0.92, true),
        (3, vec![0.21, 0.66, 0.13], 0.93, true),
        (3, vec![0.21, 0.66, 0.13], 0.96, false),
        (3, vec![1.0, 0.0, 0.0], 2.0, false),
        (2, vec![0.25, 0.75], 0.76, true),
        (2, vec![0.25, 0.75], 0.77, false),
        (10, vec![0.10; 10], 4.725, true),
        (10, vec![0.10; 10], 4.74, false),
        (100, vec![0.01; 100], 49.5, true),
        (100, vec![0.01; 100], 49.74, true),
        (100, vec![0.01; 100], 49.76, false),
        (100, vec![0.01; 100], 74.0, false),
    ] {
        let criteria: Vec<_> = (0..levels).map(|i| json!(format!("Level {i}"))).collect();
        let legend: serde_json::Map<String, Value> = criteria
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v.clone()))
            .collect();
        let probabilities: serde_json::Map<String, Value> = probabilities
            .iter()
            .enumerate()
            .map(|(i, p)| (i.to_string(), json!(p)))
            .collect();
        let request = json!({"questions":{"q":{"type":"score","criteria":criteria}}});
        let response = json!({"model":"m","usage":{"input_tokens":1,"output_tokens":1},
                "answers":{"q":{"type":"score","score":score,"legend":legend,
                    "confidence":0.4,"probabilities":probabilities}}});
        assert_eq!(
            validate_wire(&request, &response).is_ok(),
            valid,
            "levels={levels}, score={score}"
        );
    }
}

#[test]
fn rejects_incompatible_answers_and_malformed_metadata() {
    for (pointer, value) in [
        ("/model", json!("")),
        ("/usage/input_tokens", json!(-1)),
        ("/answers/truth/type", json!("score")),
        ("/answers/truth/noul", json!(1.1)),
        ("/answers/pick/choice", json!("b")),
        ("/answers/pick/confidence", json!(1.1)),
        (
            "/answers/pick/probabilities",
            json_fixture(r#"{"a": 0.8, "c": 0.2}"#),
        ),
        (
            "/answers/pick/probabilities",
            json_fixture(r#"{"a": 0.8, "b": 0.4}"#),
        ),
        ("/answers/quality/score", json!(2)),
        (
            "/answers/quality/legend",
            json_fixture(r#"{"0": null, "1": "different"}"#),
        ),
    ] {
        let mut invalid = response();
        *invalid.pointer_mut(pointer).unwrap() = value;
        assert!(
            validate_wire(&request(), &invalid).is_err(),
            "accepted {pointer}"
        );
    }
    let mut missing = response();
    missing["answers"].as_object_mut().unwrap().remove("truth");
    assert!(validate_wire(&request(), &missing).is_err());
    let mut extra = response();
    extra["answers"]["extra"] = json_fixture(r#"{"type": "noul", "noul": 0.9}"#);
    assert!(validate_wire(&request(), &extra).is_err());
    let mut missing_usage = response();
    missing_usage["usage"] = json!({});
    assert!(validate_wire(&request(), &missing_usage).is_err());
    assert!(validate_wire(&json!({}), &response()).is_err());
}

#[test]
fn box_requires_finite_normalized_ordered_edges_and_present_nullable_confidence() {
    let request = json_fixture(r#"{"questions": {"region": {"type": "box"}}}"#);
    let valid = json_fixture(
        r#"{
            "model": "vision",
            "usage": {"input_tokens": 10, "output_tokens": 4},
            "answers": {
                "region": {
                    "type": "box",
                    "box": {"top": 0.1, "bottom": 0.9, "left": 0.2, "right": 0.7},
                    "confidence": null
                }
            }
        }"#,
    );
    validate_wire(&request, &valid).unwrap();
    let mut numeric_confidence = valid.clone();
    numeric_confidence["answers"]["region"]["confidence"] = json!(0.7);
    validate_wire(&request, &numeric_confidence).unwrap();
    for (pointer, value) in [
        ("/answers/region/box/top", json!(-0.1)),
        ("/answers/region/box/bottom", json!(1.1)),
        ("/answers/region/box/top", json!(0.95)),
        ("/answers/region/box/top", json!(0.9)),
        ("/answers/region/box/right", json!(0.2)),
        ("/answers/region/box/right", json!(0.1)),
        ("/answers/region/box/left", Value::Null),
        ("/answers/region/box/left", json!("NaN")),
        ("/answers/region/confidence", json!(1.1)),
    ] {
        let mut invalid = valid.clone();
        *invalid.pointer_mut(pointer).unwrap() = value;
        assert!(
            validate_wire(&request, &invalid).is_err(),
            "accepted {pointer}"
        );
    }
    let mut missing = valid;
    missing["answers"]["region"]
        .as_object_mut()
        .unwrap()
        .remove("confidence");
    assert!(validate_wire(&request, &missing).is_err());
}

#[test]
fn rejects_undeclared_fields_in_each_answer_shape() {
    for pointer in [
        "/answers/truth",
        "/answers/pick",
        "/answers/quality",
        "/answers/region",
        "/answers/region/box",
    ] {
        let mut invalid = response();
        invalid
            .pointer_mut(pointer)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert("unexpected".into(), json!("extension"));
        assert!(
            validate_wire(&request(), &invalid).is_err(),
            "accepted {pointer}"
        );
    }
}

#[test]
fn request_builder_preserves_structured_optional_and_null_question_fields() {
    let questions = [
        json_fixture(r#"{"type": "noul"}"#),
        json_fixture(
            r#"{
                "type": "noul",
                "instructions": null,
                "criteria": {"true": null}
            }"#,
        ),
        json_fixture(r#"{"type": "choice", "criteria": {"only": null}}"#),
        json_fixture(
            r#"{
                "type": "score",
                "instructions": {"task": ["grade"]},
                "criteria": [{"level": "present"}]
            }"#,
        ),
        json_fixture(r#"{"type": "box", "instructions": ["locate", "opaque"]}"#),
    ];
    let assets = json_fixture(
        r#"{
            "opaque": {"type": "image", "format": "png", "data_base64": "bytes"}
        }"#,
    );
    let request = crate::classification::provider().build(
        &json_fixture(r#"["opaque"]"#),
        &questions,
        "vision",
        Some(assets.clone()),
    );
    assert_eq!(request["assets"], assets);
    for (index, question) in questions.iter().enumerate() {
        assert_eq!(&request["questions"][format!("answer_{index}")], question);
    }
    let plain = crate::classification::provider().build(&json!("text"), &questions[..1], "m", None);
    assert_eq!(plain["questions"], json!({"answer": questions[0]}));
    assert!(plain.get("assets").is_none());
    assert!(
        crate::classification::provider()
            .headers(false, false)
            .is_empty()
    );
    let headers = crate::classification::provider().headers(true, true);
    assert_eq!(headers["TypeSafe-Danger-Zone-Images"], "true");
    assert_eq!(headers["TypeSafe-Danger-Zone-Long-Context"], "true");
}

/// One question is one whole response; the model and usage are read
/// even from a response that fails validation.
#[test]
fn a_single_question_response_reads_its_answer_model_and_usage() {
    let question = json_fixture(r#"{"type": "noul", "instructions": "q"}"#);
    let request = crate::classification::provider().build(
        &json!("s"),
        std::slice::from_ref(&question),
        "m",
        None,
    );
    let response = json_fixture(
        r#"{
            "model": "jev-1",
            "usage": {"input_tokens": 7, "output_tokens": 2},
            "answers": {"answer": {"type": "noul", "noul": 0.4}}
        }"#,
    );
    let read = crate::classification::provider().read(&request, &response);
    assert_eq!(
        read.answers.expect("valid response"),
        vec![Ok(json_fixture(r#"{"type": "noul", "noul": 0.4}"#))]
    );
    assert_eq!(read.model.as_deref(), Some("jev-1"));
    assert_eq!(
        read.usage,
        Some(super::ProviderUsage {
            input_tokens: 7,
            output_tokens: 2
        })
    );
    let mut invalid = response;
    invalid["answers"]["answer"]["noul"] = json!(2);
    let read = crate::classification::provider().read(&request, &invalid);
    assert!(read.answers.is_err());
    assert_eq!(read.usage.map(|usage| usage.input_tokens), Some(7));
    invalid["usage"] = json_fixture(r#"{"input_tokens": 1}"#);
    assert_eq!(
        crate::classification::provider()
            .read(&request, &invalid)
            .usage,
        None
    );
}

/// One listed model as the output contract types it (`ClasifyModelMetadata`).
fn listed(name: &str, description: &str, release_date: &str) -> Value {
    serde_json::to_value(octocode_contract_types::ClasifyModelMetadata {
        default: None,
        description: description.to_owned(),
        name: name.to_owned(),
        release_date: release_date.to_owned(),
    })
    .expect("model metadata")
}

/// A listing value that cannot be serialized fails the listing with a
/// typed response error; it is never listed as `null`.
#[test]
fn a_listing_value_that_cannot_serialize_is_a_response_error_not_null() {
    struct Unserializable;
    impl serde::Serialize for Unserializable {
        fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("refused"))
        }
    }
    let error = super::wire_value(&Unserializable).expect_err("a serialize error is surfaced");
    assert!(!error.request, "{error:?}");
    assert!(error.message.contains("refused"), "{error:?}");
}

/// The listing leaves the vendor wire spelled as the output contract's
/// generated type spells it, never as the wire does, so a contract rename
/// reaches every listed model (ALL-TOOLS-C D12).
#[test]
fn model_listing_spells_its_fields_as_the_output_contract_types_them() {
    let wire = json_fixture(
        r#"{
            "models": [
                {
                    "name": "m",
                    "description": "d",
                    "release_date": "2026-01-01"
                }
            ]
        }"#,
    );
    assert_eq!(
        crate::classification::provider().models(&wire).unwrap(),
        json!({"models":[listed("m", "d", "2026-01-01")]})
    );
    let local = json_fixture(r#"{"data": [{"id": "m"}]}"#);
    assert_eq!(
        crate::classification::provider().models(&local).unwrap(),
        json!({"models":[listed("m", "", "")]})
    );
}

#[test]
fn model_discovery_accepts_live_timestamp_strings_and_rejects_missing_fields() {
    let response = json_fixture(
        r#"{
            "object": "list",
            "models": [
                {
                    "name": "jev-preview",
                    "description": "Preview",
                    "release_date": "2026-09-10T18:39:06.057655+00:00",
                    "owner": "typesafe"
                }
            ]
        }"#,
    );
    // Only the clasify output fields leave the vendor wire.
    assert_eq!(
        crate::classification::provider().models(&response).unwrap(),
        json!({"models":[listed("jev-preview", "Preview", "2026-09-10T18:39:06.057655+00:00")]})
    );
    assert_eq!(
        crate::classification::provider()
            .models(&json_fixture(r#"{"models": []}"#))
            .unwrap(),
        json_fixture(r#"{"models": []}"#)
    );
    for invalid in [
        json!({}),
        json_fixture(r#"{"models": null}"#),
        json_fixture(r#"{"models": [{"name": ""}]}"#),
        json_fixture(
            r#"{
                "models": [{"name": "m", "description": "d", "release_date": null}]
            }"#,
        ),
        json_fixture(r#"{"data": [{"id": ""}]}"#),
    ] {
        assert!(crate::classification::provider().models(&invalid).is_err());
    }
}

#[test]
fn model_discovery_reads_a_local_servers_openai_list_without_inventing_fields() {
    // Ollama's `/v1/models`, served through FreeLlama.
    let response = json_fixture(
        r#"{
            "object": "list",
            "data": [
                {
                    "id": "strands-decider:2b-nvfp4",
                    "object": "model",
                    "created": 1793359804,
                    "owned_by": "library"
                }
            ]
        }"#,
    );
    assert_eq!(
        crate::classification::provider().models(&response).unwrap(),
        json!({"models":[listed("strands-decider:2b-nvfp4", "", "")]})
    );
}

/// A question is the caller's words as the input gate admitted them: what the
/// gate cleared (a key's armor line, a URL with no password, a declaration) is
/// sent as written, and text only a file's rule hides is still hidden. The
/// state is evidence and is judged as kept text is.
#[test]
fn an_admitted_question_is_sent_as_written_and_the_state_is_judged() {
    const VALUE: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
    let manifest = format!("aws_secret_access_key = {VALUE}\n");
    let token = format!("ghp_{}", "a".repeat(36));
    for words in [
        "Does it contain -----BEGIN RSA PRIVATE KEY-----?",
        "Does it connect to postgres://localhost:5432/db",
        "Is password: str declared, or token: Token, or api_key: str = None?",
        "Is dispatchToken: string a field?",
    ] {
        let question = json!({"type":"noul","instructions": words});
        let request = crate::classification::provider().build(
            &json!("text"),
            std::slice::from_ref(&question),
            "m",
            None,
        );
        assert_eq!(request["questions"]["answer"], question, "{words}");
    }
    let question = json!({"type":"noul","instructions": format!("Is this applied?\n{manifest}")});
    let state = json!({"text": format!("-----BEGIN RSA PRIVATE KEY-----\nconst t = \"{token}\";")});
    let request = crate::classification::provider()
        .build(&state, std::slice::from_ref(&question), "m", None)
        .to_string();
    assert!(
        !request.contains(VALUE) && !request.contains(&token),
        "{request}"
    );
    // The armor holds no key and reads as written; the token beside it goes.
    assert!(request.contains("BEGIN RSA PRIVATE KEY"), "{request}");
}

#[test]
fn request_sizes_and_build_singles_match_wire_builds_with_redaction() {
    let token = format!("ghp_{}", "b".repeat(36));
    let state = json!({
        "source": {"path": "src/auth.rs"},
        "text": format!("let secret = \"{token}\";\nfn check() -> bool {{ true }}\n")
    });
    let questions = vec![
        json!({"type": "noul", "instructions": "Checks auth?"}),
        json!({"type": "score", "instructions": "Detailed security posture across lines", "criteria": ["No hardcoded secrets", "Strict validation"]}),
        json!({"type": "choice", "instructions": "Pick one", "criteria": {"a": "first", "b": "second"}}),
    ];

    let (all, one) =
        crate::classification::provider().request_sizes(&state, &questions, "jev-latest");
    let expected_all = serde_json::to_vec(&crate::classification::provider().build(
        &state,
        &questions,
        "jev-latest",
        None,
    ))
    .unwrap()
    .len();
    let expected_one = serde_json::to_vec(&crate::classification::provider().build(
        &state,
        &questions[1..2],
        "jev-latest",
        None,
    ))
    .unwrap()
    .len();
    assert_eq!(all, expected_all);
    assert_eq!(one, expected_one);

    let singles =
        crate::classification::provider()
            .build_singles(&state, &questions, "jev-latest", &|_| None);
    assert_eq!(singles.len(), questions.len());
    for (built, question) in singles.zip(&questions) {
        let expected = crate::classification::provider().build(
            &state,
            std::slice::from_ref(question),
            "jev-latest",
            None,
        );
        assert_eq!(built, expected);
    }
}

#[test]
fn request_boundary_screens_model_and_captured_source_keys() {
    let token = format!("ghp_{}", "x".repeat(36));
    let state = json!({"source": {"path": "src/lib.rs"}, "text": "pub fn public() {}", (token.clone()): true});
    let question = json!({"type": "noul", "instructions": "Is it public?"});
    let request = crate::classification::provider().build(
        &state,
        std::slice::from_ref(&question),
        &token,
        None,
    );
    assert!(!request.to_string().contains(&token));
}

#[test]
fn sizes_use_the_largest_question_after_redaction() {
    let token = format!("ghp_{}", "x".repeat(36));
    let questions = [
        json!({"type": "noul", "instructions": vec![token; 20].join(" ")}),
        json!({"type": "noul", "instructions": "ordinary words ".repeat(45)}),
    ];
    let state = json!("evidence");
    let (_, one) = crate::classification::provider().request_sizes(&state, &questions, "m");
    let largest = questions
        .iter()
        .map(|q| {
            serde_json::to_vec(&crate::classification::provider().build(
                &state,
                std::slice::from_ref(q),
                "m",
                None,
            ))
            .unwrap()
            .len()
        })
        .max()
        .unwrap();
    assert_eq!(one, largest);
}

#[test]
fn a_detected_state_secret_is_hidden_across_the_whole_outgoing_request() {
    let secret = "syntheticPasswordValue83";
    let state =
        json!({"source": {"path": "settings.yaml"}, "text": format!("password: {secret}\n")});
    let questions = vec![
        json!({"type": "noul", "instructions": format!("This passage includes {secret} as a sample value.")});
        2
    ];
    let assets = json!({(secret): {"type": "image", "format": "png", "data_base64": "ordinary-base64-control"}});
    let provider = crate::classification::provider();
    for count in [1, 2] {
        let questions = &questions[..count];
        let mut requests = vec![provider.build(&state, questions, "model", Some(assets.clone()))];
        requests
            .extend(provider.build_singles(&state, questions, "model", &|_| Some(assets.clone())));
        for request in requests {
            assert!(!request.to_string().contains(secret), "{request}");
            assert!(request.to_string().contains("ordinary-base64-control"));
            assert_eq!(request["assets"].as_object().unwrap().len(), 1);
        }
    }
}

#[test]
fn grouped_and_single_requests_screen_asset_keys_and_preserve_binary_encodings() {
    let token = format!("ghp_{}", "x".repeat(36));
    let encoded = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB";
    let assets =
        json!({(token.clone()): {"type": "image", "format": "png", "data_base64": encoded}});
    let questions = [
        json!({"type": "noul"}),
        json!({"type": "noul", "instructions": "Is it visible?"}),
    ];
    let state = json!(token);
    let provider = crate::classification::provider();
    let grouped = provider.build(&state, &questions, "m", Some(assets.clone()));
    let singles = provider.build_singles(&state, &questions, "m", &|_| Some(assets.clone()));
    for request in std::iter::once(grouped).chain(singles) {
        assert!(!request.to_string().contains(&token));
        assert!(request.to_string().contains(encoded));
    }
}
