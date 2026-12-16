use super::*;
use octocode_runtime_base::execution::cancel::NeverCancel;
use std::sync::atomic::{AtomicBool, Ordering};

struct FlagCancel(AtomicBool);

impl CancellationCheck for FlagCancel {
    fn check(&self) -> Result<(), String> {
        if self.0.load(Ordering::Acquire) {
            Err("cancelled".to_owned())
        } else {
            Ok(())
        }
    }
}

fn loaded_ts(index: usize, mentions: bool) -> LoadedCandidate {
    let file = format!("/workspace/src/importer_{index:02}.ts");
    let content = if mentions {
        format!(
            "import {{ targetSymbol }} from './lib';\n\
             // comment mentioning targetSymbol({index})\n\
             export function run_{index}() {{\n\
                 const alias = targetSymbol;\n\
                 return targetSymbol({index}) + alias({index});\n\
             }}\n"
        )
    } else {
        format!("export const unrelated_{index} = {index};\n")
    };
    LoadedCandidate {
        file,
        source: Arc::new(Source::new(content)),
        names: vec!["targetSymbol".to_owned()],
    }
}

#[tokio::test]
async fn parallel_candidate_preparation_preserves_exact_file_order_and_call_classification() {
    let candidates: Vec<LoadedCandidate> = (0..12)
        .map(|index| loaded_ts(index, index % 3 != 1))
        .collect();
    let sequential: Vec<(String, Vec<Spot>)> = candidates
        .iter()
        .filter_map(|candidate| {
            let spots =
                compute_file_spots(&candidate.file, &candidate.source.content, &candidate.names);
            (!spots.is_empty()).then(|| (candidate.file.clone(), spots))
        })
        .collect();

    let prepared = prepare_candidates(&NeverCancel, candidates)
        .await
        .expect("parallel preparation");
    let parallel: Vec<(String, Vec<Spot>)> = prepared
        .into_iter()
        .map(|item| (item.file, item.spots))
        .collect();

    assert_eq!(parallel.len(), 8);
    assert_eq!(
        parallel, sequential,
        "parallel multi-file preparation must preserve exact candidate order and oxc classification"
    );
    let (_, first_spots) = &parallel[0];
    assert!(
        first_spots.iter().any(|spot| spot.in_code == Some(false)),
        "comment occurrence must be marked non-code: {first_spots:?}"
    );
    assert!(
        first_spots
            .iter()
            .any(|spot| spot.in_code == Some(true) && spot.is_call),
        "call occurrence must be classified as call in code: {first_spots:?}"
    );
}

#[tokio::test]
async fn prepare_candidates_honors_cancellation() {
    let cancel = FlagCancel(AtomicBool::new(true));
    let candidates: Vec<LoadedCandidate> = (0..6).map(|index| loaded_ts(index, true)).collect();
    let Err(err) = prepare_candidates(&cancel, candidates).await else {
        panic!("cancelled flag must stop candidate preparation");
    };
    assert_eq!(err.code, octocode_contract_types::ErrorCode::Cancelled);
}

#[test]
fn interleaved_names_distinguish_code_from_comments_and_strings() {
    let names = ["second".to_owned(), "first".to_owned()];
    let spots = compute_file_spots(
        "mod.ts",
        "first(); /* second */ second(); 'first'; first();",
        &names,
    );
    assert_eq!(
        spots.iter().map(|spot| spot.in_code).collect::<Vec<_>>(),
        [true, false, true, false, true].map(Some)
    );
}
