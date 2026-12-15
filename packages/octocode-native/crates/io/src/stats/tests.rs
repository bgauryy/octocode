use super::*;

#[test]
fn each_instance_counts_alone() {
    let one = RequestStats::default();
    let other = RequestStats::default();
    one.count_sent();
    one.count_sent();
    one.count_reused();
    assert_eq!(
        one.snapshot(),
        StatsSnapshot {
            requests: 2,
            reused: 1
        }
    );
    assert_eq!(other.snapshot(), StatsSnapshot::default());
}
