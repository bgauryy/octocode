use super::*;

#[test]
fn smooth_scroll_reuses_window_until_next_viewport_bucket() {
    let row = 20.0;
    let height = 400.0;
    let first = viewport_line_window(2000.0, height, row, 10000);
    for offset in 1_u16..20 {
        let next = viewport_line_window(2000.0 + f32::from(offset) * row, height, row, 10000);
        assert_eq!(
            first, next,
            "scrolling inside a viewport should reuse its galley"
        );
    }
}

#[test]
fn window_covers_visible_rows_after_arbitrary_scroll_jumps() {
    for top in [0_u16, 1, 99, 500, 9000, 9999] {
        let (start, end) = viewport_line_window(f32::from(top) * 20.0, 400.0, 20.0, 10000);
        assert!(start <= usize::from(top));
        assert!(end >= (usize::from(top) + 20).min(10000));
        assert!(end <= 10000);
        assert!(
            end - start <= 80,
            "layout must stay bounded by viewport size"
        );
    }
}
