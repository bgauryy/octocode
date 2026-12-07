use super::{MAX_PRIMARY, on_toast};
use tiny_notify::Button;

fn button(id: &str, primary: bool) -> Button {
    Button {
        id: id.to_owned(),
        label: id.to_owned(),
        primary,
    }
}

#[test]
fn the_first_primary_buttons_show_and_the_rest_go_under_more() {
    let buttons = [
        button("a", true),
        button("more1", false),
        button("b", true),
        button("c", true),
        button("d", true),
    ];
    let shown: Vec<&str> = (0..buttons.len())
        .filter(|&at| on_toast(&buttons, at))
        .map(|at| buttons[at].id.as_str())
        .collect();
    assert_eq!(shown.len(), MAX_PRIMARY);
    assert_eq!(shown, ["a", "b", "c"]);
}
