use super::{MAX_PRIMARY, fit_count, on_toast};
use tiny_core::notify::Button;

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
        .filter(|&at| on_toast(&buttons, at, MAX_PRIMARY))
        .map(|at| buttons[at].id.as_str())
        .collect();
    assert_eq!(shown.len(), MAX_PRIMARY);
    assert_eq!(shown, ["a", "b", "c"]);
}

#[test]
fn buttons_that_do_not_fit_the_row_go_under_more() {
    let (gap, more) = (8.0, 20.0);
    let widths = [100.0, 100.0, 100.0];
    // Everything fits: no room is kept for "More".
    let all = 3.0 * 100.0 + 2.0 * gap;
    assert_eq!(fit_count(widths.iter().copied(), false, all, gap, more), 3);
    // A pixel less: the last goes under "More", whose room is then kept.
    assert_eq!(
        fit_count(widths.iter().copied(), false, all - 1.0, gap, more),
        2
    );
    // Buttons already under "More" keep its room even when every drawn one fits.
    assert_eq!(fit_count(widths.iter().copied(), true, all, gap, more), 2);
    // Too narrow for even one: the first answer is still offered.
    assert_eq!(fit_count(widths.iter().copied(), false, 10.0, gap, more), 1);
    // Fewer buttons drawn never means more under "More" than were cut.
    let shown_at = |fit| {
        let buttons = [button("a", true), button("b", true), button("c", true)];
        (0..buttons.len())
            .filter(|&at| on_toast(&buttons, at, fit))
            .count()
    };
    assert_eq!(shown_at(2), 2);
    assert_eq!(shown_at(MAX_PRIMARY + 1), MAX_PRIMARY);
}
