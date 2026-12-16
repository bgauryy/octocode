use super::*;

fn ascending(order: VersionOrder, versions: &[&str]) {
    for pair in versions.windows(2) {
        assert_eq!(
            (order.cmp)(pair[0], pair[1]),
            Some(Ordering::Less),
            "{pair:?}"
        );
        assert_eq!(
            (order.cmp)(pair[1], pair[0]),
            Some(Ordering::Greater),
            "{pair:?}"
        );
    }
    for version in versions {
        assert_eq!(
            (order.cmp)(version, version),
            Some(Ordering::Equal),
            "{version}"
        );
    }
}

#[test]
fn dpkg_orders_debian_and_ubuntu_versions() {
    ascending(
        DPKG,
        &[
            "1.0~rc1",
            "1.0",
            "1.0-1",
            "1.1.1n-0+deb11u3",
            "1.1.1n-0+deb11u4",
            "1.1.1n-0+deb11u10",
            "1.1.1w-0+deb11u1",
            "3.0.2-0ubuntu1",
            "3.0.2-0ubuntu1.10",
            "3.0.11-1~deb12u1",
            "3.0.11-1",
            "1:0.9",
        ],
    );
    assert!((DPKG.prerelease)("1.0~rc1"));
    assert!(!(DPKG.prerelease)("1.0-1~deb12u1"));
    assert_eq!((DPKG.cmp)("not a version", "1.0"), None);
}

#[test]
fn apk_orders_alpine_versions() {
    ascending(
        APK,
        &[
            "3.1.0_alpha",
            "3.1.0_rc2",
            "3.1.0-r0",
            "3.1.0-r4",
            "3.1.0_p1-r0",
            "3.1.0a-r0",
            "3.1.1-r0",
            "3.10.0-r0",
        ],
    );
    assert!((APK.prerelease)("3.1.0_rc2"));
    assert!(!(APK.prerelease)("3.1.0-r4"));
    assert_eq!((APK.cmp)("3.1.0_bogus", "3.1.0"), None);
}
