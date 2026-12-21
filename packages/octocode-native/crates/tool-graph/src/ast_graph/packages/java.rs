//! Java imports: a class by its package path under any source root, and what an
//! import no scanned file answers says about where the class is.
use super::{BareTarget, PackageIndex, PackageLink, below_root, closeness};

impl PackageIndex {
    pub(super) fn resolve_java(&self, spec: &str, importer: &str) -> PackageLink {
        // `import static a.b.C.*;` names class `C`'s members, not a package.
        let (spec, static_member) = match spec.strip_prefix("static ") {
            Some(member) => (member.trim(), true),
            None => (spec.trim(), false),
        };
        if let Some(package) = spec.strip_suffix(".*").filter(|_| !static_member) {
            let tail = package.replace('.', "/");
            let best = self
                .files_by_dir
                .keys()
                .filter(|dir| *dir == &tail || dir.ends_with(&format!("/{tail}")))
                .max_by_key(|dir| closeness(dir, importer))
                .or_else(|| {
                    // The scan root lies inside the package path.
                    let inner = below_root(&self.root_names, &tail)?;
                    let inner = if inner.is_empty() { "." } else { &inner };
                    self.files_by_dir.get_key_value(inner).map(|(dir, _)| dir)
                });
            return match best {
                Some(dir) => {
                    let files = self.package_files(dir, ".java");
                    if files.is_empty() {
                        PackageLink::Unlinked(BareTarget::Internal)
                    } else {
                        PackageLink::Files(files)
                    }
                }
                None => self.java_unscanned(&tail, &tail),
            };
        }
        // `a.b.C`, `a.b.C.Inner`, `static a.b.C.member` and `static a.b.C.*`
        // all name the file of the longest prefix that is a scanned class.
        let spec = spec.strip_suffix(".*").unwrap_or(spec);
        let segments = spec.split('.').collect::<Vec<_>>();
        for end in (2..=segments.len()).rev() {
            let tail = format!("{}.java", segments[..end].join("/"));
            let name = format!("{}.java", segments[end - 1]);
            let best = self
                .java_by_name
                .get(&name)
                .into_iter()
                .flatten()
                .filter(|file| **file == tail || file.ends_with(&format!("/{tail}")))
                .max_by_key(|file| closeness(file, importer));
            if let Some(file) = best {
                return PackageLink::Files(vec![file.clone()]);
            }
            let below = below_root(&self.root_names, &tail).and_then(|file| {
                let known = self.java_by_name.get(file.rsplit('/').next()?)?;
                known.iter().find(|known| **known == file).cloned()
            });
            if let Some(file) = below {
                return PackageLink::Files(vec![file]);
            }
        }
        // The package ends at the first segment named like a class, else
        // before the last one.
        let class = segments
            .iter()
            .position(|segment| segment.starts_with(|c: char| c.is_ascii_uppercase()))
            .unwrap_or(segments.len().saturating_sub(1));
        let package = segments[..class].join("/");
        let file = format!(
            "{}.java",
            segments[..=class.min(segments.len() - 1)].join("/")
        );
        self.java_unscanned(&package, &file)
    }

    /// How an import no scanned file answers links: internal when the scan
    /// holds its `package` (the class may share another file, or be generated),
    /// beyond the scan root when a file above it spells `file`, else external.
    fn java_unscanned(&self, package: &str, file: &str) -> PackageLink {
        PackageLink::Unlinked(if self.java_packages.contains(package) {
            BareTarget::Internal
        } else if self.java_above_root(file) {
            BareTarget::OutsideRoot
        } else {
            BareTarget::External
        })
    }

    fn java_above_root(&self, path: &str) -> bool {
        if self.above_root.is_empty() {
            return false;
        }
        let mut hits = self
            .java_outer_hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *hits
            .entry(path.to_owned())
            .or_insert_with(|| self.above_root.iter().any(|dir| dir.join(path).exists()))
    }
}
