use super::raised;

/// Over every ordering of soft, hard and ceiling: the limit asked for never
/// lowers the one the process has, never passes the hard limit or the
/// ceiling unless the process already had more, and reaches the lower of
/// the two otherwise.
#[test]
fn the_raised_limit_is_the_hard_one_within_the_ceiling_and_never_lower() {
    let values = [0_u64, 256, 1024, 10_240, 122_880, 1 << 20, u64::MAX];
    for soft in values {
        for hard in values.into_iter().filter(|hard| *hard >= soft) {
            for ceiling in values.into_iter().map(Some).chain([None]) {
                let target = raised(soft, hard, ceiling);
                let allowed = ceiling.map_or(hard, |ceiling| ceiling.min(hard));
                assert!(target >= soft, "{soft} {hard} {ceiling:?}");
                assert!(target <= hard, "{soft} {hard} {ceiling:?}");
                assert_eq!(target, allowed.max(soft), "{soft} {hard} {ceiling:?}");
            }
        }
    }
}

/// What `sh` reports as its soft open-file limit when `command` starts it.
#[cfg(unix)]
fn soft_limit_of(mut command: std::process::Command) -> String {
    let out = command.args(["-c", "ulimit -n"]).output().expect("sh runs");
    assert!(out.status.success(), "{out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A child given a soft limit to start with runs with it, its program none
/// the wiser; a child given none runs with this process's own.
#[cfg(unix)]
#[test]
fn a_child_starts_with_the_soft_limit_it_is_given() {
    let own = super::current().expect("the limit reads").rlim_cur;
    let lower = own.min(512) - 1;
    let mut given = std::process::Command::new("/bin/sh");
    super::for_child(&mut given, Some(lower));
    assert_eq!(soft_limit_of(given), lower.to_string());

    let mut kept = std::process::Command::new("/bin/sh");
    super::for_child(&mut kept, None);
    assert_eq!(
        soft_limit_of(kept),
        soft_limit_of(std::process::Command::new("/bin/sh"))
    );
}
