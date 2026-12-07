use super::*;

/// Types `typed` one character at a time at the end of `text`.
fn type_in(history: &mut History, text: &mut String, typed: &str) {
    for c in typed.chars() {
        text.push(c);
        history.typed(text);
    }
}

#[test]
fn typing_is_undone_a_word_at_a_time_and_redone() {
    let mut text = String::from("fn x");
    let mut history = History::new(&text);
    type_in(&mut history, &mut text, " hello world\nnext");
    assert_eq!(text, "fn x hello world\nnext");
    assert_eq!(history.undo(&mut text), Some(17));
    assert_eq!(text, "fn x hello world\n");
    history.undo(&mut text);
    assert_eq!(text, "fn x hello ");
    history.undo(&mut text);
    assert_eq!(text, "fn x ");
    history.undo(&mut text);
    assert_eq!(text, "fn x");
    assert_eq!(history.undo(&mut text), None, "nothing older to undo");
    for _ in 0..3 {
        history.redo(&mut text);
    }
    assert_eq!(text, "fn x hello world\n");
    history.redo(&mut text);
    assert_eq!(text, "fn x hello world\nnext");
    assert!(!history.can_redo());
}

#[test]
fn backspace_and_delete_join_and_a_jump_starts_a_new_step() {
    let mut text = String::from("abcdef");
    let mut history = History::new(&text);
    for _ in 0..2 {
        text.pop();
        history.typed(&text);
    }
    for _ in 0..2 {
        text.remove(0);
        history.typed(&text);
    }
    assert_eq!(text, "cd");
    assert_eq!(history.undo(&mut text), Some(2));
    assert_eq!(text, "abcd");
    assert_eq!(history.undo(&mut text), Some(6));
    assert_eq!(text, "abcdef");

    let mut text = String::from("ab");
    let mut history = History::new(&text);
    text.insert(0, 'x');
    history.typed(&text);
    text.push('y');
    history.typed(&text);
    history.undo(&mut text);
    assert_eq!(text, "xab");
    history.undo(&mut text);
    assert_eq!(text, "ab");
}

#[test]
fn changes_made_by_the_app_are_steps_of_their_own() {
    let mut text = String::from("<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> b\n");
    let mut history = History::new(&text);
    type_in(&mut history, &mut text, "x");
    text = "mine\nx".to_owned();
    history.step(&text);
    type_in(&mut history, &mut text, "y");
    assert_eq!(history.undo(&mut text), Some(6));
    assert_eq!(text, "mine\nx");
    history.undo(&mut text);
    assert!(text.starts_with("<<<<<<< HEAD") && text.ends_with('x'));
}

#[test]
fn a_change_not_yet_recorded_is_what_undo_takes_back() {
    let mut text = String::from("one");
    let mut history = History::new(&text);
    text.push_str(" two");
    assert_eq!(history.undo(&mut text), Some(3));
    assert_eq!(text, "one");
    text.push('!');
    history.typed(&text);
    assert_eq!(history.redo(&mut text), None);
    assert_eq!(text, "one!");
}

#[test]
fn steps_keep_only_what_changed_and_respect_character_boundaries() {
    let step = diff("café au lait", "cafè au lait").unwrap();
    assert_eq!(
        (step.at, step.removed.as_str(), step.inserted.as_str()),
        (3, "é", "è")
    );
    let step = diff("aaa", "aaaa").unwrap();
    assert_eq!((step.at, step.inserted.as_str()), (3, "a"));
    assert!(diff("same", "same").is_none());
    let mut text = String::from("日本語");
    let mut history = History::new(&text);
    text = "日本の言語".to_owned();
    history.step(&text);
    assert_eq!(history.undo(&mut text), Some(2));
    assert_eq!(text, "日本語");
}

#[test]
fn the_history_is_capped_by_bytes_and_drops_its_oldest_steps() {
    let mut text = String::new();
    let mut history = History::new(&text);
    let block = "x".repeat(MAX_BYTES / 4);
    for _ in 0..6 {
        text.push_str(&block);
        history.step(&text);
    }
    assert!(history.bytes() <= MAX_BYTES, "{}", history.bytes());
    let mut undone = 0;
    while history.undo(&mut text).is_some() {
        undone += 1;
    }
    assert_eq!(undone, 4, "only the newest steps that fit are kept");
    assert_eq!(text.len(), 2 * block.len());
    let mut history = History::new("");
    let mut text = "y".repeat(MAX_BYTES + 1);
    history.step(&text);
    assert!(history.undo(&mut text).is_some());
    assert!(text.is_empty());
}

#[test]
fn parking_releases_large_seen_buffer_and_rehydrates_only_for_matching_text() {
    let base = "line of source code\n".repeat(50_000);
    let mut text = base.clone();
    let mut history = History::new(&text);
    assert!(!history.has_steps());

    text.push_str("// tail edit\n");
    history.step(&text);
    assert!(history.has_steps());
    assert!(history.retained_seen_capacity() >= text.len());

    history.park();
    assert_eq!(
        history.retained_seen_capacity(),
        0,
        "closed tab's full text buffer must be freed while parked"
    );

    let mut reopened = text.clone();
    assert!(history.unpark(&reopened));
    assert!(history.undo(&mut reopened).is_some());
    assert_eq!(reopened, base);

    history.park();
    assert!(!history.unpark("externally modified file\n"));
}
