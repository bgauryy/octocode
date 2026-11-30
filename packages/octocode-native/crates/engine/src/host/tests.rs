use super::linux::{Limit, limit_files, meminfo_total_mb, memory_mb};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const GIB: u64 = 1 << 30;
const MIB: u64 = 1 << 20;

/// A Linux `/proc` and cgroup filesystem made of file texts.
#[derive(Default)]
struct Files(HashMap<PathBuf, String>);

impl Files {
    fn host_mib(mib: u64) -> Self {
        Self::default().with(
            "/proc/meminfo",
            &format!("MemTotal: {} kB\nMemFree: 1 kB\n", mib * 1024),
        )
    }

    fn with(mut self, path: &str, text: &str) -> Self {
        self.0.insert(PathBuf::from(path), text.to_owned());
        self
    }

    fn memory_mb(&self) -> Option<u64> {
        memory_mb(&|path: &Path| self.0.get(path).cloned())
    }
}

const V2_MOUNT: &str = "30 23 0:26 / /sys/fs/cgroup rw,nosuid,nodev,noexec,relatime shared:4 - cgroup2 cgroup2 rw,nsdelegate\n";

#[test]
fn meminfo_total_is_mib() {
    assert_eq!(
        meminfo_total_mb("MemTotal:       65536000 kB\n"),
        Some(64_000)
    );
    assert_eq!(meminfo_total_mb("MemFree: 1 kB\n"), None);
}

#[test]
fn limit_texts_keep_missing_unlimited_malformed_and_finite_apart() {
    assert_eq!(Limit::parse(Some("1073741824\n")), Limit::Bytes(GIB));
    assert_eq!(Limit::parse(Some("max\n")), Limit::Unlimited);
    assert_eq!(
        Limit::parse(Some("9223372036854771712\n")),
        Limit::Unlimited
    );
    assert_eq!(Limit::parse(Some("0")), Limit::Malformed);
    assert_eq!(Limit::parse(Some("")), Limit::Malformed);
    assert_eq!(Limit::parse(Some("12abc")), Limit::Malformed);
    assert_eq!(Limit::parse(None), Limit::Missing);
}

/// A process two levels below the mount root, whose grandparent holds the
/// tightest limit: the leaf's own limit and the host's memory are both
/// larger, and the conventional root has no limit at all.
#[test]
fn a_nested_v2_cgroup_takes_the_tightest_ancestor_limit() {
    let files = Files::host_mib(32_768)
        .with("/proc/self/cgroup", "0::/user.slice/app.slice/octo.scope\n")
        .with("/proc/self/mountinfo", V2_MOUNT)
        .with(
            "/sys/fs/cgroup/user.slice/app.slice/octo.scope/memory.max",
            &(2 * GIB).to_string(),
        )
        .with("/sys/fs/cgroup/user.slice/app.slice/memory.max", "max\n")
        .with("/sys/fs/cgroup/user.slice/memory.max", &GIB.to_string());
    assert_eq!(files.memory_mb(), Some(1_024));
}

#[test]
fn a_larger_or_absent_limit_never_raises_the_host() {
    let membership = "0::/svc\n";
    let larger = Files::host_mib(4_096)
        .with("/proc/self/cgroup", membership)
        .with("/proc/self/mountinfo", V2_MOUNT)
        .with("/sys/fs/cgroup/svc/memory.max", &(64 * GIB).to_string());
    assert_eq!(larger.memory_mb(), Some(4_096));
    let unlimited = Files::host_mib(4_096)
        .with("/proc/self/cgroup", membership)
        .with("/proc/self/mountinfo", V2_MOUNT)
        .with("/sys/fs/cgroup/svc/memory.max", "max")
        .with("/sys/fs/cgroup/memory.max", "garbage");
    assert_eq!(unlimited.memory_mb(), Some(4_096));
    assert_eq!(Files::default().memory_mb(), None, "no MemTotal");
}

/// A container without a cgroup namespace: membership names the host-side
/// path, and the mount shows that same cgroup at the mount point. The
/// limit is read at the mount point, not at the host path below it.
#[test]
fn a_mount_root_offset_maps_the_cgroup_to_the_mount_point() {
    let files = Files::host_mib(16_384)
        .with("/proc/self/cgroup", "0::/docker/abc123\n")
        .with(
            "/proc/self/mountinfo",
            "40 30 0:26 /docker/abc123 /sys/fs/cgroup ro,nosuid - cgroup2 cgroup rw\n",
        )
        .with("/sys/fs/cgroup/memory.max", &(512 * MIB).to_string())
        .with(
            "/sys/fs/cgroup/docker/abc123/memory.max",
            &(64 * MIB).to_string(),
        );
    assert_eq!(files.memory_mb(), Some(512));
    let read = |path: &Path| files.0.get(path).cloned();
    assert_eq!(
        limit_files(&read),
        [PathBuf::from("/sys/fs/cgroup/memory.max")]
    );
}

/// A cgroup outside the namespace's view (`/..`) and a mount of another
/// subtree are never read; with nothing resolved the conventional root is.
#[test]
fn a_cgroup_the_mounts_do_not_show_falls_back_to_the_conventional_root() {
    let outside = Files::host_mib(8_192)
        .with("/proc/self/cgroup", "0::/../sibling/leaf\n")
        .with("/proc/self/mountinfo", V2_MOUNT)
        .with("/sys/fs/sibling/leaf/memory.max", &(64 * MIB).to_string())
        .with("/sys/fs/cgroup/memory.max", &(3 * GIB).to_string());
    assert_eq!(outside.memory_mb(), Some(3_072));
    let other_subtree = Files::host_mib(8_192)
        .with("/proc/self/cgroup", "0::/a/leaf\n")
        .with(
            "/proc/self/mountinfo",
            "30 23 0:26 /b /sys/fs/cgroup rw - cgroup2 cgroup2 rw\n",
        )
        .with("/sys/fs/cgroup/leaf/memory.max", &(64 * MIB).to_string());
    assert_eq!(other_subtree.memory_mb(), Some(8_192));
}

/// Unreadable membership or mounts keep the fixed-root reading.
#[test]
fn unreadable_membership_reads_the_conventional_root() {
    let v2 = Files::host_mib(65_536).with("/sys/fs/cgroup/memory.max", &GIB.to_string());
    assert_eq!(v2.memory_mb(), Some(1_024));
    let v1 = Files::host_mib(65_536)
        .with("/proc/self/cgroup", "0::/\n")
        .with(
            "/sys/fs/cgroup/memory/memory.limit_in_bytes",
            &(2 * GIB).to_string(),
        );
    assert_eq!(v1.memory_mb(), Some(2_048));
}

/// cgroup v1: only the hierarchy holding the `memory` controller counts, its
/// ancestors bind too, and a v1 unlimited value is ignored.
#[test]
fn a_v1_memory_hierarchy_takes_the_tightest_ancestor_limit() {
    let files = Files::host_mib(32_768)
        .with(
            "/proc/self/cgroup",
            "5:cpu,cpuacct:/kubepods/pod1/ctr\n4:memory:/kubepods/pod1/ctr\n1:name=systemd:/x\n",
        )
        .with(
            "/proc/self/mountinfo",
            "40 30 0:35 / /sys/fs/cgroup/memory rw,nosuid shared:9 - cgroup cgroup rw,memory\n\
             41 30 0:36 / /sys/fs/cgroup/cpu,cpuacct rw shared:10 - cgroup cgroup rw,cpu,cpuacct\n",
        )
        .with(
            "/sys/fs/cgroup/memory/kubepods/pod1/ctr/memory.limit_in_bytes",
            "9223372036854771712\n",
        )
        .with(
            "/sys/fs/cgroup/memory/kubepods/pod1/memory.limit_in_bytes",
            &(768 * MIB).to_string(),
        )
        .with(
            "/sys/fs/cgroup/cpu,cpuacct/kubepods/pod1/ctr/memory.limit_in_bytes",
            "1048576",
        );
    assert_eq!(files.memory_mb(), Some(768));
}

/// A hybrid host mounts both: the v1 memory hierarchy and the unified one
/// each bind, and the tighter wins.
#[test]
fn a_hybrid_host_reads_both_hierarchies() {
    let files = Files::host_mib(32_768)
        .with("/proc/self/cgroup", "0::/svc\n7:memory:/svc\n")
        .with(
            "/proc/self/mountinfo",
            "30 23 0:26 / /sys/fs/cgroup/unified rw - cgroup2 cgroup2 rw\n\
             40 30 0:35 / /sys/fs/cgroup/memory rw - cgroup cgroup rw,memory\n",
        )
        .with(
            "/sys/fs/cgroup/unified/svc/memory.max",
            &(4 * GIB).to_string(),
        )
        .with(
            "/sys/fs/cgroup/memory/svc/memory.limit_in_bytes",
            &(1536 * MIB).to_string(),
        );
    assert_eq!(files.memory_mb(), Some(1_536));
}

/// Mount points with spaces arrive octal-escaped in mountinfo.
#[test]
fn escaped_mount_points_are_unescaped() {
    let files = Files::host_mib(8_192)
        .with("/proc/self/cgroup", "0::/svc\n")
        .with(
            "/proc/self/mountinfo",
            "30 23 0:26 / /mnt/my\\040cgroups rw - cgroup2 cgroup2 rw\n",
        )
        .with("/mnt/my cgroups/svc/memory.max", &GIB.to_string());
    assert_eq!(files.memory_mb(), Some(1_024));
}
